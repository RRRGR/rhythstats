//! Statistics for the oraja-style views, using recorded result judgments.
use crate::{
    model::{japan_time, Kind, Play, Source},
    sources::open_sqlite,
};
use anyhow::Result;
use chrono::{Datelike, NaiveDate};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

static CACHE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Serialize, Deserialize)]
struct Recorded {
    play: Play,
    judgments: Option<[u64; 6]>,
    #[serde(default)]
    quick: bool,
    #[serde(default)]
    pending: bool,
}

fn cache_path(dir: &Path, source: Source, root: &Path, profile: &str) -> PathBuf {
    let mut hash = Sha256::new();
    hash.update(format!("{source:?}\0{}\0{profile}", root.to_string_lossy()));
    dir.join(format!("{:x}.json", hash.finalize()))
}

fn load_cache(path: &Path) -> Result<Vec<Recorded>> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

fn save_cache(path: &Path, records: &[Recorded]) -> Result<()> {
    fs::create_dir_all(path.parent().expect("cache directory"))?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec(records)?)?;
    fs::rename(tmp, path)?;
    Ok(())
}

fn matching(a: &Play, b: &Play) -> bool {
    (external(&a.id) || external(&b.id))
        && a.chart.eq_ignore_ascii_case(&b.chart)
        && !a.chart.is_empty()
        && a.score == b.score
        && a.at.zip(b.at).is_some_and(|(a, b)| a.abs_diff(b) <= 10)
}

fn external(id: &str) -> bool {
    id.starts_with("pipe:") || id.starts_with("legacy:")
}

pub fn import_legacy_data(
    dir: &Path,
    source: Source,
    root: &Path,
    profile: &str,
    rows: &[serde_json::Value],
) -> Result<usize> {
    let _guard = CACHE_LOCK.lock().unwrap();
    let path = cache_path(dir, source, root, profile);
    let mut records = load_cache(&path)?;
    let mut ids: HashSet<String> = records.iter().map(|r| r.play.id.clone()).collect();
    let mut added = 0;
    let mut occurrences = HashMap::new();
    for row in rows {
        let Some(at) = row.get("date").and_then(|v| v.as_i64()) else {
            continue;
        };
        let Some(hash) = row
            .get("sha256")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(judge) = row
            .get("judge")
            .and_then(|v| v.as_array())
            .filter(|v| v.len() == 6)
        else {
            continue;
        };
        let values: Option<Vec<u64>> = judge.iter().map(|v| v.as_u64()).collect();
        let Some(values) = values else { continue };
        let judgments: [u64; 6] = values.try_into().expect("six judgments");
        let mut digest = Sha256::new();
        digest.update(serde_json::to_vec(row)?);
        let key = format!("legacy:{:x}", digest.finalize());
        let occurrence = occurrences.entry(key.clone()).or_insert(0usize);
        let id = format!("{key}:{occurrence}");
        *occurrence += 1;
        if !ids.insert(id.clone()) {
            continue;
        }
        let lamp = row["lamp"].as_i64().and_then(crate::sources::bms::lamp);
        let play: Play = serde_json::from_value(serde_json::json!({
            "source":source,"id":id,"chart":hash.to_ascii_lowercase(),"title":row.get("title").and_then(|v| v.as_str()).unwrap_or(""),
            "artist":"","mode":"","level":"","variant":"","options":row.get("option").and_then(|v| v.as_str()).unwrap_or(""),
            "at":at,"kind":"Attempt","score":row.get("score"),"max_score":row.get("notes").and_then(|v| v.as_i64()).map(|n| n.saturating_mul(2)),
            "accuracy":null,"lamp":lamp,"misses":row.get("bp")
        }))?;
        records.push(Recorded {
            play,
            judgments: Some(judgments),
            quick: false,
            pending: false,
        });
        added += 1;
    }
    if added > 0 {
        save_cache(&path, &records)?;
    }
    Ok(added)
}

fn raw_id(play: &Play, source: Source) -> Option<i64> {
    match source {
        Source::Bmz => play
            .id
            .strip_prefix("history:")
            .and_then(|s| s.split(':').next()),
        Source::Beatoraja => play
            .id
            .strip_prefix("attempt:")
            .and_then(|s| s.rsplit(':').next()),
        _ => None,
    }
    .and_then(|s| s.parse().ok())
}

pub fn record_event(
    dir: &Path,
    source: Source,
    root: &Path,
    profile: &str,
    event: &serde_json::Value,
) -> Result<()> {
    let kind = event.get("event").and_then(|v| v.as_str()).unwrap_or("");
    let quick = kind == "song_play_end"
        && event
            .get("quickRetry")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    if kind != "song_result" && kind != "song_play_end" {
        return Ok(());
    }
    if kind == "song_play_end"
        && !event
            .get("playEndMetrics")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    {
        return Ok(());
    }
    let chart = event.get("sha256").and_then(|v| v.as_str()).unwrap_or("");
    let stamp = event
        .get("rhythstats_received_ms")
        .and_then(|v| v.as_i64())
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
    let judges = event.get("judges").and_then(|v| v.as_object()).map(|j| {
        ["pg", "gr", "gd", "bd", "pr", "ms"].map(|suffix| {
            ["e", "l"]
                .iter()
                .map(|prefix| {
                    j.get(&format!("{prefix}{suffix}"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0)
                })
                .sum()
        })
    });
    let score = event
        .get("score")
        .and_then(|v| v.as_i64())
        .or_else(|| judges.map(|j| (j[0] * 2 + j[1]) as i64));
    let lamp = event["clearLampId"]
        .as_i64()
        .and_then(crate::sources::bms::lamp)
        .or_else(|| {
            event["clearLamp"]
                .as_str()
                .and_then(crate::sources::bms::bmz_lamp)
        });
    let options = ["option", "randomPlacement", "option2P", "randomPlacement2P"]
        .iter()
        .filter_map(|k| {
            event
                .get(*k)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
        })
        .collect::<Vec<_>>()
        .join(" / ");
    let mut play: Play = serde_json::from_value(serde_json::json!({
        "source": source, "id": format!("pipe:{stamp}:{chart}:{kind}"), "chart": chart.to_ascii_lowercase(),
        "title": event.get("title").and_then(|v| v.as_str()).unwrap_or(""), "artist": event.get("artist").and_then(|v| v.as_str()).unwrap_or(""), "mode": "", "level": "", "variant": "", "options": options,
        "at": stamp / 1000, "kind": "Attempt", "score": score,
        "max_score": event.get("notes").and_then(|v| v.as_i64()).map(|n| n.saturating_mul(2)), "accuracy": event.get("scoreRate").and_then(|v| v.as_f64()), "lamp": lamp,
        "misses": event.get("missCount").and_then(|v| v.as_i64()),
        "estimated_presses": if kind == "song_play_end" { event.get("playedNotes").and_then(|v| v.as_u64()) } else { None },
        "estimated_seconds": event.get("elapsedSeconds").and_then(|v| v.as_u64())
    }))?;
    let _guard = CACHE_LOCK.lock().unwrap();
    let path = cache_path(dir, source, root, profile);
    let mut records = load_cache(&path)?;
    if kind == "song_result" {
        if let Some(index) = records.iter().rposition(|r| {
            r.pending
                && (r.play.chart.is_empty()
                    || play.chart.is_empty()
                    || r.play.chart.eq_ignore_ascii_case(&play.chart))
                && r.play
                    .at
                    .zip(play.at)
                    .is_some_and(|(a, b)| a.abs_diff(b) <= 30)
        }) {
            play.estimated_seconds = records[index].play.estimated_seconds;
            records.remove(index);
        }
    }
    if !records.iter().any(|r| r.play.id == play.id) {
        records.push(Recorded {
            play,
            judgments: judges,
            quick,
            pending: kind == "song_play_end" && !quick,
        });
        save_cache(&path, &records)?;
    }
    Ok(())
}

pub fn merged_plays(
    dir: &Path,
    source: Source,
    root: &Path,
    profile: &str,
    plays: &[Play],
) -> Result<Vec<Play>> {
    let judgments = judgment_map(source, root, profile)?;
    let identities: Option<HashMap<i64, (i64, String)>> = if source == Source::Beatoraja {
        let path = root
            .join("player")
            .join(if profile.is_empty() {
                "player1"
            } else {
                profile
            })
            .join("scoredatalog.db");
        if path.is_file() {
            let db = open_sqlite(&path)?;
            let mut query = db.prepare("SELECT rowid, date, sha256 FROM scoredatalog")?;
            let rows = query
                .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
                .collect::<rusqlite::Result<_>>()?;
            Some(rows)
        } else {
            None
        }
    } else {
        None
    };
    let _guard = CACHE_LOCK.lock().unwrap();
    let path = cache_path(dir, source, root, profile);
    let mut records = load_cache(&path)?;
    let mut changed = false;
    let mut suppressed = HashSet::new();
    let mut ids: HashMap<String, usize> = records
        .iter()
        .enumerate()
        .map(|(i, r)| (r.play.id.clone(), i))
        .collect();
    let mut pipes: HashMap<(String, Option<i64>), Vec<usize>> = HashMap::new();
    for (index, record) in records
        .iter()
        .enumerate()
        .filter(|(_, r)| external(&r.play.id) && !r.quick && !r.pending)
    {
        pipes
            .entry((record.play.chart.to_ascii_lowercase(), record.play.score))
            .or_default()
            .push(index);
    }
    for play in plays
        .iter()
        .filter(|p| p.source == source && p.kind == Kind::Attempt && !external(&p.id))
    {
        let value = raw_id(play, source).and_then(|id| {
            if identities.as_ref().is_some_and(|rows| {
                rows.get(&id).is_none_or(|(at, hash)| {
                    Some(*at) != play.at || !hash.eq_ignore_ascii_case(&play.chart)
                })
            }) {
                return None;
            }
            judgments.get(&id).copied()
        });
        let key = (play.chart.to_ascii_lowercase(), play.score);
        let pipe = pipes.get(&key).and_then(|v| {
            v.iter()
                .copied()
                .find(|&i| !suppressed.contains(&i) && matching(&records[i].play, play))
        });
        let index = ids.get(&play.id).copied().or_else(|| pipe);
        if let Some(index) = index {
            if let Some(pipe_index) = pipe.filter(|&i| i != index) {
                records[index].judgments =
                    records[index].judgments.or(records[pipe_index].judgments);
                records[index].play.estimated_seconds = records[index]
                    .play
                    .estimated_seconds
                    .or(records[pipe_index].play.estimated_seconds);
                suppressed.insert(pipe_index);
                changed = true;
            }
            if records[index].play.id != play.id
                || (records[index].judgments.is_none() && value.is_some())
            {
                let mut saved_play = play.clone();
                saved_play.estimated_seconds = saved_play
                    .estimated_seconds
                    .or(records[index].play.estimated_seconds);
                records[index] = Recorded {
                    play: saved_play,
                    judgments: value.or(records[index].judgments),
                    quick: false,
                    pending: false,
                };
                ids.insert(play.id.clone(), index);
                changed = true;
            }
        } else {
            ids.insert(play.id.clone(), records.len());
            records.push(Recorded {
                play: play.clone(),
                judgments: value,
                quick: false,
                pending: false,
            });
            changed = true;
        }
    }
    if !suppressed.is_empty() {
        records = records
            .into_iter()
            .enumerate()
            .filter_map(|(i, r)| (!suppressed.contains(&i)).then_some(r))
            .collect();
    }
    if changed {
        save_cache(&path, &records)?;
    }
    let mut merged: Vec<_> = plays
        .iter()
        .filter(|p| p.source == source)
        .cloned()
        .collect();
    let existing: HashMap<String, usize> = merged
        .iter()
        .enumerate()
        .filter(|(_, p)| p.source == source)
        .map(|(i, p)| (p.id.clone(), i))
        .collect();
    for record in records.into_iter().filter(|r| !r.quick && !r.pending) {
        if let Some(&index) = existing.get(record.play.id.as_str()) {
            merged[index].estimated_seconds = merged[index]
                .estimated_seconds
                .or(record.play.estimated_seconds);
        } else {
            merged.push(record.play);
        }
    }
    Ok(merged)
}

#[derive(Debug, Default)]
pub struct Stats {
    pub plays: usize,
    pub seconds: Option<u64>,
    /// None means at least one result has no complete judgment data.
    pub notes: Option<u64>,
    pub score_rate: Option<f64>,
    /// PG, GR, GD, BD, missed POOR, empty POOR.
    pub judgments: Option<[u64; 6]>,
}

#[derive(Debug, Default)]
pub struct Snapshot {
    pub today: Stats,
    pub month: Stats,
    pub lifetime: Stats,
}

pub fn report(
    dir: &Path,
    plays: &[Play],
    source: Source,
    day: NaiveDate,
    root: &Path,
    profile: &str,
) -> Result<(Snapshot, Vec<Play>)> {
    let merged = merged_plays(dir, source, root, profile, plays)?;
    let stats = snapshot_merged(dir, merged.clone(), source, day, root, profile)?;
    Ok((stats, merged))
}

fn read_judgments(
    db: &Connection,
    table: &str,
    id: &str,
    columns: [&str; 12],
) -> Result<HashMap<i64, [u64; 6]>> {
    let names: Vec<String> = db
        .prepare(&format!("PRAGMA table_info({table})"))?
        .query_map([], |row| row.get(1))?
        .collect::<rusqlite::Result<_>>()?;
    if columns
        .iter()
        .any(|column| !names.iter().any(|name| name == column))
    {
        return Ok(HashMap::new());
    }
    let sql = format!("SELECT {id}, {} FROM {table}", columns.join(","));
    let mut statement = db.prepare(&sql)?;
    let rows = statement.query_map([], |row| {
        let mut result = [0u64; 6];
        for (index, value) in result.iter_mut().enumerate() {
            let a = row.get::<_, Option<i64>>(index * 2 + 1)?;
            let b = row.get::<_, Option<i64>>(index * 2 + 2)?;
            let (Some(a), Some(b)) = (a, b) else {
                return Ok(None);
            };
            if a < 0 || b < 0 {
                return Ok(None);
            }
            *value = (a as u64).saturating_add(b as u64);
        }
        Ok(Some((row.get::<_, i64>(0)?, result)))
    })?;
    Ok(rows
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect())
}

fn judgment_map(source: Source, root: &Path, profile: &str) -> Result<HashMap<i64, [u64; 6]>> {
    let (path, table, id, columns): (PathBuf, _, _, [&str; 12]) = match source {
        Source::Beatoraja => (
            root.join("player")
                .join(if profile.is_empty() {
                    "player1"
                } else {
                    profile
                })
                .join("scoredatalog.db"),
            "scoredatalog",
            "rowid",
            [
                "epg", "lpg", "egr", "lgr", "egd", "lgd", "ebd", "lbd", "epr", "lpr", "ems", "lms",
            ],
        ),
        Source::Bmz => {
            let root = crate::sources::bms::bmz_root(root);
            (
                root.join("profiles")
                    .join(if profile.is_empty() {
                        "default"
                    } else {
                        profile
                    })
                    .join("score.db"),
                "score_history",
                "id",
                [
                    "fast_pgreat",
                    "slow_pgreat",
                    "fast_great",
                    "slow_great",
                    "fast_good",
                    "slow_good",
                    "fast_bad",
                    "slow_bad",
                    "fast_poor",
                    "slow_poor",
                    "fast_empty_poor",
                    "slow_empty_poor",
                ],
            )
        }
        _ => return Ok(HashMap::new()),
    };
    if !path.is_file() {
        return Ok(HashMap::new());
    }
    read_judgments(&open_sqlite(&path)?, table, id, columns)
}

fn summarize<'a>(
    plays: impl Iterator<Item = &'a Play>,
    values: &HashMap<String, [u64; 6]>,
) -> Stats {
    let mut stats = Stats {
        judgments: Some([0; 6]),
        notes: Some(0),
        seconds: Some(0),
        ..Stats::default()
    };
    for play in plays {
        stats.plays += 1;
        let result_notes = values
            .get(&play.id)
            .map(|j| j[..5].iter().fold(0u64, |a, b| a.saturating_add(*b)))
            .or_else(|| {
                play.id
                    .ends_with(":song_play_end")
                    .then_some(play.estimated_presses)
                    .flatten()
            });
        stats.notes = stats
            .notes
            .zip(result_notes)
            .map(|(a, b)| a.saturating_add(b));
        stats.seconds = stats
            .seconds
            .zip(play.estimated_seconds)
            .map(|(a, b)| a.saturating_add(b));
        match (stats.judgments.as_mut(), values.get(&play.id)) {
            (Some(total), Some(judgments)) => {
                for (sum, value) in total.iter_mut().zip(judgments) {
                    *sum = sum.saturating_add(*value);
                }
            }
            _ => stats.judgments = None,
        }
    }
    if let Some(judgments) = stats.judgments {
        let notes = judgments[..5]
            .iter()
            .fold(0u64, |a, b| a.saturating_add(*b));
        stats.score_rate = (notes > 0)
            .then(|| (judgments[0] as f64 * 2.0 + judgments[1] as f64) * 50.0 / notes as f64);
    }
    stats
}

fn snapshot_merged(
    dir: &Path,
    mut plays: Vec<Play>,
    source: Source,
    day: NaiveDate,
    root: &Path,
    profile: &str,
) -> Result<Snapshot> {
    let _guard = CACHE_LOCK.lock().unwrap();
    let records = load_cache(&cache_path(dir, source, root, profile))?;
    let judgments: HashMap<String, [u64; 6]> = records
        .iter()
        .filter_map(|r| r.judgments.map(|j| (r.play.id.clone(), j)))
        .collect();
    plays.extend(
        records
            .into_iter()
            .filter(|r| r.quick || r.pending)
            .map(|r| r.play),
    );
    let attempts = || {
        plays.iter().filter(|p| {
            p.source == source && p.kind == Kind::Attempt && p.at.and_then(japan_time).is_some()
        })
    };
    Ok(Snapshot {
        today: summarize(
            attempts().filter(|p| {
                p.at.and_then(japan_time)
                    .is_some_and(|at| at.date_naive() == day)
            }),
            &judgments,
        ),
        month: summarize(
            attempts().filter(|p| {
                p.at.and_then(japan_time)
                    .is_some_and(|at| at.year() == day.year() && at.month() == day.month())
            }),
            &judgments,
        ),
        lifetime: summarize(attempts(), &judgments),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(id: &str, kind: Kind, at: i64) -> Play {
        serde_json::from_value(serde_json::json!({
            "source": "Bmz", "id": id, "chart": "chart", "title": "song",
            "artist": "", "mode": "", "level": "", "variant": "",
            "at": at, "kind": kind, "score": 0, "max_score": 0,
            "accuracy": null, "lamp": null
        }))
        .unwrap()
    }

    #[test]
    fn totals_count_attempts_and_exclude_empty_poor() {
        let values = [
            ("history:1:Local".into(), [12, 4, 2, 1, 4, 51]),
            ("history:2:Local".into(), [2, 0, 0, 0, 0, 8]),
        ]
        .into();
        let plays = [
            play("history:1:Local", Kind::Attempt, 1),
            play("history:2:Local", Kind::Attempt, 2),
        ];
        let result = summarize(plays.iter(), &values);
        assert_eq!(result.plays, 2);
        assert_eq!(result.notes, Some(25));
        assert_eq!(result.judgments, Some([14, 4, 2, 1, 4, 59]));
        assert_eq!(result.score_rate, Some(64.0));
        let partial = [play("history:3:Local", Kind::Attempt, 3)];
        let result = summarize(partial.iter(), &values);
        assert_eq!(result.plays, 1);
        assert_eq!(result.notes, None);
    }

    #[test]
    fn judgment_queries_use_missed_poor_and_preserve_missing_values() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE score_history (id INTEGER, fast_pgreat INTEGER, slow_pgreat INTEGER, fast_great INTEGER, slow_great INTEGER, fast_good INTEGER, slow_good INTEGER, fast_bad INTEGER, slow_bad INTEGER, fast_poor INTEGER, slow_poor INTEGER, fast_empty_poor INTEGER, slow_empty_poor INTEGER); INSERT INTO score_history VALUES (1, 10, 2, 3, 1, 2, 0, 1, 0, 4, 0, 50, 1), (2, NULL, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);").unwrap();
        let columns = [
            "fast_pgreat",
            "slow_pgreat",
            "fast_great",
            "slow_great",
            "fast_good",
            "slow_good",
            "fast_bad",
            "slow_bad",
            "fast_poor",
            "slow_poor",
            "fast_empty_poor",
            "slow_empty_poor",
        ];
        let result = read_judgments(&db, "score_history", "id", columns).unwrap();
        assert_eq!(result.get(&1), Some(&[12, 4, 2, 1, 4, 51]));
        assert!(!result.contains_key(&2));
    }

    #[test]
    fn live_result_merges_with_database_and_keeps_quick_retry_metrics() {
        let dir =
            std::env::temp_dir().join(format!("rhythstats-oraja-test-{}", std::process::id()));
        let root = dir.join("game");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("library.db"), []).unwrap();
        let start = 1_700_000_000_000i64;
        let result = serde_json::json!({"event":"song_result", "sha256":"chart", "title":"song", "score":28,
            "rhythstats_received_ms":start, "judges":{"epg":12,"lpg":0,"egr":4,"lgr":0,"egd":2,"lgd":0,"ebd":1,"lbd":0,"epr":4,"lpr":0,"ems":51,"lms":0}});
        record_event(&dir, Source::Bmz, &root, "default", &result).unwrap();
        let quick = serde_json::json!({"event":"song_play_end", "playEndMetrics":true, "quickRetry":true,
            "sha256":"chart", "elapsedSeconds":10, "rhythstats_received_ms":start+20000,
            "judges":{"epg":2}});
        record_event(&dir, Source::Bmz, &root, "default", &quick).unwrap();
        let mut db_play = play("history:1:Local", Kind::Attempt, start / 1000);
        db_play.score = Some(28);
        let day = japan_time(start / 1000).unwrap().date_naive();
        let (stats, rows) = report(&dir, &[db_play], Source::Bmz, day, &root, "default").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(stats.today.plays, 2);
        assert_eq!(stats.today.notes, Some(25));
        let (stats, rows) = report(&dir, &[], Source::Bmz, day, &root, "default").unwrap();
        assert_eq!(
            rows.len(),
            1,
            "persisted result survives removal from the source database"
        );
        assert_eq!(stats.today.notes, Some(25));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn result_inherits_previous_play_end_duration() {
        let dir =
            std::env::temp_dir().join(format!("rhythstats-oraja-duration-{}", std::process::id()));
        let root = dir.join("game");
        let end = serde_json::json!({"event":"song_play_end", "playEndMetrics":true, "elapsedSeconds":42, "rhythstats_received_ms":1700000000000i64});
        let result = serde_json::json!({"event":"song_result", "sha256":"chart", "rhythstats_received_ms":1700000001000i64, "judges":{"epg":2}});
        record_event(&dir, Source::Beatoraja, &root, "player1", &end).unwrap();
        record_event(&dir, Source::Beatoraja, &root, "player1", &result).unwrap();
        let day = japan_time(1700000001).unwrap().date_naive();
        let (stats, rows) = report(&dir, &[], Source::Beatoraja, day, &root, "player1").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(stats.today.seconds, Some(42));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reused_beatoraja_rowid_does_not_replace_old_judgments() {
        let dir =
            std::env::temp_dir().join(format!("rhythstats-oraja-rowid-{}", std::process::id()));
        let root = dir.join("game");
        let profile = root.join("player/player1");
        fs::create_dir_all(&profile).unwrap();
        let db = Connection::open(profile.join("scoredatalog.db")).unwrap();
        db.execute_batch("CREATE TABLE scoredatalog (sha256 TEXT,date INTEGER,epg INTEGER,lpg INTEGER,egr INTEGER,lgr INTEGER,egd INTEGER,lgd INTEGER,ebd INTEGER,lbd INTEGER,epr INTEGER,lpr INTEGER,ems INTEGER,lms INTEGER); INSERT INTO scoredatalog VALUES ('chart',1700000000,5,0,0,0,0,0,0,0,0,0,0,0);").unwrap();
        let mut old = play("attempt:chart:0:1700000000:1", Kind::Attempt, 1700000000);
        old.source = Source::Beatoraja;
        let day = japan_time(1700000000).unwrap().date_naive();
        report(
            &dir,
            &[old.clone()],
            Source::Beatoraja,
            day,
            &root,
            "player1",
        )
        .unwrap();
        db.execute_batch("UPDATE scoredatalog SET date=1700000010,epg=9 WHERE rowid=1")
            .unwrap();
        let mut new = old.clone();
        new.id = "attempt:chart:0:1700000010:1".into();
        new.at = Some(1700000010);
        let (stats, rows) =
            report(&dir, &[old, new], Source::Beatoraja, day, &root, "player1").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(stats.today.notes, Some(14));
        drop(db);
        fs::remove_dir_all(dir).unwrap();
    }
}
