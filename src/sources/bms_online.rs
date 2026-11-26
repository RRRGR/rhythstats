use super::{bmz_root, chart, id_for, Catalog, Meta};
use crate::model::{Config, Source};
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};
use url::Url;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    sha256: String,
    md5: String,
    title: String,
    artist: String,
    level: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Table {
    name: String,
    symbol: String,
    entries: Vec<Entry>,
}

fn cache_key(source: Source, root: &Path) -> String {
    let hash = Sha256::digest(root.to_string_lossy().as_bytes());
    format!(
        "bms-online-{}-{hash:x}",
        match source {
            Source::Bmz => "bmz",
            _ => "beatoraja",
        }
    )
}

fn string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn discover_beatoraja(root: &Path) -> Result<Vec<String>> {
    for name in ["config_sys.json", "config.json"] {
        if let Ok(bytes) = std::fs::read(root.join(name)) {
            if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                if let Some(list) = value.get("tableURL").and_then(Value::as_array) {
                    return Ok(list
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect());
                }
            }
        }
    }
    Err(anyhow!("no readable tableURL configuration"))
}

fn discover_bmz(root: &Path) -> Result<Vec<String>> {
    let db = super::super::open_sqlite(&root.join("library.db"))?;
    bmz_urls(&db)
}

fn bmz_urls(db: &rusqlite::Connection) -> Result<Vec<String>> {
    let columns: Vec<_> = ["head_url", "source_url", "url"]
        .into_iter()
        .filter(|name| super::column(&db, "difficulty_tables", name).is_ok_and(|c| c != "NULL"))
        .map(|name| format!("NULLIF({name}, '')"))
        .collect();
    if columns.is_empty() {
        return Err(anyhow!("difficulty table URL column missing"));
    }
    let expression = if columns.len() == 1 {
        columns[0].clone()
    } else {
        format!("COALESCE({})", columns.join(", "))
    };
    let mut query = db.prepare(&format!(
        "SELECT {expression} FROM difficulty_tables WHERE {expression} IS NOT NULL"
    ))?;
    let urls = query
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(urls)
}

fn parse_json(bytes: &[u8]) -> Result<Value> {
    Ok(serde_json::from_slice(
        bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes),
    )?)
}

fn load_table(address: &str) -> Result<Table> {
    let (page_url, page) = super::super::table_download::get(address)?;
    let header = match parse_json(&page) {
        Ok(value) => (page_url, value),
        Err(_) => {
            let html = String::from_utf8_lossy(&page);
            let tag_re = Regex::new(r"(?is)<meta\b[^>]*>").unwrap();
            let attr_re = Regex::new(r#"(?i)([\w-]+)\s*=\s*['\"]([^'\"]*)['\"]"#).unwrap();
            let header_path = tag_re
                .find_iter(&html)
                .find_map(|tag| {
                    let attrs: HashMap<String, String> = attr_re
                        .captures_iter(tag.as_str())
                        .map(|c| (c[1].to_ascii_lowercase(), c[2].to_owned()))
                        .collect();
                    (attrs
                        .get("name")
                        .is_some_and(|v| v.eq_ignore_ascii_case("bmstable")))
                    .then(|| attrs.get("content").cloned())
                    .flatten()
                })
                .ok_or_else(|| anyhow!("bmstable metadata is missing"))?;
            let url = page_url.join(&header_path)?;
            let (url, bytes) = super::super::table_download::get(url.as_str())?;
            (url, parse_json(&bytes)?)
        }
    };
    let name = string(&header.1["name"]);
    let symbol = string(&header.1["symbol"]);
    let data_url = header.1["data_url"]
        .as_str()
        .ok_or_else(|| anyhow!("table data_url is missing"))?;
    if name.is_empty() {
        return Err(anyhow!("table name is missing"));
    }
    let (url, bytes) = super::super::table_download::get(header.0.join(data_url)?.as_str())?;
    let data = parse_json(&bytes).with_context(|| format!("invalid table data: {url}"))?;
    let rows = data
        .as_array()
        .ok_or_else(|| anyhow!("table data is not an array"))?;
    let entries: Vec<_> = rows
        .iter()
        .filter_map(|row| {
            let mut sha256 = string(&row["sha256"]).to_ascii_lowercase();
            let mut md5 = string(&row["md5"]).to_ascii_lowercase();
            let valid = |s: &str, size| s.len() == size && s.bytes().all(|c| c.is_ascii_hexdigit());
            if !valid(&sha256, 64) {
                sha256.clear();
            }
            if !valid(&md5, 32) {
                md5.clear();
            }
            if !valid(&sha256, 64) && !valid(&md5, 32) {
                return None;
            }
            Some(Entry {
                sha256,
                md5,
                title: string(&row["title"]),
                artist: string(&row["artist"]),
                level: string(&row["level"]),
            })
        })
        .collect();
    if entries.is_empty() {
        return Err(anyhow!("table contains no usable entries"));
    }
    Ok(Table {
        name,
        symbol,
        entries,
    })
}

pub fn refresh_tables(config: &Config) -> Vec<String> {
    let mut errors = Vec::new();
    for (source, root) in [
        (Source::Bmz, &config.bmz),
        (Source::Beatoraja, &config.beatoraja),
    ] {
        if root.as_os_str().is_empty() {
            continue;
        }
        let root = if source == Source::Bmz {
            bmz_root(root)
        } else {
            root.clone()
        };
        let discovered = if source == Source::Bmz {
            discover_bmz(&root)
        } else {
            discover_beatoraja(&root)
        };
        let mut urls = match discovered {
            Ok(urls) => urls,
            Err(error) => {
                errors.push(format!("{}: {error:#}", root.display()));
                continue;
            }
        };
        if urls.is_empty() {
            urls.extend([
                "https://stellabms.xyz/sl/table.html".into(),
                "https://stellabms.xyz/st/table.html".into(),
            ]);
        }
        urls.sort();
        urls.dedup();
        let key = cache_key(source, &root);
        let mut cached: HashMap<String, Table> =
            super::super::table_download::read_cache(&key).unwrap_or_default();
        cached.retain(|url, _| urls.binary_search(url).is_ok());
        for group in urls.chunks(4) {
            let results = std::thread::scope(|scope| {
                let jobs: Vec<_> = group
                    .iter()
                    .map(|url| {
                        scope.spawn(move || {
                            let parsed = Url::parse(url)?;
                            if !matches!(parsed.scheme(), "http" | "https") {
                                return Err(anyhow!("HTTP(S) URL required"));
                            }
                            load_table(url)
                        })
                    })
                    .collect();
                jobs.into_iter()
                    .map(|job| {
                        job.join()
                            .unwrap_or_else(|_| Err(anyhow!("table fetch thread failed")))
                    })
                    .collect::<Vec<_>>()
            });
            for (url, result) in group.iter().zip(results) {
                match result {
                    Ok(table) => {
                        cached.insert(url.clone(), table);
                    }
                    Err(e) => errors.push(format!("{url}: {e:#}")),
                }
            }
        }
        if let Err(e) = super::super::table_download::write_cache(&key, &cached) {
            errors.push(format!("{key}: {e:#}"));
        }
    }
    errors
}

pub(super) fn merge(catalog: &mut Catalog, source: Source, root: &Path) {
    let cached: HashMap<String, Table> =
        super::super::table_download::read_cache(&cache_key(source, root)).unwrap_or_default();
    merge_tables(catalog, source, cached);
}

fn merge_tables(catalog: &mut Catalog, source: Source, cached: HashMap<String, Table>) {
    let mut tables: Vec<_> = cached.into_iter().collect();
    tables.sort_by(|a, b| a.0.cmp(&b.0));
    let names: HashSet<_> = tables
        .iter()
        .filter(|(_, table)| !table.entries.is_empty())
        .map(|(_, table)| table.name.clone())
        .collect();
    catalog.charts.retain(|chart| !names.contains(&chart.table));
    let mut seen = HashSet::new();
    for (_, table) in tables {
        for entry in table.entries {
            let id = if catalog.meta.contains_key(&entry.sha256) {
                entry.sha256.clone()
            } else {
                id_for("", &entry.md5, &catalog.hashes)
            };
            let id = if id.is_empty() {
                entry.sha256.clone()
            } else {
                id
            };
            if id.is_empty() {
                continue;
            }
            if !seen.insert((table.name.clone(), id.clone())) {
                continue;
            }
            let meta = catalog.meta.get(&id).cloned().unwrap_or(Meta {
                title: entry.title,
                artist: entry.artist,
                ..Default::default()
            });
            let replacement = chart(
                source,
                id.clone(),
                &meta,
                table.name.clone(),
                entry.level,
                table.symbol.clone(),
            );
            catalog.charts.push(replacement);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_bmz_head_and_source_urls() -> Result<()> {
        let db = rusqlite::Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE difficulty_tables (source_url TEXT NOT NULL, head_url TEXT NOT NULL); INSERT INTO difficulty_tables VALUES ('https://example.test/page', 'https://example.test/head'); INSERT INTO difficulty_tables VALUES ('https://example.test/other', '');")?;
        assert_eq!(
            bmz_urls(&db)?,
            vec!["https://example.test/head", "https://example.test/other"]
        );
        Ok(())
    }

    #[test]
    fn online_replaces_matching_local_rows_and_preserves_other_tables() {
        let source = Source::Beatoraja;
        let meta = Meta {
            title: "Installed chart".into(),
            ..Default::default()
        };
        let mut catalog = Catalog {
            meta: [("sha".into(), meta.clone())].into_iter().collect(),
            hashes: [("md5".into(), "sha".into())].into_iter().collect(),
            charts: vec![
                chart(
                    source,
                    "sha".into(),
                    &meta,
                    "Table".into(),
                    "1".into(),
                    String::new(),
                ),
                chart(
                    source,
                    "sha".into(),
                    &meta,
                    "Custom".into(),
                    "2".into(),
                    String::new(),
                ),
            ],
            notices: vec![],
        };
        let table = Table {
            name: "Table".into(),
            symbol: "★".into(),
            entries: vec![Entry {
                sha256: String::new(),
                md5: "md5".into(),
                title: String::new(),
                artist: String::new(),
                level: "12".into(),
            }],
        };
        merge_tables(
            &mut catalog,
            source,
            [("url".into(), table)].into_iter().collect(),
        );
        assert_eq!(catalog.charts.len(), 2);
        let updated = catalog.charts.iter().find(|c| c.table == "Table").unwrap();
        assert_eq!(updated.level, "12");
        assert_eq!(updated.symbol, "★");
        assert_eq!(updated.title, "Installed chart");
        assert_eq!(
            catalog
                .charts
                .iter()
                .find(|c| c.table == "Custom")
                .unwrap()
                .level,
            "2"
        );
    }
}
