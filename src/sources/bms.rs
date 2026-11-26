use super::open_sqlite;
use crate::model::{BmzInput, BmzRule, Chart, Import, Kind, Lamp, Play, Source};
use anyhow::{Context, Result};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

#[path = "bms_activity.rs"]
mod activity;
#[path = "bms_online.rs"]
mod online;

pub use online::refresh_tables;

#[derive(Clone, Default, Serialize, Deserialize)]
struct Meta {
    title: String,
    artist: String,
    mode: String,
    level: String,
    notes: i64,
    length_ms: Option<i64>,
}

#[derive(Serialize, Deserialize)]
struct Catalog {
    meta: HashMap<String, Meta>,
    #[serde(default)]
    hashes: HashMap<String, String>,
    charts: Vec<Chart>,
    notices: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct CachedCatalog {
    version: u32,
    root: PathBuf,
    fingerprint: String,
    catalog: Catalog,
}

// Cache failures never prevent a full catalog import.
fn cached_catalog(
    source: Source,
    root: &Path,
    force: bool,
    read: impl FnOnce() -> Result<Catalog>,
) -> Result<Catalog> {
    cached_catalog_in(
        &crate::worker::data_dir().join("catalog-cache"),
        source,
        root,
        force,
        read,
    )
}

fn cached_catalog_in(
    dir: &Path,
    source: Source,
    root: &Path,
    force: bool,
    read: impl FnOnce() -> Result<Catalog>,
) -> Result<Catalog> {
    let name = match source {
        Source::Bmz => "bmz.json",
        Source::Beatoraja => "beatoraja.json",
        _ => return read(),
    };
    let path = dir.join(name);
    let fingerprint = super::fingerprint::catalog(source, root);
    if !force && fingerprint.is_some() {
        let cached = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<CachedCatalog>(&bytes).ok());
        if let Some(cache) = cached {
            if cache.version == 1
                && cache.root == root
                && Some(&cache.fingerprint) == fingerprint.as_ref()
                && super::fingerprint::catalog(source, root) == fingerprint
            {
                return Ok(cache.catalog);
            }
        }
    }
    let catalog = read()?;
    // A table that could not be read may recover without its metadata changing.
    if !catalog.notices.is_empty() {
        return Ok(catalog);
    }
    if let Some(key) = fingerprint {
        if super::fingerprint::catalog(source, root).as_ref() == Some(&key) {
            let entry = CachedCatalog {
                version: 1,
                root: root.to_owned(),
                fingerprint: key,
                catalog,
            };
            if let Ok(bytes) = serde_json::to_vec(&entry) {
                if std::fs::create_dir_all(dir).is_ok() {
                    let temp = dir.join(format!("{name}.{}.tmp", std::process::id()));
                    if std::fs::write(&temp, bytes).is_ok() {
                        let _ = std::fs::rename(&temp, &path);
                    }
                    let _ = std::fs::remove_file(temp);
                }
            }
            return Ok(entry.catalog);
        }
    }
    Ok(catalog)
}
fn lamp(n: i64) -> Option<Lamp> {
    let name = match n {
        0 => "No Play",
        1 => "Failed",
        2 => "Assist Easy",
        3 => "Light Assist Easy",
        4 => "Easy",
        5 => "Normal",
        6 => "Hard",
        7 => "Ex Hard",
        8 => "Full Combo",
        9 => "Perfect",
        10 => "Max",
        _ => return None,
    };
    Some(Lamp {
        rank: n as i32,
        name: name.to_string(),
    })
}
fn bmz_lamp(s: &str) -> Option<Lamp> {
    let n = match s.to_ascii_lowercase().replace(['_', ' ', '-'], "").as_str() {
        "noplay" => 0,
        "failed" | "fail" => 1,
        "assisteasy" => 2,
        "lightassisteasy" => 3,
        "easy" => 4,
        "normal" | "clear" => 5,
        "hard" => 6,
        "exhard" => 7,
        "fullcombo" => 8,
        "perfect" => 9,
        "max" => 10,
        _ => return None,
    };
    lamp(n)
}
struct RecordedScore {
    source: Source,
    id: String,
    chart: String,
    variant: String,
    at: i64,
    score: Option<i64>,
    max: i64,
    lamp: Option<Lamp>,
    kind: Kind,
    misses: Option<i64>,
    options: String,
    bmz_rule: Option<BmzRule>,
    bmz_input: Option<BmzInput>,
}

fn make_play(meta: &HashMap<String, Meta>, record: RecordedScore) -> Play {
    let RecordedScore {
        source,
        id,
        chart,
        variant,
        at,
        score,
        max,
        lamp,
        kind,
        misses,
        options,
        bmz_rule,
        bmz_input,
    } = record;
    let m = meta.get(&chart).cloned().unwrap_or_default();
    Play {
        source,
        id,
        chart,
        title: m.title,
        artist: m.artist,
        mode: m.mode,
        level: m.level,
        variant,
        at: (at > 0).then_some(at),
        score,
        exscore: None,
        max_score: (max > 0).then_some(max),
        chart_score: None,
        accuracy: score
            .filter(|_| max > 0)
            .map(|s| s as f64 * 100.0 / max as f64),
        lamp,
        kind,
        misses,
        estimated_presses: None,
        estimated_seconds: None,
        total_notes: (max >= 2).then_some(max / 2),
        options,
        bmz_rule,
        bmz_input,
    }
}
fn column(db: &rusqlite::Connection, table: &str, name: &str) -> Result<String> {
    let mut q = db.prepare(&format!("PRAGMA table_info({table})"))?;
    for col in q.query_map([], |r| r.get::<_, String>(1))? {
        if col? == name {
            return Ok(name.into());
        }
    }
    Ok("NULL".into())
}
fn rule(s: &str) -> Option<BmzRule> {
    match s.to_ascii_lowercase().replace(['_', '-', ' '], "").as_str() {
        "lr2oraja" | "lr2" => Some(BmzRule::Lr2oraja),
        "beatoraja" => Some(BmzRule::Beatoraja),
        _ => None,
    }
}
fn input(s: &str) -> Option<BmzInput> {
    match s.to_ascii_lowercase().as_str() {
        "keyboard" => Some(BmzInput::Keyboard),
        "controller" => Some(BmzInput::Controller),
        _ => None,
    }
}
fn bp(n: Option<i64>) -> Option<i64> {
    n.filter(|n| *n >= 0 && *n < i32::MAX as i64)
}
// BMSPlayer stores 1P + 10 * 2P + 100 * double option in ScoreData.option.
fn beatoraja_options(option: Option<i64>) -> String {
    let Some(n) = option.filter(|n| *n >= 0) else {
        return String::new();
    };
    let names = [
        "NORMAL",
        "MIRROR",
        "RANDOM",
        "R-RANDOM",
        "S-RANDOM",
        "SPIRAL",
        "H-RANDOM",
        "ALL-SCR",
        "RANDOM-EX",
        "S-RANDOM-EX",
    ];
    let name = |i: i64| names.get(i as usize).copied().unwrap_or("?");
    let mut result = format!("1P {}", name(n % 10));
    if n >= 10 {
        result.push_str(&format!(" / 2P {}", name((n / 10) % 10)));
    }
    if n >= 100 {
        result.push_str(&format!(" / double {}", n / 100));
    }
    result
}
fn chart(
    source: Source,
    id: String,
    meta: &Meta,
    table: String,
    level: String,
    symbol: String,
) -> Chart {
    Chart {
        source,
        id,
        title: meta.title.clone(),
        artist: meta.artist.clone(),
        mode: meta.mode.clone(),
        level,
        table,
        symbol,
    }
}
fn id_for(sha: &str, md5: &str, hashes: &HashMap<String, String>) -> String {
    if !sha.is_empty() {
        sha.to_ascii_lowercase()
    } else {
        hashes
            .get(&md5.to_ascii_lowercase())
            .cloned()
            .unwrap_or_else(|| md5.to_ascii_lowercase())
    }
}
pub(super) fn profile_or<'a>(name: &'a str, default: &'a str) -> &'a str {
    if name.is_empty() {
        default
    } else {
        name
    }
}

pub(super) fn bmz_root(root: &Path) -> PathBuf {
    if root.join("library.db").exists() {
        return root.to_owned();
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("BMZ Player"))
        .unwrap_or_else(|| root.to_owned())
}
fn bmz_catalog(root: &Path) -> Result<Catalog> {
    let db = open_sqlite(&root.join("library.db"))?;
    let mut out = Import::default();
    let mut meta = HashMap::new();
    let mut hashes = HashMap::new();
    let mut library_seen = HashSet::new();
    let length_ms = column(&db, "charts", "length_ms")?;
    let mut q = db.prepare(&format!(
        "SELECT sha256,md5,title,artist,mode,play_level,total_notes,{length_ms} FROM charts"
    ))?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            Meta {
                title: r.get(2)?,
                artist: r.get(3)?,
                mode: r.get(4)?,
                level: r.get(5)?,
                notes: r.get(6)?,
                length_ms: r.get(7)?,
            },
        ))
    })? {
        let (sha, md5, m) = row?;
        let sha = sha.to_ascii_lowercase();
        if sha.is_empty() {
            continue;
        }
        hashes.insert(md5.to_ascii_lowercase(), sha.clone());
        meta.entry(sha.clone()).or_insert_with(|| m.clone());
        if library_seen.insert(sha.clone()) {
            out.charts.push(chart(
                Source::Bmz,
                sha,
                &m,
                String::new(),
                m.level.clone(),
                String::new(),
            ));
        }
    }
    let mut seen = HashSet::new();
    let symbol = column(&db, "difficulty_tables", "symbol")?;
    let mut q=db.prepare(&format!("SELECT t.name,e.level,e.sha256,e.md5,e.title,e.artist,{symbol} FROM difficulty_table_entries e JOIN difficulty_tables t ON t.id=e.table_id"))?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, Option<String>>(6)?,
        ))
    })? {
        let (table, level, sha, md5, title, artist, symbol) = row?;
        let id = id_for(&sha, &md5, &hashes);
        if id.is_empty() || !seen.insert((table.clone(), id.clone())) {
            continue;
        }
        let m = meta.get(&id).cloned().unwrap_or(Meta {
            title,
            artist,
            ..Default::default()
        });
        out.charts.push(chart(
            Source::Bmz,
            id,
            &m,
            table,
            level,
            symbol.unwrap_or_default(),
        ));
    }
    Ok(Catalog {
        meta,
        hashes,
        charts: out.charts,
        notices: out.notices,
    })
}

pub fn bmz_with_refresh(root: &Path, profile: &str, force: bool) -> Result<Import> {
    let root = bmz_root(root);
    let mut catalog = cached_catalog(Source::Bmz, &root, force, || bmz_catalog(&root))?;
    online::merge(&mut catalog, Source::Bmz, &root);
    let meta = &catalog.meta;
    let mut out = Import {
        charts: catalog.charts,
        incomplete: !catalog.notices.is_empty(),
        notices: catalog.notices,
        ..Import::default()
    };
    let profile = profile_or(profile, "default");
    let score_path = root.join("profiles").join(profile).join("score.db");
    let scores = open_sqlite(&score_path)
        .with_context(|| format!("opening BMZ profile {}", score_path.display()))?;
    let cols = [
        "bp",
        "source_min_bp",
        "device_type",
        "arrange",
        "arrange_2p",
        "gauge_option",
        "assist_mask",
        "applied_double_option",
    ]
    .map(|c| column(&scores, "score_history", c))
    .into_iter()
    .collect::<Result<Vec<_>>>()?;
    let replay_path = column(&scores, "score_history", "replay_path")?;
    let judgments = [
        "fast_pgreat",
        "slow_pgreat",
        "fast_great",
        "slow_great",
        "fast_good",
        "slow_good",
        "fast_bad",
        "slow_bad",
        "fast_empty_poor",
        "slow_empty_poor",
    ]
    .map(|c| column(&scores, "score_history", c))
    .into_iter()
    .collect::<Result<Vec<_>>>()?;
    let sql = format!("SELECT id,chart_sha256,ln_policy,rule_mode,played_at,ex_score,total_notes,clear_type,source_kind,autoplay,double_option,{}, {replay_path}, {} FROM score_history", cols.iter().enumerate().map(|(i,c)| if i >= 2 {format!("CAST({c} AS TEXT)")} else {c.clone()}).collect::<Vec<_>>().join(","), judgments.join(","));
    let mut q = scores.prepare(&sql)?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, i64>(9)?,
            r.get::<_, String>(10)?,
            r.get::<_, Option<i64>>(11)?,
            r.get::<_, Option<i64>>(12)?,
            r.get::<_, Option<String>>(13)?,
            r.get::<_, Option<String>>(14)?,
            r.get::<_, Option<String>>(15)?,
            r.get::<_, Option<String>>(16)?,
            r.get::<_, Option<String>>(17)?,
            r.get::<_, Option<String>>(18)?,
            r.get::<_, Option<String>>(19)?,
            (20..30)
                .map(|i| r.get::<_, Option<i64>>(i))
                .collect::<rusqlite::Result<Vec<_>>>()?,
        ))
    })? {
        let (
            id,
            hash,
            ln,
            rule_mode,
            at,
            score,
            notes,
            clear,
            origin,
            autoplay,
            double,
            misses,
            min_bp,
            device,
            arrange,
            arrange2,
            gauge,
            assist,
            applied_double,
            replay_path,
            judgments,
        ) = row?;
        if autoplay != 0 {
            continue;
        }
        let kind = if origin == "Local" {
            Kind::Attempt
        } else {
            Kind::Snapshot
        };
        let mut play = make_play(
            &meta,
            RecordedScore {
                source: Source::Bmz,
                id: format!("history:{id}:{origin}"),
                chart: hash.to_ascii_lowercase(),
                variant: format!("{rule_mode} / {ln} / {double}"),
                at,
                score: Some(score),
                max: notes * 2,
                lamp: bmz_lamp(&clear),
                kind,
                misses: bp(if origin == "Local" {
                    misses
                } else {
                    min_bp.or(misses)
                }),
                options: [
                    ("1P", arrange),
                    ("2P", arrange2),
                    ("LN", Some(ln)),
                    ("Gauge", gauge),
                    ("Assist", assist),
                    ("Double", applied_double),
                ]
                .into_iter()
                .filter_map(|(k, v)| v.filter(|v| !v.is_empty()).map(|v| format!("{k}: {v}")))
                .collect::<Vec<_>>()
                .join(" / "),
                bmz_rule: rule(&rule_mode),
                // BMZ also records the input category assigned to migrated history.
                bmz_input: device.as_deref().and_then(input),
            },
        );
        if kind == Kind::Attempt {
            let estimate = replay_path
                .as_deref()
                .and_then(|name| activity::replay(&root.join("profiles").join(profile), name));
            play.estimated_presses = estimate.and_then(|e| e.presses).or_else(|| {
                judgments.iter().any(Option::is_some).then(|| {
                    judgments
                        .iter()
                        .flatten()
                        .filter(|v| **v >= 0)
                        .fold(0u64, |sum, v| sum.saturating_add(*v as u64))
                })
            });
            play.estimated_seconds = estimate.and_then(|e| e.seconds).or_else(|| {
                play.lamp
                    .as_ref()
                    .filter(|l| l.rank >= 2)
                    .and_then(|_| meta.get(&play.chart))
                    .and_then(|m| m.length_ms)
                    .filter(|n| *n > 0)
                    .map(|n| n as u64 / 1000)
            });
        }
        out.plays.push(play);
    }
    let minbp = column(&scores, "score_best", "bp")?;
    let mut q=scores.prepare(&format!("SELECT chart_sha256,ln_policy,double_option,rule_mode,played_at,ex_score,clear_type,{minbp} FROM score_best"))?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, Option<i64>>(7)?,
        ))
    })? {
        let (hash, ln, double, rule_mode, at, score, clear, misses) = row?;
        let hash = hash.to_ascii_lowercase();
        let notes = meta.get(&hash).map_or(0, |m| m.notes);
        let variant = format!("{rule_mode} / {ln} / {double}");
        out.plays.push(make_play(
            &meta,
            RecordedScore {
                source: Source::Bmz,
                id: format!("best:{hash}:{variant}"),
                chart: hash,
                variant,
                at,
                score: Some(score),
                max: notes * 2,
                lamp: bmz_lamp(&clear),
                kind: Kind::Snapshot,
                misses: bp(misses),
                options: String::new(),
                bmz_rule: rule(&rule_mode),
                bmz_input: None,
            },
        ));
    }
    out.notices.push("BMZ のローカル履歴をプレーとして取り込みます。移行済みの記録と score_best はベスト記録として扱います。".into());
    Ok(out)
}

fn beatoraja_catalog(root: &Path) -> Result<Catalog> {
    let mut out = Import::default();
    let mut meta = HashMap::new();
    let mut hashes = HashMap::new();
    let db = open_sqlite(&root.join("songdata.db"))?;
    let mut q=db.prepare("SELECT sha256,md5,coalesce(title,''),coalesce(artist,''),coalesce(mode,0),coalesce(level,0),coalesce(notes,0) FROM song")?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
        ))
    })? {
        let (sha, md5, title, artist, mode, level, notes) = row?;
        let sha = sha.to_ascii_lowercase();
        if sha.is_empty() {
            continue;
        }
        let m = Meta {
            title,
            artist,
            mode: format!("{mode}K"),
            level: level.to_string(),
            notes,
            length_ms: None,
        };
        hashes.insert(md5.to_ascii_lowercase(), sha.clone());
        if let std::collections::hash_map::Entry::Vacant(slot) = meta.entry(sha) {
            out.charts.push(chart(
                Source::Beatoraja,
                slot.key().clone(),
                &m,
                String::new(),
                m.level.clone(),
                String::new(),
            ));
            slot.insert(m);
        }
    }
    let mut seen = HashSet::new();
    let table_dir = root.join("table");
    if table_dir.is_dir() {
        for entry in std::fs::read_dir(table_dir)? {
            let path = entry?.path();
            if path.extension().and_then(|x| x.to_str()) != Some("bmt") {
                continue;
            }
            let result = (|| -> Result<()> {
                let mut raw = String::new();
                GzDecoder::new(File::open(&path)?).read_to_string(&mut raw)?;
                let data: Value = serde_json::from_str(&raw)?;
                let table = data["name"].as_str().unwrap_or("").to_owned();
                if let Some(folders) = data["folder"].as_array() {
                    for folder in folders {
                        let level = folder["name"].as_str().unwrap_or("").to_owned();
                        if let Some(songs) = folder["songs"].as_array() {
                            for song in songs {
                                let id = id_for(
                                    song["sha256"].as_str().unwrap_or(""),
                                    song["md5"].as_str().unwrap_or(""),
                                    &hashes,
                                );
                                if id.is_empty() || !seen.insert((table.clone(), id.clone())) {
                                    continue;
                                }
                                let m = meta.get(&id).cloned().unwrap_or(Meta {
                                    title: song["title"].as_str().unwrap_or("").into(),
                                    artist: song["artist"].as_str().unwrap_or("").into(),
                                    ..Default::default()
                                });
                                out.charts.push(chart(
                                    Source::Beatoraja,
                                    id,
                                    &m,
                                    table.clone(),
                                    level.clone(),
                                    String::new(),
                                ));
                            }
                        }
                    }
                }
                Ok(())
            })();
            if let Err(e) = result {
                out.notices
                    .push(format!("Could not read table {}: {e:#}", path.display()));
            }
        }
    }
    Ok(Catalog {
        meta,
        hashes,
        charts: out.charts,
        notices: out.notices,
    })
}

pub fn beatoraja_with_refresh(root: &Path, profile: &str, force: bool) -> Result<Import> {
    let mut catalog = cached_catalog(Source::Beatoraja, root, force, || beatoraja_catalog(root))?;
    online::merge(&mut catalog, Source::Beatoraja, root);
    let meta = &catalog.meta;
    let mut out = Import {
        charts: catalog.charts,
        incomplete: !catalog.notices.is_empty(),
        notices: catalog.notices,
        ..Import::default()
    };
    let profile = profile_or(profile, "player1");
    let dir = root.join("player").join(profile);
    let db = open_sqlite(&dir.join("score.db"))?;
    out.player_activity = activity::player(&db);
    let minbp = column(&db, "score", "minbp")?;
    let mut q = db.prepare(&format!(
        "SELECT sha256,mode,clear,epg,lpg,egr,lgr,notes,date,{minbp} FROM score"
    ))?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, i64>(7)?,
            r.get::<_, i64>(8)?,
            r.get::<_, Option<i64>>(9)?,
        ))
    })? {
        let (hash, mode, clear, epg, lpg, egr, lgr, notes, at, misses) = row?;
        let hash = hash.to_ascii_lowercase();
        out.plays.push(make_play(
            &meta,
            RecordedScore {
                source: Source::Beatoraja,
                id: format!("best:{hash}:{mode}"),
                chart: hash,
                variant: format!("LN mode {mode}"),
                at,
                score: Some((epg + lpg) * 2 + egr + lgr),
                max: notes * 2,
                lamp: lamp(clear),
                kind: Kind::Snapshot,
                misses: bp(misses),
                options: String::new(),
                bmz_rule: None,
                bmz_input: None,
            },
        ));
    }
    let mut recorded_attempts = HashSet::new();
    let datalog = dir.join("scoredatalog.db");
    if datalog.exists() {
        let db = open_sqlite(&datalog)?;
        let legacy_key: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('scoredatalog') WHERE pk > 0)",
            [],
            |r| r.get(0),
        )?;
        let minbp = column(&db, "scoredatalog", "minbp")?;
        let option = column(&db, "scoredatalog", "option")?;
        let mut q = db.prepare(&format!("SELECT rowid,sha256,mode,clear,epg,lpg,egr,lgr,notes,date,{minbp},{option} FROM scoredatalog"))?;
        for row in q.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, i64>(9)?,
                r.get::<_, Option<i64>>(10)?,
                r.get::<_, Option<i64>>(11)?,
            ))
        })? {
            let (id, hash, mode, clear, epg, lpg, egr, lgr, notes, at, misses, option) = row?;
            let hash = hash.to_ascii_lowercase();
            recorded_attempts.insert((hash.clone(), mode, at));
            out.plays.push(make_play(
                &meta,
                RecordedScore {
                    source: Source::Beatoraja,
                    id: format!("attempt:{hash}:{mode}:{at}:{id}"),
                    chart: hash,
                    variant: format!("LN mode {mode}"),
                    at,
                    score: Some((epg + lpg) * 2 + egr + lgr),
                    max: notes * 2,
                    lamp: lamp(clear),
                    kind: Kind::Attempt,
                    misses: bp(misses),
                    options: beatoraja_options(option),
                    bmz_rule: None,
                    bmz_input: None,
                },
            ));
        }
        if legacy_key {
            out.notices.push(
                "旧版の scoredatalog には、譜面・モードごとに最後に保存されたプレーが残ります。"
                    .into(),
            );
        }
    }
    let log = dir.join("scorelog.db");
    if log.exists() {
        let db = open_sqlite(&log)?;
        let misses = column(&db, "scorelog", "minbp")?;
        let mut q = db.prepare(&format!(
            "SELECT rowid,sha256,mode,clear,score,date,{misses} FROM scorelog"
        ))?;
        for row in q.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, Option<i64>>(6)?,
            ))
        })? {
            let (id, hash, mode, clear, score, at, misses) = row?;
            let hash = hash.to_ascii_lowercase();
            if recorded_attempts.contains(&(hash.clone(), mode, at)) {
                continue;
            }
            let notes = meta.get(&hash).map_or(0, |m| m.notes);
            out.plays.push(make_play(
                &meta,
                RecordedScore {
                    source: Source::Beatoraja,
                    id: format!("update:{hash}:{mode}:{at}:{id}"),
                    chart: hash,
                    variant: format!("LN mode {mode}"),
                    at,
                    score: Some(score),
                    max: notes * 2,
                    lamp: lamp(clear),
                    kind: Kind::Update,
                    misses: bp(misses),
                    options: String::new(),
                    bmz_rule: None,
                    bmz_input: None,
                },
            ));
        }
    }
    out.notices.push(
        "scoredatalog のプレー、scorelog の記録更新、score.db のベスト記録を読み込みます。".into(),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_catalog_after_score_changes_and_rebuilds_on_table_changes() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "rhythstats-bms-catalog-test-{}",
            std::process::id()
        ));
        let cache = dir.join("cache");
        std::fs::create_dir_all(dir.join("table"))?;
        std::fs::write(dir.join("songdata.db"), b"catalog")?;
        let read = || {
            Ok(Catalog {
                meta: HashMap::new(),
                hashes: HashMap::new(),
                charts: vec![],
                notices: vec![],
            })
        };
        let source = Source::Beatoraja;
        cached_catalog_in(&cache, source, &dir, true, read)?;
        std::fs::write(dir.join("score.db"), b"new score")?;
        cached_catalog_in(&cache, source, &dir, false, || {
            panic!("unexpected catalog scan")
        })?;
        std::fs::write(dir.join("table/example.bmt"), b"updated table")?;
        assert!(
            cached_catalog_in(&cache, source, &dir, false, || anyhow::bail!("cache miss")).is_err()
        );
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn recognizes_local_bmz_classifications_and_legacy_columns() {
        assert!(matches!(rule("Lr2Oraja"), Some(BmzRule::Lr2oraja)));
        assert!(matches!(rule("Beatoraja"), Some(BmzRule::Beatoraja)));
        assert!(matches!(input("keyboard"), Some(BmzInput::Keyboard)));
        assert!(matches!(input("controller"), Some(BmzInput::Controller)));
        assert!(input("unknown").is_none());
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute("CREATE TABLE score_history (bp INTEGER)", [])
            .unwrap();
        assert_eq!(column(&db, "score_history", "bp").unwrap(), "bp");
        assert_eq!(column(&db, "score_history", "device_type").unwrap(), "NULL");
        assert_eq!(beatoraja_options(Some(2)), "1P RANDOM");
        assert_eq!(beatoraja_options(Some(21)), "1P MIRROR / 2P RANDOM");
    }
}
