use super::open_sqlite;
use crate::model::{course_chart_id, BmzInput, BmzRule, Chart, Import, Kind, Lamp, Play, Source};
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

pub use online::{default_charts, refresh_tables};

#[derive(Clone, Default, Serialize, Deserialize)]
struct Meta {
    title: String,
    artist: String,
    mode: String,
    level: String,
    notes: i64,
    length_ms: Option<i64>,
}

#[derive(Default, Serialize, Deserialize)]
struct Catalog {
    meta: HashMap<String, Meta>,
    #[serde(default)]
    hashes: HashMap<String, String>,
    #[serde(default)]
    courses: HashMap<String, CourseMeta>,
    charts: Vec<Chart>,
    notices: Vec<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct CourseMeta {
    title: String,
    chart_count: usize,
    mode: String,
    max_score: i64,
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
            if cache.version == 2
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
                version: 2,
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

fn course_stage_count(hash: &str) -> Option<usize> {
    let count = hash.len() / 64;
    (count > 1 && hash.len() % 64 == 0 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then_some(count)
}

fn add_course_meta(
    course: &Value,
    hashes: &HashMap<String, String>,
    meta: &HashMap<String, Meta>,
    courses: &mut HashMap<String, CourseMeta>,
) {
    if let Some(items) = course.as_array() {
        for item in items {
            add_course_meta(item, hashes, meta, courses);
        }
        return;
    }
    if let Some(items) = course.get("course").and_then(Value::as_array) {
        add_course_meta(&Value::Array(items.clone()), hashes, meta, courses);
        return;
    }
    let songs = ["hash", "songs", "charts"]
        .into_iter()
        .find_map(|key| course.get(key).and_then(Value::as_array));
    let Some(songs) = songs else {
        return;
    };
    let mut chart_ids = Vec::with_capacity(songs.len());
    for song in songs {
        let sha = song
            .as_str()
            .or_else(|| song.get("sha256").and_then(Value::as_str))
            .or_else(|| song.get("sha").and_then(Value::as_str))
            .unwrap_or("")
            .to_ascii_lowercase();
        let id = if sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            Some(sha)
        } else {
            let md5 = song
                .as_str()
                .filter(|value| value.len() == 32)
                .or_else(|| song.get("md5").and_then(Value::as_str))
                .unwrap_or("")
                .to_ascii_lowercase();
            (md5.bytes().all(|byte| byte.is_ascii_hexdigit()) && md5.len() == 32)
                .then(|| hashes.get(&md5).cloned())
                .flatten()
        };
        let Some(id) = id else {
            return;
        };
        chart_ids.push(id);
    }
    if chart_ids.len() < 2 {
        return;
    }
    let identity = chart_ids.join("");
    let title = course
        .get("name")
        .or_else(|| course.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let mut modes = HashSet::new();
    let mut max_score = 0i64;
    let mut complete_score = true;
    for id in &chart_ids {
        if let Some(chart) = meta.get(id) {
            if !chart.mode.is_empty() {
                modes.insert(chart.mode.clone());
            }
            max_score = max_score.saturating_add(chart.notes.max(0).saturating_mul(2));
        } else {
            complete_score = false;
        }
    }
    if !complete_score {
        max_score = 0;
    }
    let course_meta = CourseMeta {
        title,
        chart_count: chart_ids.len(),
        mode: (modes.len() == 1)
            .then(|| modes.into_iter().next().unwrap_or_default())
            .unwrap_or_default(),
        max_score,
    };
    let entry = courses.entry(identity).or_default();
    if entry.title.is_empty() {
        entry.title = course_meta.title;
    }
    if entry.chart_count == 0 {
        entry.chart_count = course_meta.chart_count;
    }
    if entry.mode.is_empty() {
        entry.mode = course_meta.mode;
    }
    if entry.max_score == 0 {
        entry.max_score = course_meta.max_score;
    }
}

fn course_title(play: &mut Play, hash: &str, course: Option<&CourseMeta>) {
    let stages = course
        .map(|course| course.chart_count)
        .filter(|count| *count > 1)
        .or_else(|| course_stage_count(hash));
    let Some(stages) = stages else {
        return;
    };
    play.chart = course_chart_id(stages, hash);
    if let Some(course) = course {
        play.title.clone_from(&course.title);
        play.mode.clone_from(&course.mode);
    }
}

fn add_course_files(
    root: &Path,
    hashes: &HashMap<String, String>,
    meta: &HashMap<String, Meta>,
    courses: &mut HashMap<String, CourseMeta>,
    notices: &mut Vec<String>,
) -> Result<()> {
    for dir in [root.join("course"), root.join("table").join("course")] {
        if !dir.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            if !path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
            {
                continue;
            }
            let result = (|| -> Result<()> {
                let raw = std::fs::read_to_string(&path)?;
                let course: Value = serde_json::from_str(&raw)?;
                add_course_meta(&course, hashes, meta, courses);
                Ok(())
            })();
            if let Err(error) = result {
                notices.push(format!(
                    "Could not read course {}: {error:#}",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}
pub(crate) fn lamp(n: i64) -> Option<Lamp> {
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
pub(crate) fn bmz_lamp(s: &str) -> Option<Lamp> {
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
        previous_best: None,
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
pub(crate) fn column(db: &rusqlite::Connection, table: &str, name: &str) -> Result<String> {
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

pub(crate) fn bmz_root(root: &Path) -> PathBuf {
    if root.join("library.db").exists() {
        return root.to_owned();
    }
    let portable = root.join("data");
    if portable.join("library.db").is_file() || portable.join("config.toml").is_file() {
        return portable;
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("BMZ Player"))
        .unwrap_or_else(|| root.to_owned())
}
pub(crate) fn active_bmz_profile(root: &Path) -> Option<String> {
    if root.as_os_str().is_empty() {
        return None;
    }
    let data = bmz_root(root);
    let config = std::fs::read_to_string(data.join("config.toml")).ok()?;
    let settings: toml::Value = toml::from_str(&config).ok()?;
    let name = settings.get("active_profile")?.as_str()?;
    if Path::new(name).file_name()?.to_str()? != name {
        return None;
    }
    data.join("profiles")
        .join(name)
        .join("score.db")
        .is_file()
        .then(|| name.to_owned())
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
        courses: HashMap::new(),
        charts: out.charts,
        notices: out.notices,
    })
}

pub(crate) fn table_exists(db: &rusqlite::Connection, table: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [table],
        |row| row.get(0),
    )?)
}

fn course_lamp(clear_type: &str, failed: bool, cleared: bool) -> Option<Lamp> {
    if failed || !cleared {
        bmz_lamp("failed")
    } else {
        bmz_lamp(clear_type).or_else(|| bmz_lamp("normal"))
    }
}

fn add_bmz_course_play(
    out: &mut Import,
    meta: &HashMap<String, Meta>,
    id: i64,
    identity: &str,
    title: &str,
    kind: &str,
    chart_hashes: &[String],
    at: i64,
    score: i64,
    max_score: i64,
    clear_type: &str,
    gauge_type: &str,
    misses: Option<i64>,
    course_failed: bool,
    course_clear: bool,
    rule_mode: &str,
    ln_policy: &str,
    arrange: &str,
) {
    let stages = chart_hashes.len();
    let mode = chart_hashes
        .iter()
        .find_map(|hash| meta.get(hash).map(|chart| chart.mode.clone()))
        .unwrap_or_default();
    let identity = if identity.is_empty() {
        format!("{kind}:{id}")
    } else {
        identity.to_owned()
    };
    let variant = [rule_mode, ln_policy, gauge_type, arrange]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" / ");
    let options = [
        (!gauge_type.is_empty()).then(|| format!("Gauge: {gauge_type}")),
        (!arrange.is_empty()).then(|| format!("Arrange: {arrange}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" / ");
    let mut play = make_play(
        meta,
        RecordedScore {
            source: Source::Bmz,
            id: format!("course-attempt:{id}"),
            chart: course_chart_id(stages, &identity),
            variant,
            at,
            score: Some(score),
            max: max_score,
            lamp: course_lamp(clear_type, course_failed, course_clear),
            kind: Kind::Attempt,
            misses: bp(misses),
            options,
            bmz_rule: rule(rule_mode),
            bmz_input: None,
        },
    );
    play.title = title.to_owned();
    play.artist.clear();
    play.mode = mode;
    out.plays.push(play);
}

fn import_bmz_course_scores(
    root: &Path,
    scores: &rusqlite::Connection,
    meta: &HashMap<String, Meta>,
    out: &mut Import,
) -> Result<()> {
    if table_exists(scores, "course_scores")? {
        let course_hash = column(scores, "course_scores", "course_hash")?;
        let course_key = column(scores, "course_scores", "course_key")?;
        let title = column(scores, "course_scores", "title")?;
        let kind = column(scores, "course_scores", "kind")?;
        let chart_hashes = column(scores, "course_scores", "chart_sha256s_json")?;
        let rule_mode = column(scores, "course_scores", "rule_mode")?;
        let ln_policy = column(scores, "course_scores", "ln_policy")?;
        let replay_only = column(scores, "course_scores", "replay_only")?;
        let arrange = column(scores, "course_scores", "arrange")?;
        let mut q = scores.prepare(&format!(
            "SELECT id,COALESCE({course_hash},''),COALESCE({course_key},''),COALESCE({title},''),COALESCE({kind},''),COALESCE({chart_hashes},'[]'),played_at,ex_score,max_ex_score,COALESCE(clear_type,''),COALESCE(gauge_type,''),bp,COALESCE(course_failed,0),COALESCE(course_clear,0),COALESCE({rule_mode},''),COALESCE({ln_policy},''),{replay_only},COALESCE({arrange},'') FROM course_scores"
        ))?;
        for row in q.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<i64>>(6)?.unwrap_or_default(),
                r.get::<_, i64>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, Option<i64>>(11)?,
                r.get::<_, i64>(12)? != 0,
                r.get::<_, i64>(13)? != 0,
                r.get::<_, String>(14)?,
                r.get::<_, String>(15)?,
                r.get::<_, Option<i64>>(16)?.unwrap_or_default() != 0,
                r.get::<_, String>(17)?,
            ))
        })? {
            let (
                id,
                course_hash,
                course_key,
                title,
                kind,
                chart_hashes,
                at,
                score,
                max_score,
                clear_type,
                gauge_type,
                misses,
                failed,
                cleared,
                rule_mode,
                ln_policy,
                replay_only,
                arrange,
            ) = row?;
            if replay_only {
                continue;
            }
            let chart_hashes = serde_json::from_str::<Vec<String>>(&chart_hashes)
                .unwrap_or_default()
                .into_iter()
                .map(|hash| hash.to_ascii_lowercase())
                .collect::<Vec<_>>();
            let identity = if course_hash.is_empty() {
                course_key
            } else {
                course_hash
            };
            add_bmz_course_play(
                out,
                meta,
                id,
                &identity,
                &title,
                &kind,
                &chart_hashes,
                at,
                score,
                max_score,
                &clear_type,
                &gauge_type,
                misses,
                failed,
                cleared,
                &rule_mode,
                &ln_policy,
                &arrange,
            );
        }
        return Ok(());
    }

    let library_path = root.join("library.db");
    if !library_path.is_file() {
        return Ok(());
    }
    let library = open_sqlite(&library_path)?;
    if !table_exists(&library, "course_scores")? || !table_exists(&library, "courses")? {
        return Ok(());
    }
    let arrange = column(&library, "course_scores", "arrange")?;
    let entry_count = if table_exists(&library, "course_entries")? {
        "(SELECT count(*) FROM course_entries e WHERE e.course_id=s.course_id)"
    } else {
        "0"
    };
    let mut q = library.prepare(&format!(
        "SELECT s.id,s.course_id,COALESCE(c.course_key,CAST(c.id AS TEXT)),COALESCE(c.title,''),COALESCE(c.kind,''),COALESCE(s.ex_score,0),COALESCE(s.max_ex_score,0),COALESCE(s.clear_type,''),COALESCE(s.gauge_type,''),s.bp,COALESCE(s.course_failed,0),COALESCE(s.course_clear,0),COALESCE(s.played_at,0),COALESCE({arrange},''),{entry_count} FROM course_scores s JOIN courses c ON c.id=s.course_id"
    ))?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, Option<i64>>(9)?,
            r.get::<_, i64>(10)? != 0,
            r.get::<_, i64>(11)? != 0,
            r.get::<_, i64>(12)?,
            r.get::<_, String>(13)?,
            usize::try_from(r.get::<_, i64>(14)?).unwrap_or_default(),
        ))
    })? {
        let (
            id,
            course_id,
            course_key,
            title,
            kind,
            score,
            max_score,
            clear_type,
            gauge_type,
            misses,
            failed,
            cleared,
            at,
            arrange,
            stages,
        ) = row?;
        add_bmz_course_play(
            out,
            meta,
            id,
            &format!("legacy:{course_id}:{course_key}"),
            &title,
            &kind,
            &vec![String::new(); stages],
            at,
            score,
            max_score,
            &clear_type,
            &gauge_type,
            misses,
            failed,
            cleared,
            "",
            "",
            &arrange,
        );
    }
    Ok(())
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
    import_bmz_course_scores(&root, &scores, meta, &mut out)?;
    out.notices.push("BMZ のローカル履歴をプレーとして取り込みます。移行済みの記録と score_best はベスト記録として扱います。".into());
    Ok(out)
}

fn beatoraja_catalog(root: &Path) -> Result<Catalog> {
    let mut out = Import::default();
    let mut meta = HashMap::new();
    let mut hashes = HashMap::new();
    let mut courses = HashMap::new();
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
                add_course_meta(&data["course"], &hashes, &meta, &mut courses);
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
    add_course_files(root, &hashes, &meta, &mut courses, &mut out.notices)?;
    Ok(Catalog {
        meta,
        hashes,
        courses,
        charts: out.charts,
        notices: out.notices,
    })
}

pub fn beatoraja_with_refresh(root: &Path, profile: &str, force: bool) -> Result<Import> {
    let mut catalog = cached_catalog(Source::Beatoraja, root, force, || beatoraja_catalog(root))?;
    online::merge(&mut catalog, Source::Beatoraja, root);
    let meta = &catalog.meta;
    let courses = &catalog.courses;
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
        let course = courses.get(&hash).filter(|course| course.chart_count > 1);
        let max_score = if notes > 0 {
            notes * 2
        } else {
            course.map_or(0, |course| course.max_score)
        };
        let mut play = make_play(
            &meta,
            RecordedScore {
                source: Source::Beatoraja,
                id: format!("best:{hash}:{mode}"),
                chart: hash.clone(),
                variant: format!("LN mode {mode}"),
                at,
                score: Some((epg + lpg) * 2 + egr + lgr),
                max: max_score,
                lamp: lamp(clear),
                kind: Kind::Snapshot,
                misses: bp(misses),
                options: String::new(),
                bmz_rule: None,
                bmz_input: None,
            },
        );
        course_title(&mut play, &hash, course);
        out.plays.push(play);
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
            let course = courses.get(&hash).filter(|course| course.chart_count > 1);
            let max_score = if notes > 0 {
                notes * 2
            } else {
                course.map_or(0, |course| course.max_score)
            };
            let mut play = make_play(
                &meta,
                RecordedScore {
                    source: Source::Beatoraja,
                    id: format!("update:{hash}:{mode}:{at}:{id}"),
                    chart: hash.clone(),
                    variant: format!("LN mode {mode}"),
                    at,
                    score: Some(score),
                    max: max_score,
                    lamp: lamp(clear),
                    kind: Kind::Update,
                    misses: bp(misses),
                    options: String::new(),
                    bmz_rule: None,
                    bmz_input: None,
                },
            );
            course_title(&mut play, &hash, course);
            out.plays.push(play);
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
                courses: HashMap::new(),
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

    #[test]
    fn imports_bmz_course_attempts_and_skips_replay_only_rows() -> Result<()> {
        let db = rusqlite::Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE course_scores (
                id INTEGER PRIMARY KEY, course_hash TEXT, course_key TEXT, title TEXT,
                kind TEXT, chart_sha256s_json TEXT, played_at INTEGER, ex_score INTEGER,
                max_ex_score INTEGER, clear_type TEXT, gauge_type TEXT, bp INTEGER,
                course_failed INTEGER, course_clear INTEGER, rule_mode TEXT,
                ln_policy TEXT, replay_only INTEGER, arrange TEXT
            );",
        )?;
        let hashes = format!("[\"{}\",\"{}\"]", "a".repeat(64), "b".repeat(64));
        db.execute(
            "INSERT INTO course_scores VALUES (1,'course-hash','course-key','Test Course','dan',?1,100,1200,2000,'Hard','Hard',3,0,1,'Beatoraja','ForceLn',0,'MIRROR')",
            rusqlite::params![hashes],
        )?;
        db.execute(
            "INSERT INTO course_scores VALUES (2,'replay-hash','replay-key','Replay Course','course',?1,101,1900,2000,'Hard','Hard',0,0,1,'Beatoraja','ForceLn',1,'')",
            rusqlite::params![hashes],
        )?;

        let mut imported = Import::default();
        import_bmz_course_scores(Path::new("."), &db, &HashMap::new(), &mut imported)?;
        assert_eq!(imported.plays.len(), 1);
        let play = &imported.plays[0];
        assert!(play.is_course());
        assert_eq!(play.course_stage_count(), Some(2));
        assert_eq!(play.title, "Test Course");
        assert_eq!(play.score, Some(1200));
        assert_eq!(play.max_score, Some(2000));
        assert_eq!(play.accuracy, Some(60.0));
        assert_eq!(play.misses, Some(3));
        assert_eq!(play.bmz_rule, Some(BmzRule::Beatoraja));
        assert_eq!(play.kind, Kind::Attempt);
        Ok(())
    }

    #[test]
    fn imports_course_scores_from_the_legacy_bmz_library_database() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "rhythstats-bms-legacy-course-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir)?;
        let library = rusqlite::Connection::open(dir.join("library.db"))?;
        library.execute_batch(
            "CREATE TABLE courses (id INTEGER PRIMARY KEY, course_key TEXT, title TEXT, kind TEXT);
             CREATE TABLE course_entries (course_id INTEGER, position INTEGER);
             CREATE TABLE course_scores (
                id INTEGER PRIMARY KEY, course_id INTEGER, ex_score INTEGER, max_ex_score INTEGER,
                clear_type TEXT, gauge_type TEXT, bp INTEGER, course_failed INTEGER,
                course_clear INTEGER, played_at INTEGER, arrange TEXT
             );
             INSERT INTO courses VALUES (4,'legacy-key','Legacy Course','course');
             INSERT INTO course_entries VALUES (4,0);
             INSERT INTO course_entries VALUES (4,1);
             INSERT INTO course_scores VALUES (9,4,900,1800,'Normal','Normal',8,0,1,200,'RANDOM');",
        )?;
        drop(library);
        let scores = rusqlite::Connection::open_in_memory()?;
        let mut imported = Import::default();
        import_bmz_course_scores(&dir, &scores, &HashMap::new(), &mut imported)?;
        assert_eq!(imported.plays.len(), 1);
        let play = &imported.plays[0];
        assert_eq!(play.title, "Legacy Course");
        assert_eq!(play.course_stage_count(), Some(2));
        assert_eq!(play.chart, course_chart_id(2, "legacy:4:legacy-key"));
        assert_eq!(play.score, Some(900));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn matches_beatoraja_course_hashes_to_course_metadata() {
        let first = "a".repeat(64);
        let second = "b".repeat(64);
        let meta = HashMap::from([
            (
                first.clone(),
                Meta {
                    mode: "7K".into(),
                    notes: 100,
                    ..Default::default()
                },
            ),
            (
                second.clone(),
                Meta {
                    mode: "7K".into(),
                    notes: 120,
                    ..Default::default()
                },
            ),
        ]);
        let courses = Value::Array(vec![serde_json::json!({
            "name": "Test Dan",
            "hash": [{"sha256": first}, {"sha256": second}],
        })]);
        let mut indexed = HashMap::new();
        add_course_meta(&courses, &HashMap::new(), &meta, &mut indexed);
        let identity = format!("{}{}", "a".repeat(64), "b".repeat(64));
        let course = indexed.get(&identity).unwrap();
        assert_eq!(course.title, "Test Dan");
        assert_eq!(course.chart_count, 2);
        assert_eq!(course.mode, "7K");
        assert_eq!(course.max_score, 440);

        assert_eq!(course_stage_count(&identity), Some(2));
        assert_eq!(course_stage_count(&"c".repeat(64)), None);
        assert_eq!(course_stage_count(&format!("{}x", "d".repeat(64))), None);

        let empty_meta = HashMap::new();
        let mut named_play = make_play(
            &empty_meta,
            RecordedScore {
                source: Source::Beatoraja,
                id: "best".into(),
                chart: identity.clone(),
                variant: String::new(),
                at: 100,
                score: Some(1000),
                max: course.max_score,
                lamp: None,
                kind: Kind::Snapshot,
                misses: None,
                options: String::new(),
                bmz_rule: None,
                bmz_input: None,
            },
        );
        course_title(&mut named_play, &identity, Some(course));
        assert_eq!(named_play.chart, course_chart_id(2, &identity));
        assert_eq!(named_play.title, "Test Dan");
        assert!(named_play.is_course());
    }
}
