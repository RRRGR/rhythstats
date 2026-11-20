use super::open_sqlite;
use crate::model::{Chart, Import, Kind, Lamp, Play, Source};
use anyhow::{Context, Result};
use flate2::read::GzDecoder;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Default)]
struct Meta {
    title: String,
    artist: String,
    mode: String,
    level: String,
    notes: i64,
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
        max_score: (max > 0).then_some(max),
        accuracy: score
            .filter(|_| max > 0)
            .map(|s| s as f64 * 100.0 / max as f64),
        lamp,
        kind,
    }
}
fn chart(source: Source, id: String, meta: &Meta, table: String, level: String) -> Chart {
    Chart {
        source,
        id,
        title: meta.title.clone(),
        artist: meta.artist.clone(),
        mode: meta.mode.clone(),
        level,
        table,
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
fn bmz_root(root: &Path) -> PathBuf {
    if root.join("library.db").exists() {
        return root.to_owned();
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("BMZ Player"))
        .unwrap_or_else(|| root.to_owned())
}
pub fn bmz(root: &Path, profile: &str) -> Result<Import> {
    let root = bmz_root(root);
    let db = open_sqlite(&root.join("library.db"))?;
    let mut out = Import::default();
    let mut meta = HashMap::new();
    let mut hashes = HashMap::new();
    let mut library_seen = HashSet::new();
    let mut q =
        db.prepare("SELECT sha256,md5,title,artist,mode,play_level,total_notes FROM charts")?;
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
            out.charts
                .push(chart(Source::Bmz, sha, &m, String::new(), m.level.clone()));
        }
    }
    let mut seen = HashSet::new();
    let mut q=db.prepare("SELECT t.name,e.level,e.sha256,e.md5,e.title,e.artist FROM difficulty_table_entries e JOIN difficulty_tables t ON t.id=e.table_id")?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
        ))
    })? {
        let (table, level, sha, md5, title, artist) = row?;
        let id = id_for(&sha, &md5, &hashes);
        if id.is_empty() || !seen.insert((table.clone(), id.clone())) {
            continue;
        }
        let m = meta.get(&id).cloned().unwrap_or(Meta {
            title,
            artist,
            ..Default::default()
        });
        out.charts.push(chart(Source::Bmz, id, &m, table, level));
    }
    let profile = if profile.is_empty() {
        "default"
    } else {
        profile
    };
    let score_path = root.join("profiles").join(profile).join("score.db");
    let scores = open_sqlite(&score_path)
        .with_context(|| format!("opening BMZ profile {}", score_path.display()))?;
    let mut q=scores.prepare("SELECT id,chart_sha256,ln_policy,rule_mode,played_at,ex_score,total_notes,clear_type,source_kind,autoplay,double_option FROM score_history")?;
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
        ))
    })? {
        let (id, hash, ln, rule, at, score, notes, clear, origin, autoplay, double) = row?;
        if autoplay != 0 {
            continue;
        }
        let kind = if origin == "Local" {
            Kind::Attempt
        } else {
            Kind::Snapshot
        };
        out.plays.push(make_play(
            &meta,
            RecordedScore {
                source: Source::Bmz,
                id: format!("history:{id}:{origin}"),
                chart: hash.to_ascii_lowercase(),
                variant: format!("{rule} / {ln} / {double}"),
                at,
                score: Some(score),
                max: notes * 2,
                lamp: bmz_lamp(&clear),
                kind,
            },
        ));
    }
    let mut q=scores.prepare("SELECT chart_sha256,ln_policy,double_option,rule_mode,played_at,ex_score,clear_type FROM score_best")?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, String>(6)?,
        ))
    })? {
        let (hash, ln, double, rule, at, score, clear) = row?;
        let hash = hash.to_ascii_lowercase();
        let notes = meta.get(&hash).map_or(0, |m| m.notes);
        let variant = format!("{rule} / {ln} / {double}");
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
            },
        ));
    }
    out.notices.push("BMZ のローカル履歴をプレーとして取り込みます。移行済みの記録と score_best はベスト記録として扱います。".into());
    Ok(out)
}

pub fn beatoraja(root: &Path, profile: &str) -> Result<Import> {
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
        };
        hashes.insert(md5.to_ascii_lowercase(), sha.clone());
        if let std::collections::hash_map::Entry::Vacant(slot) = meta.entry(sha) {
            out.charts.push(chart(
                Source::Beatoraja,
                slot.key().clone(),
                &m,
                String::new(),
                m.level.clone(),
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
    let profile = if profile.is_empty() {
        "player1"
    } else {
        profile
    };
    let dir = root.join("player").join(profile);
    let db = open_sqlite(&dir.join("score.db"))?;
    let mut q = db.prepare("SELECT sha256,mode,clear,epg,lpg,egr,lgr,notes,date FROM score")?;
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
        ))
    })? {
        let (hash, mode, clear, epg, lpg, egr, lgr, notes, at) = row?;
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
        let mut q = db.prepare(
            "SELECT rowid,sha256,mode,clear,epg,lpg,egr,lgr,notes,date FROM scoredatalog",
        )?;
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
            ))
        })? {
            let (id, hash, mode, clear, epg, lpg, egr, lgr, notes, at) = row?;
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
        let mut q = db.prepare("SELECT rowid,sha256,mode,clear,score,date FROM scorelog")?;
        for row in q.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })? {
            let (id, hash, mode, clear, score, at) = row?;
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
                },
            ));
        }
    }
    out.notices.push(
        "scoredatalog のプレー、scorelog の記録更新、score.db のベスト記録を読み込みます。".into(),
    );
    Ok(out)
}
