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

const DEFAULT_CACHE_KEY: &str = "bms-online-default";
const DEFAULT_URLS: &[&str] = &[
    "https://classmaterma.github.io/4UE/table.html",
    "https://classmaterma.github.io/8UE/table.html",
    "https://classmaterma.github.io/UE/table.html",
    "https://darksabun.club/table/archive/insane1/",
    "https://darksabun.club/table/archive/normal1/",
    "https://deltabms.yaruki0.net/table/data/dpdelta_head.json",
    "https://deltabms.yaruki0.net/table/data/insane_head.json",
    "https://egret9.github.io/Scramble/",
    "https://hibyethere.github.io/table/",
    "https://ladymade-star.github.io/luminous/",
    "https://lets-go-time-hell.github.io/Delay-joy-table/",
    "https://lets-go-time-hell.github.io/code-stream-table/",
    "http://minddnim.web.fc2.com/sara/3rd_hard/bms_sara_3rd_hard.html",
    "https://monibms.github.io/Dystopia/dystopia.html",
    "https://mplwtch.github.io/Solomon/",
    "https://pmsdifficulty.xxxxxxxx.jp/PMSdifficulty.html",
    "https://pmsdifficulty.xxxxxxxx.jp/_pastoral_insane_table.html",
    "https://pmsdifficulty.xxxxxxxx.jp/_pastoral_upper.html",
    "https://pmsdifficulty.xxxxxxxx.jp/insane_PMSdifficulty.html",
    "https://rattoto10.jounin.jp/table.html",
    "https://rattoto10.jounin.jp/table_insane.html",
    "https://rattoto10.jounin.jp/table_overjoy.html",
    "https://stellabms.xyz/dp/table.html",
    "https://stellabms.xyz/dpst/table.html",
    "https://stellabms.xyz/sl/table.html",
    "https://stellabms.xyz/sl/table_rec.html",
    "https://stellabms.xyz/sn/table.html",
    "https://stellabms.xyz/so/table.html",
    "https://stellabms.xyz/st/table.html",
    "https://stellabms.xyz/st/table_rec.html",
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct TableAddress {
    primary: String,
    alternate: Option<String>,
    saved_in_bmz: bool,
}

impl From<String> for TableAddress {
    fn from(primary: String) -> Self {
        Self {
            primary,
            alternate: None,
            saved_in_bmz: false,
        }
    }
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

fn discover_bmz(root: &Path) -> Result<Vec<TableAddress>> {
    let db = super::super::open_sqlite(&root.join("library.db"))?;
    bmz_urls(&db)
}

fn bmz_urls(db: &rusqlite::Connection) -> Result<Vec<TableAddress>> {
    let source = super::column(db, "difficulty_tables", "source_url")?;
    let header = super::column(db, "difficulty_tables", "head_url")?;
    let legacy = super::column(db, "difficulty_tables", "url")?;
    let mut query = db.prepare(&format!(
        "SELECT {source}, {header}, {legacy}, EXISTS(
            SELECT 1 FROM difficulty_table_entries WHERE table_id = difficulty_tables.id
        ) FROM difficulty_tables"
    ))?;
    let mut urls = Vec::new();
    let rows = query.query_map([], |r| {
        Ok((
            r.get::<_, Option<String>>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, bool>(3)?,
        ))
    })?;
    for row in rows {
        let (source, header, legacy, saved_in_bmz) = row?;
        let mut urls_for_table = [source, legacy, header]
            .into_iter()
            .flatten()
            .filter(|url| !url.trim().is_empty());
        if let Some(primary) = urls_for_table.next() {
            let alternate = urls_for_table.find(|url| url != &primary);
            urls.push(TableAddress {
                primary,
                alternate,
                saved_in_bmz,
            });
        }
    }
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
    let beatoraja = (!config.beatoraja.as_os_str().is_empty())
        .then(|| cache_key(Source::Beatoraja, &config.beatoraja));
    let bmz = (!config.bmz.as_os_str().is_empty()).then(|| {
        let root = bmz_root(&config.bmz);
        let key = cache_key(Source::Bmz, &root);
        (root, key)
    });
    let defaults = DEFAULT_URLS
        .iter()
        .map(|&url| TableAddress::from(url.to_owned()))
        .collect();
    // Reuse matching downloads from the player caches when upgrading offline.
    let previous = std::iter::once(DEFAULT_CACHE_KEY)
        .chain(bmz.iter().map(|(_, key)| key.as_str()))
        .chain(beatoraja.as_deref());
    let mut errors = refresh(defaults, previous, &[DEFAULT_CACHE_KEY]);
    if let Some((root, key)) = &bmz {
        match discover_bmz(root) {
            Ok(urls) if !urls.is_empty() => {
                // BMZ's registered locations take precedence for the shared BMS view.
                let keys: Vec<_> = std::iter::once(key.as_str())
                    .chain(beatoraja.as_deref())
                    .collect();
                errors.extend(refresh_registered(urls, &keys));
                return errors;
            }
            Ok(_) => errors.extend(refresh_registered(Vec::new(), &[key])),
            Err(error) => errors.push(format!("BMZ Player: {error:#}")),
        }
    }
    if let Some(key) = beatoraja.as_deref() {
        match discover_beatoraja(&config.beatoraja) {
            Ok(urls) => {
                errors.extend(refresh_registered(
                    urls.into_iter().map(TableAddress::from).collect(),
                    &[key],
                ));
            }
            Err(error) => errors.push(format!("beatoraja: {error:#}")),
        }
    }
    errors
}

fn refresh_registered(mut urls: Vec<TableAddress>, keys: &[&str]) -> Vec<String> {
    urls.retain(|address| !DEFAULT_URLS.contains(&address.primary.as_str()));
    refresh(urls, keys.iter().copied(), keys)
}

fn load_registered(address: &TableAddress, load: impl Fn(&str) -> Result<Table>) -> Result<Table> {
    load(&address.primary).or_else(|error| match &address.alternate {
        Some(url) => {
            load(url).with_context(|| format!("{url} (also tried registered URL: {error:#})"))
        }
        None => Err(error),
    })
}

fn refresh<'a>(
    mut urls: Vec<TableAddress>,
    previous_keys: impl IntoIterator<Item = &'a str>,
    keys: &[&str],
) -> Vec<String> {
    let mut errors = Vec::new();
    urls.sort_by(|left, right| left.primary.cmp(&right.primary));
    urls.dedup_by(|left, right| left.primary == right.primary);
    let previous: Vec<HashMap<String, Table>> = previous_keys
        .into_iter()
        .filter_map(super::super::table_download::read_cache)
        .collect();
    let mut cached: HashMap<String, Table> = urls
        .iter()
        .filter_map(|address| {
            previous
                .iter()
                .find_map(|entries| {
                    entries
                        .get(&address.primary)
                        .or_else(|| entries.get(address.alternate.as_ref()?))
                })
                .map(|table| (address.primary.clone(), table.clone()))
        })
        .collect();
    for group in urls.chunks(4) {
        let results = std::thread::scope(|scope| {
            let jobs: Vec<_> = group
                .iter()
                .map(|address| scope.spawn(|| load_registered(address, load_table)))
                .collect();
            jobs.into_iter()
                .map(|job| {
                    job.join()
                        .unwrap_or_else(|_| Err(anyhow!("table fetch thread failed")))
                })
                .collect::<Vec<_>>()
        });
        for (address, result) in group.iter().zip(results) {
            match result {
                Ok(table) => {
                    cached.insert(address.primary.clone(), table);
                }
                Err(error) if !address.saved_in_bmz && !cached.contains_key(&address.primary) => {
                    errors.push(format!("{}: {error:#}", address.primary));
                }
                Err(_) => {}
            }
        }
    }
    for key in keys {
        if let Err(error) = super::super::table_download::write_cache(key, &cached) {
            errors.push(format!("{key}: {error:#}"));
        }
    }
    errors
}

pub(super) fn merge(catalog: &mut Catalog, source: Source, root: &Path) {
    let mut cached: HashMap<String, Table> =
        super::super::table_download::read_cache(&cache_key(source, root)).unwrap_or_default();
    cached.extend(cached_defaults());
    merge_tables(catalog, source, cached);
}

fn cached_defaults() -> HashMap<String, Table> {
    super::super::table_download::read_cache(DEFAULT_CACHE_KEY).unwrap_or_default()
}

pub fn default_charts() -> Vec<crate::model::Chart> {
    let mut catalog = Catalog::default();
    merge_tables(&mut catalog, Source::Beatoraja, cached_defaults());
    catalog.charts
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
        db.execute_batch(
            "CREATE TABLE difficulty_tables (id INTEGER, source_url TEXT, head_url TEXT);
             CREATE TABLE difficulty_table_entries (table_id INTEGER);
             INSERT INTO difficulty_tables VALUES (1, 'https://example.test/page', 'https://example.test/head');
             INSERT INTO difficulty_tables VALUES (2, NULL, 'https://example.test/other');
             INSERT INTO difficulty_table_entries VALUES (1);",
        )?;
        assert_eq!(
            bmz_urls(&db)?,
            vec![
                TableAddress {
                    primary: "https://example.test/page".into(),
                    alternate: Some("https://example.test/head".into()),
                    saved_in_bmz: true,
                },
                TableAddress::from("https://example.test/other".to_owned()),
            ]
        );
        Ok(())
    }

    #[test]
    fn saved_header_is_only_used_when_registered_url_fails() -> Result<()> {
        let address = TableAddress {
            primary: "https://example.test/page".into(),
            alternate: Some("https://example.test/head".into()),
            saved_in_bmz: true,
        };
        let visits = std::cell::RefCell::new(Vec::new());
        let load = |url: &str| {
            visits.borrow_mut().push(url.to_owned());
            if url == address.primary {
                return Err(anyhow!("HTTP 404"));
            }
            Ok(Table {
                name: "Table".into(),
                symbol: String::new(),
                entries: Vec::new(),
            })
        };
        assert_eq!(load_registered(&address, load)?.name, "Table");
        assert_eq!(
            *visits.borrow(),
            [address.primary, address.alternate.unwrap()]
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
            courses: HashMap::new(),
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
