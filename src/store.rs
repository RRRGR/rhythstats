use crate::model::{Chart, Import, Kind, Play, PreviousBest, Source};
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};

pub struct Store(Connection);

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS records (
                scope TEXT NOT NULL, id TEXT NOT NULL, data TEXT NOT NULL,
                PRIMARY KEY (scope, id)
            );
            CREATE TABLE IF NOT EXISTS charts (
                scope TEXT NOT NULL, chart_id TEXT NOT NULL, category TEXT NOT NULL,
                data TEXT NOT NULL, PRIMARY KEY (scope, chart_id, category)
            );
            CREATE TABLE IF NOT EXISTS player_activity (scope TEXT PRIMARY KEY, data TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS import_state (scope TEXT PRIMARY KEY, stamp TEXT NOT NULL, notices TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS scanned (scope TEXT PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS catalog_state (scope TEXT PRIMARY KEY, signature TEXT NOT NULL);",
        )?;
        Ok(Self(db))
    }

    pub fn load(&self, scope: &str) -> Result<(Vec<Play>, Vec<Chart>)> {
        let mut plays: Vec<Play> =
            read_json(&self.0, "SELECT data FROM records WHERE scope = ?1", scope)?;
        let charts: Vec<Chart> =
            read_json(&self.0, "SELECT data FROM charts WHERE scope = ?1", scope)?;
        let mut resolutions = HashMap::new();
        for play in &mut plays {
            resolve_ksm_attempt(play, &charts, &mut resolutions);
        }
        Ok((plays, charts))
    }

    pub fn player_activity(&self, scope: &str) -> Result<Option<crate::activity::GameActivity>> {
        Ok(read_json(
            &self.0,
            "SELECT data FROM player_activity WHERE scope = ?1",
            scope,
        )?
        .pop())
    }

    pub fn cached_notices(&self, scope: &str, stamp: &str) -> Result<Option<Vec<String>>> {
        let notices: Option<String> = self
            .0
            .query_row(
                "SELECT notices FROM import_state WHERE scope=?1 AND stamp=?2",
                params![scope, stamp],
                |row| row.get(0),
            )
            .optional()?;
        Ok(notices.and_then(|json| serde_json::from_str(&json).ok()))
    }

    pub fn merge(
        &mut self,
        scope: &str,
        source: Source,
        import: &Import,
        time: i64,
        watching_ksm: bool,
    ) -> Result<bool> {
        self.merge_checked(scope, source, import, time, watching_ksm, None)
    }

    pub fn record_attempt(&mut self, scope: &str, play: &Play) -> Result<bool> {
        let tx = self.0.transaction()?;
        let mut play = play.clone();
        if play.source == Source::Ksm && !play.chart.starts_with("ksm:result:") {
            let mut query = tx.prepare_cached(
                "SELECT data FROM records WHERE scope = ?1
                 AND json_extract(data, '$.chart') = ?2
                 AND json_extract(data, '$.kind') = 'Snapshot'",
            )?;
            let rows =
                query.query_map(params![scope, play.chart], |row| row.get::<_, String>(0))?;
            let mut best = PreviousBest {
                score: None,
                lamp: None,
            };
            for row in rows {
                let snapshot: Play = serde_json::from_str(&row?)?;
                if let Some(score) = snapshot.metric().filter(|score| score.is_finite()) {
                    best.score = Some(best.score.map_or(score, |old| old.max(score)));
                }
                if let Some(lamp) = snapshot.lamp {
                    if best.lamp.as_ref().is_none_or(|old| lamp.rank > old.rank) {
                        best.lamp = Some(lamp);
                    }
                }
            }
            if best.score.is_some() || best.lamp.is_some() {
                play.previous_best = Some(best);
            }
        }
        let changed = tx.execute(
            "INSERT OR IGNORE INTO records (scope, id, data) VALUES (?1, ?2, ?3)",
            params![scope, play.id, serde_json::to_string(&play)?],
        )? > 0;
        tx.commit()?;
        Ok(changed)
    }

    pub fn merge_checked(
        &mut self,
        scope: &str,
        source: Source,
        import: &Import,
        time: i64,
        watching_ksm: bool,
        stamp: Option<&str>,
    ) -> Result<bool> {
        let tx = self.0.transaction()?;
        // A partial read must not replace known-good records or catalogs.
        if import.incomplete {
            let mut changed = false;
            for play in &import.plays {
                changed |= tx.execute(
                    "INSERT OR IGNORE INTO records(scope,id,data) VALUES (?1,?2,?3)",
                    params![scope, play.id, serde_json::to_string(play)?],
                )? > 0;
            }
            for chart in &import.charts {
                changed |= tx.execute(
                    "INSERT OR IGNORE INTO charts(scope,chart_id,category,data) VALUES (?1,?2,?3,?4)",
                    params![scope, chart.id, chart.table, serde_json::to_string(chart)?],
                )? > 0;
            }
            tx.execute("DELETE FROM import_state WHERE scope=?1", [scope])?;
            tx.execute("DELETE FROM catalog_state WHERE scope=?1", [scope])?;
            tx.commit()?;
            return Ok(changed);
        }
        let was_scanned = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM scanned WHERE scope = ?1)",
            [scope],
            |row| row.get::<_, bool>(0),
        )?;
        let detect_updates = source == Source::Ksm && was_scanned && watching_ksm;
        let (plays, charts, migrated) = if source == Source::Ksm {
            prepare_ksm(&tx, scope, import)?
        } else {
            (import.plays.clone(), import.charts.clone(), false)
        };
        let records_changed = merge_records(&tx, scope, &plays, time, detect_updates)?;
        let activity_changed = if let Some(activity) = &import.player_activity {
            tx.execute(
                "INSERT INTO player_activity(scope,data) VALUES (?1,?2)
                ON CONFLICT(scope) DO UPDATE SET data=excluded.data WHERE data != excluded.data",
                params![scope, serde_json::to_string(activity)?],
            )? > 0
        } else {
            false
        };
        let charts_changed = sync_catalog(&tx, scope, source, &charts)?;
        tx.execute("INSERT OR IGNORE INTO scanned (scope) VALUES (?1)", [scope])?;
        if let Some(stamp) = stamp {
            tx.execute(
                "INSERT OR REPLACE INTO import_state(scope,stamp,notices) VALUES (?1,?2,?3)",
                params![scope, stamp, serde_json::to_string(&import.notices)?],
            )?;
        } else {
            tx.execute("DELETE FROM import_state WHERE scope=?1", [scope])?;
        }
        tx.commit()?;
        Ok(migrated || records_changed || charts_changed || activity_changed)
    }
}

fn resolve_ksm_attempt<'a>(
    play: &mut Play,
    charts: &'a [Chart],
    resolutions: &mut HashMap<(String, String, String), Option<&'a Chart>>,
) {
    if play.source != Source::Ksm
        || play.kind != Kind::Attempt
        || !play.chart.starts_with("ksm:result:")
    {
        return;
    }
    let key = (play.title.clone(), play.mode.clone(), play.level.clone());
    let chart = *resolutions.entry(key).or_insert_with(|| {
        crate::sources::ksm_capture::match_chart(&play.title, None, &play.mode, &play.level, charts)
    });
    if let Some(chart) = chart {
        play.chart.clone_from(&chart.id);
        play.title.clone_from(&chart.title);
        play.mode.clone_from(&chart.mode);
        if !chart.artist.is_empty() {
            play.artist.clone_from(&chart.artist);
        }
    }
}

fn ksm_key(title: &str, mode: &str, level: &str) -> (String, String, String) {
    let norm = |s: &str| {
        s.to_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    };
    (norm(title), norm(mode), norm(level))
}

// Retain old table entries offline and migrate only associations with unique evidence.
fn prepare_ksm(
    tx: &Transaction<'_>,
    scope: &str,
    import: &Import,
) -> Result<(Vec<Play>, Vec<Chart>, bool)> {
    let old_plays: Vec<Play> = read_json(tx, "SELECT data FROM records WHERE scope = ?1", scope)?;
    let old_charts: Vec<Chart> = read_json(tx, "SELECT data FROM charts WHERE scope = ?1", scope)?;
    let old_by_id: HashMap<_, _> = old_plays.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut candidates: HashMap<String, HashSet<String>> = HashMap::new();
    if import.ksm_os_us_loaded {
        // A score record ID identifies the same on-disk score across imports.
        for play in &import.plays {
            if play.kind == Kind::Snapshot && play.chart.starts_with("ksm:online:") {
                if let Some(old) = old_by_id
                    .get(play.id.as_str())
                    .filter(|p| p.kind == Kind::Snapshot)
                {
                    if old.chart != play.chart {
                        candidates
                            .entry(old.chart.clone())
                            .or_default()
                            .insert(play.chart.clone());
                    }
                }
            }
        }
        let mut index: HashMap<_, HashSet<String>> = HashMap::new();
        for chart in &import.charts {
            if chart.table.is_empty() && chart.id.starts_with("ksm:online:") {
                index
                    .entry(ksm_key(&chart.title, &chart.mode, &chart.level))
                    .or_default()
                    .insert(chart.id.clone());
            }
        }
        // Use metadata only where no direct score-record evidence exists.
        let mut old_keys: HashMap<_, HashSet<String>> = HashMap::new();
        let mut has_chart_metadata = HashSet::new();
        for chart in &old_charts {
            if chart.table.is_empty() {
                has_chart_metadata.insert(chart.id.clone());
                old_keys
                    .entry(ksm_key(&chart.title, &chart.mode, &chart.level))
                    .or_default()
                    .insert(chart.id.clone());
            }
        }
        for play in &old_plays {
            if !has_chart_metadata.contains(&play.chart) {
                old_keys
                    .entry(ksm_key(&play.title, &play.mode, &play.level))
                    .or_default()
                    .insert(play.chart.clone());
            }
        }
        let mut metadata: HashMap<String, HashSet<String>> = HashMap::new();
        for (key, old_ids) in old_keys {
            if old_ids.len() == 1 && !key.0.is_empty() && !key.1.is_empty() && !key.2.is_empty() {
                if let Some(ids) = index.get(&key) {
                    metadata
                        .entry(old_ids.into_iter().next().unwrap())
                        .or_default()
                        .extend(ids.iter().cloned());
                }
            }
        }
        for (old, ids) in metadata {
            candidates.entry(old).or_insert(ids);
        }
    }
    let mapping: HashMap<_, _> = candidates
        .into_iter()
        .filter_map(|(old, ids)| (ids.len() == 1).then(|| (old, ids.into_iter().next().unwrap())))
        .collect();
    let mut changed = false;
    let mut write =
        tx.prepare_cached("UPDATE records SET data = ?3 WHERE scope = ?1 AND id = ?2")?;
    let mut retained = HashSet::new();
    for old in &old_plays {
        let mut play = old.clone();
        if let Some(new) = mapping.get(&play.chart) {
            if &play.chart != new {
                play.chart.clone_from(new);
                changed |=
                    write.execute(params![scope, play.id, serde_json::to_string(&play)?])? > 0;
            }
        }
        retained.insert(play.chart);
    }
    let mut plays = import.plays.clone();
    for play in &mut plays {
        if !play.chart.starts_with("ksm:online:") {
            if let Some(old) = old_by_id.get(play.id.as_str()) {
                let chart = mapping.get(&old.chart).unwrap_or(&old.chart);
                if chart.starts_with("ksm:table:") || chart.starts_with("ksm:online:") {
                    play.chart.clone_from(chart);
                }
            }
        }
    }
    let mut charts = import.charts.clone();
    let mut present: HashSet<_> = charts
        .iter()
        .map(|c| (c.id.clone(), c.table.clone()))
        .collect();
    for chart in old_charts {
        if import.ksm_os_us_loaded && chart.table == "OS/US v5" {
            continue;
        }
        if (retained.contains(&chart.id)
            || (!import.ksm_os_us_loaded
                && (chart.id.starts_with("ksm:table:") || chart.id.starts_with("ksm:online:"))))
            && present.insert((chart.id.clone(), chart.table.clone()))
        {
            charts.push(chart);
        }
    }
    Ok((plays, charts, changed))
}

fn merge_records(
    tx: &Transaction<'_>,
    scope: &str,
    plays: &[Play],
    time: i64,
    detect_updates: bool,
) -> Result<bool> {
    let prior = if detect_updates {
        read_json::<Play>(tx, "SELECT data FROM records WHERE scope = ?1", scope)?
            .into_iter()
            .filter(|play| play.kind == Kind::Snapshot)
            .map(|play| (play.id.clone(), play))
            .collect::<HashMap<_, _>>()
    } else {
        HashMap::new()
    };
    let mut write = tx.prepare_cached(
        "INSERT INTO records (scope, id, data) VALUES (?1, ?2, ?3)
         ON CONFLICT(scope, id) DO UPDATE SET data = excluded.data WHERE data != excluded.data AND records.id NOT GLOB 'select-best-*'",
    )?;
    let mut earlier = tx.prepare_cached(
        "SELECT json_extract(data, '$.estimated_presses'), json_extract(data, '$.estimated_seconds')
         FROM records WHERE scope=?1 AND id=?2",
    )?;
    let mut changed = false;
    for play in plays {
        if detect_updates
            && play.kind == Kind::Snapshot
            && prior.get(&play.id).is_none_or(|old| {
                play.score > old.score
                    || play.lamp.as_ref().map(|lamp| lamp.rank)
                        > old.lamp.as_ref().map(|lamp| lamp.rank)
            })
        {
            let mut update = play.clone();
            update.kind = Kind::Update;
            update.at = Some(time);
            update.id = format!("detected:{time}:{}", play.id);
            let old = prior.get(&play.id);
            update.previous_best = Some(crate::model::PreviousBest {
                score: old.and_then(Play::metric),
                lamp: old.and_then(|old| old.lamp.clone()),
            });
            changed |=
                write.execute(params![scope, update.id, serde_json::to_string(&update)?])? > 0;
        }
        // A replay can be removed after its score has already been imported.
        let mut record = std::borrow::Cow::Borrowed(play);
        if play.kind == Kind::Attempt
            && matches!(play.source, Source::Osu | Source::Rizu | Source::Bmz)
            && (play.estimated_presses.is_none() || play.estimated_seconds.is_none())
        {
            if let Some((presses, seconds)) = earlier
                .query_row(params![scope, play.id], |row| {
                    Ok((row.get::<_, Option<u64>>(0)?, row.get::<_, Option<u64>>(1)?))
                })
                .optional()?
            {
                let updated = record.to_mut();
                updated.estimated_presses = play.estimated_presses.or(presses);
                updated.estimated_seconds = play.estimated_seconds.or(seconds);
            }
        }
        changed |= write.execute(params![
            scope,
            play.id,
            serde_json::to_string(record.as_ref())?
        ])? > 0;
    }
    Ok(changed)
}

fn sync_catalog(
    tx: &Transaction<'_>,
    scope: &str,
    source: Source,
    charts: &[Chart],
) -> Result<bool> {
    let signature = catalog_signature(charts);
    let catalog_unchanged = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM catalog_state WHERE scope = ?1 AND signature = ?2)",
        params![scope, signature],
        |row| row.get::<_, bool>(0),
    )?;
    let mut changed = false;
    if source != Source::Djmax {
        if catalog_unchanged {
            return Ok(false);
        }
        changed = tx.execute("DELETE FROM charts WHERE scope = ?1", [scope])? > 0;
    }
    let mut write = tx.prepare_cached(
        "INSERT INTO charts (scope, chart_id, category, data) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(scope, chart_id, category) DO UPDATE SET data = excluded.data
         WHERE data != excluded.data",
    )?;
    for chart in charts {
        changed |= write.execute(params![
            scope,
            chart.id,
            chart.table,
            serde_json::to_string(chart)?
        ])? > 0;
    }
    tx.execute(
        "INSERT INTO catalog_state (scope, signature) VALUES (?1,?2)
        ON CONFLICT(scope) DO UPDATE SET signature = excluded.signature",
        params![scope, signature],
    )?;
    Ok(changed)
}

fn catalog_signature(charts: &[Chart]) -> String {
    let hash = charts.iter().fold(0_u64, |sum, chart| {
        let mut hasher = DefaultHasher::new();
        chart.hash(&mut hasher);
        sum.wrapping_add(hasher.finish())
    });
    format!("{}:{hash:016x}", charts.len())
}

fn read_json<T: serde::de::DeserializeOwned>(
    db: &Connection,
    sql: &str,
    scope: &str,
) -> Result<Vec<T>> {
    let mut query = db.prepare_cached(sql)?;
    let values = query.query_map([scope], |row| row.get::<_, String>(0))?;
    values
        .map(|value| Ok(serde_json::from_str(&value?)?))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ksm_resolves_saved_ocr_attempt_and_uses_existing_best() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let snapshot: Play = serde_json::from_value(serde_json::json!({
            "source": "Ksm", "id": "score", "chart": "ksm:online:idmsp",
            "title": "Ethereal Ray[IDMSP]", "artist": "", "mode": "infinite", "level": "19",
            "variant": "normal", "at": null, "score": 9717926,
            "lamp": {"rank": 3, "name": "Clear"}, "kind": "Snapshot"
        }))?;
        let mut legacy = snapshot.clone();
        legacy.id = "ksm-live:1".into();
        legacy.chart = "ksm:result:etherealraycidmsp]::19".into();
        legacy.title = "Ethereal RayCIDMSP]".into();
        legacy.mode.clear();
        legacy.variant.clear();
        legacy.at = Some(1);
        legacy.score = Some(8974799);
        legacy.lamp = Some(crate::model::Lamp {
            rank: 1,
            name: "Failed".into(),
        });
        legacy.kind = Kind::Attempt;
        let chart = Chart {
            source: Source::Ksm,
            id: snapshot.chart.clone(),
            title: snapshot.title.clone(),
            artist: String::new(),
            mode: snapshot.mode.clone(),
            level: snapshot.level.clone(),
            table: String::new(),
            symbol: String::new(),
        };
        let table = Chart {
            table: "OS/US v5".into(),
            level: "os0".into(),
            ..chart.clone()
        };
        store.merge(
            "ksm",
            Source::Ksm,
            &Import {
                plays: vec![snapshot.clone(), legacy],
                charts: vec![chart, table],
                ..Import::default()
            },
            0,
            false,
        )?;

        let (plays, charts) = store.load("ksm")?;
        let mut attempt = plays
            .iter()
            .find(|play| play.kind == Kind::Attempt)
            .unwrap()
            .clone();
        assert_eq!(attempt.chart, snapshot.chart);
        assert_eq!(attempt.title, snapshot.title);
        assert_eq!(attempt.mode, snapshot.mode);
        assert!(charts
            .iter()
            .any(|chart| chart.id == attempt.chart && chart.level == "os0"));
        let day = crate::model::japan_time(1).unwrap().date_naive();
        let refs = plays.iter().collect::<Vec<_>>();
        assert!(crate::model::daily_updates(&refs, day, true).is_empty());
        assert_eq!(crate::model::summarize(&refs, day).new_charts, 0);

        attempt.id = "ksm-live:2".into();
        attempt.at = Some(2);
        assert!(store.record_attempt("ksm", &attempt)?);
        assert!(!store.record_attempt("ksm", &attempt)?);
        let (plays, _) = store.load("ksm")?;
        let captured = plays.iter().find(|play| play.id == attempt.id).unwrap();
        let best = captured.previous_best.as_ref().unwrap();
        assert_eq!(best.score, Some(9717926.0));
        assert_eq!(best.lamp.as_ref().unwrap().rank, 3);
        let refs = plays.iter().collect::<Vec<_>>();
        assert!(crate::model::daily_updates(&refs, day, true).is_empty());
        assert_eq!(crate::model::summarize(&refs, day).score_improvements, 0);
        Ok(())
    }

    #[test]
    fn ksm_offline_retains_legacy_then_migrates_matching_records() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let snapshot: Play = serde_json::from_value(serde_json::json!({
            "source":"Ksm", "id":"score:one", "chart":"ksm:table:1", "title":"Song",
            "artist":"", "mode":"EXHAUST", "level":"17", "variant":"",
            "at":null, "kind":"Snapshot"
        }))?;
        let mut attempt = snapshot.clone();
        attempt.id = "live:one".into();
        attempt.kind = Kind::Attempt;
        let legacy = Chart {
            source: Source::Ksm,
            id: "ksm:table:1".into(),
            title: "Song".into(),
            artist: String::new(),
            mode: "EXHAUST".into(),
            level: "17".into(),
            table: String::new(),
            symbol: String::new(),
        };
        store.merge(
            "ksm",
            Source::Ksm,
            &Import {
                plays: vec![snapshot.clone(), attempt],
                charts: vec![legacy],
                ..Import::default()
            },
            0,
            false,
        )?;
        let mut current = snapshot.clone();
        current.chart = "ksm:file:one".into();
        store.merge(
            "ksm",
            Source::Ksm,
            &Import {
                plays: vec![current.clone()],
                ..Import::default()
            },
            0,
            false,
        )?;
        let (plays, charts) = store.load("ksm")?;
        assert!(plays.iter().all(|play| play.chart == "ksm:table:1"));
        assert!(charts.iter().any(|chart| chart.id == "ksm:table:1"));
        current.chart = "ksm:online:abc".into();
        let online = Chart {
            id: current.chart.clone(),
            ..charts[0].clone()
        };
        store.merge(
            "ksm",
            Source::Ksm,
            &Import {
                ksm_os_us_loaded: true,
                plays: vec![current],
                charts: vec![online],
                ..Import::default()
            },
            0,
            false,
        )?;
        let (plays, charts) = store.load("ksm")?;
        assert_eq!(plays.len(), 2);
        assert!(plays.iter().all(|play| play.chart == "ksm:online:abc"));
        assert!(!charts.iter().any(|chart| chart.id == "ksm:table:1"));
        Ok(())
    }

    #[test]
    fn ksm_ambiguous_metadata_does_not_reassign_history() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let play: Play = serde_json::from_value(serde_json::json!({
            "source":"Ksm", "id":"live", "chart":"ksm:table:1", "title":"Song",
            "artist":"", "mode":"EXHAUST", "level":"17", "variant":"",
            "at":1, "kind":"Attempt"
        }))?;
        let chart = Chart {
            source: Source::Ksm,
            id: play.chart.clone(),
            title: play.title.clone(),
            artist: String::new(),
            mode: play.mode.clone(),
            level: play.level.clone(),
            table: String::new(),
            symbol: String::new(),
        };
        store.merge(
            "ksm",
            Source::Ksm,
            &Import {
                plays: vec![play],
                charts: vec![chart.clone()],
                ..Import::default()
            },
            0,
            false,
        )?;
        let a = Chart {
            id: "ksm:online:a".into(),
            ..chart.clone()
        };
        let b = Chart {
            id: "ksm:online:b".into(),
            ..chart
        };
        store.merge(
            "ksm",
            Source::Ksm,
            &Import {
                ksm_os_us_loaded: true,
                charts: vec![a, b],
                ..Import::default()
            },
            0,
            false,
        )?;
        let (plays, charts) = store.load("ksm")?;
        assert_eq!(plays[0].chart, "ksm:table:1");
        assert!(charts.iter().any(|chart| chart.id == "ksm:table:1"));
        Ok(())
    }

    #[test]
    fn replay_metrics_survive_reimport_without_the_replay() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let play = serde_json::from_value(serde_json::json!({
            "source": "Osu", "id": "1", "chart": "abc", "title": "Song", "artist": "",
            "mode": "Mania", "level": "Hard", "variant": "", "at": 123, "kind": "Attempt",
            "estimated_presses": 138, "estimated_seconds": 75
        }))?;
        let mut import = Import {
            plays: vec![play],
            ..Import::default()
        };
        store.merge("osu", Source::Osu, &import, 1, false)?;
        import.plays[0].estimated_presses = None;
        import.plays[0].estimated_seconds = None;
        assert!(!store.merge("osu", Source::Osu, &import, 2, false)?);
        let (plays, _) = store.load("osu")?;
        assert_eq!(plays.len(), 1);
        assert_eq!(plays[0].estimated_presses, Some(138));
        assert_eq!(plays[0].estimated_seconds, Some(75));
        Ok(())
    }

    #[test]
    fn records_ksm_improvements_after_the_initial_scan() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut import = Import {
            plays: vec![Play {
                previous_best: None,
                source: Source::Ksm,
                id: "chart".into(),
                chart: "chart".into(),
                title: "Chart".into(),
                artist: String::new(),
                mode: String::new(),
                level: String::new(),
                variant: String::new(),
                options: String::new(),
                misses: None,
                estimated_presses: None,
                estimated_seconds: None,
                total_notes: None,
                bmz_rule: None,
                bmz_input: None,
                at: None,
                score: Some(100),
                exscore: None,
                max_score: None,
                chart_score: None,
                accuracy: None,
                lamp: None,
                kind: Kind::Snapshot,
            }],
            ..Import::default()
        };
        assert!(store.merge("ksm", Source::Ksm, &import, 1, true)?);
        let (plays, _) = store.load("ksm")?;
        assert_eq!(plays.len(), 1);
        assert_eq!(plays[0].kind, Kind::Snapshot);

        import.plays[0].score = Some(200);
        assert!(store.merge("ksm", Source::Ksm, &import, 2, true)?);
        assert!(!store.merge("ksm", Source::Ksm, &import, 3, true)?);
        let (plays, _) = store.load("ksm")?;
        assert_eq!(plays.len(), 2);
        let update = plays.iter().find(|play| play.kind == Kind::Update).unwrap();
        assert_eq!(update.id, "detected:2:chart");
        assert_eq!(update.at, Some(2));
        assert_eq!(update.score, Some(200));
        assert_eq!(update.previous_best.as_ref().unwrap().score, Some(100.0));
        let refs = plays.iter().collect::<Vec<_>>();
        let date = crate::model::japan_time(2).unwrap().date_naive();
        let updates = crate::model::daily_updates(&refs, date, false);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].score, Some((Some(100.0), 200.0)));

        // A newly encountered chart is an observed first record, not an improvement.
        import.plays[0].id = "new chart".into();
        import.plays[0].chart = "new chart".into();
        assert!(store.merge("ksm", Source::Ksm, &import, 4, true)?);
        let (plays, _) = store.load("ksm")?;
        let refs = plays.iter().collect::<Vec<_>>();
        assert_eq!(crate::model::daily_updates(&refs, date, false).len(), 1);
        assert_eq!(crate::model::daily_updates(&refs, date, true).len(), 2);
        Ok(())
    }

    #[test]
    fn ksm_score_and_lamp_changes_keep_their_own_previous_values() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let make = |id: &str, score: Option<i64>, rank: Option<i32>| -> Play {
            serde_json::from_value(serde_json::json!({
                "source": "Ksm", "id": id, "chart": "chart", "title": "Chart",
                "artist": "", "mode": "", "level": "", "variant": "normal",
                "at": null, "score": score, "max_score": 10000000, "accuracy": null,
                "lamp": rank.map(|rank| serde_json::json!({"rank": rank, "name": format!("lamp {rank}")})),
                "kind": "Snapshot"
            })).unwrap()
        };
        let mut import = Import {
            plays: vec![make("score", Some(100), None), make("lamp", None, Some(1))],
            ..Import::default()
        };
        store.merge("ksm", Source::Ksm, &import, 1, true)?;
        import.plays = vec![make("score", Some(200), None), make("lamp", None, Some(3))];
        store.merge("ksm", Source::Ksm, &import, 2, true)?;
        let (plays, _) = store.load("ksm")?;
        let refs = plays.iter().collect::<Vec<_>>();
        let day = crate::model::japan_time(2).unwrap().date_naive();
        let updates = crate::model::daily_updates(&refs, day, false);
        assert_eq!(updates.len(), 2);
        assert!(updates
            .iter()
            .any(|u| u.score == Some((Some(100.0), 200.0))));
        assert!(updates.iter().any(|u| u
            .lamp
            .is_some_and(|(old, new)| old.unwrap().rank == 1 && new.rank == 3)));

        let mut new_score = make("new score", Some(500), None);
        new_score.chart = "new chart".into();
        let mut new_lamp = make("new lamp", None, Some(2));
        new_lamp.chart = "new chart".into();
        import.plays.extend([new_score, new_lamp]);
        store.merge("ksm", Source::Ksm, &import, 3, true)?;
        let (plays, _) = store.load("ksm")?;
        let refs = plays.iter().collect::<Vec<_>>();
        let firsts = crate::model::daily_updates(&refs, day, true);
        assert_eq!(
            firsts
                .iter()
                .filter(|u| u.play.chart == "new chart")
                .count(),
            2
        );
        let no_firsts = crate::model::daily_updates(&refs, day, false);
        assert!(no_firsts.iter().all(|u| u.play.chart != "new chart"));
        Ok(())
    }

    #[test]
    fn partial_catalog_does_not_replace_known_metadata() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut import = Import {
            charts: vec![Chart {
                source: Source::Beatoraja,
                id: "old".into(),
                title: "Known title".into(),
                artist: String::new(),
                mode: "7K".into(),
                level: "12".into(),
                table: String::new(),
                symbol: String::new(),
            }],
            ..Import::default()
        };
        store.merge_checked("bms", Source::Beatoraja, &import, 1, false, Some("first"))?;
        import.incomplete = true;
        import.charts[0].title = "Incomplete title".into();
        let mut new_chart = import.charts[0].clone();
        new_chart.id = "new".into();
        import.charts.push(new_chart);
        store.merge("bms", Source::Beatoraja, &import, 2, false)?;
        let (_, charts) = store.load("bms")?;
        assert_eq!(charts.len(), 2);
        assert!(charts.iter().any(|chart| chart.id == "old" && chart.title == "Known title"));
        assert!(store.cached_notices("bms", "first")?.is_none());
        import.incomplete = false;
        import.charts.remove(0);
        store.merge("bms", Source::Beatoraja, &import, 3, false)?;
        let (_, charts) = store.load("bms")?;
        assert_eq!(charts.len(), 1);
        assert_eq!(charts[0].id, "new");
        Ok(())
    }

    #[test]
    fn catalog_sync_replaces_ksm_entries_and_retains_djmax_entries() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        for (source, scope, expected_ids) in [
            (Source::Ksm, "ksm", &["new"][..]),
            (Source::Djmax, "djmax", &["new", "old"][..]),
        ] {
            let mut import = Import {
                charts: vec![Chart {
                    source,
                    id: "old".into(),
                    title: "Chart".into(),
                    artist: String::new(),
                    mode: String::new(),
                    level: String::new(),
                    table: String::new(),
                    symbol: String::new(),
                }],
                ..Import::default()
            };
            assert!(store.merge(scope, source, &import, 1, false)?);
            assert!(!store.merge(scope, source, &import, 2, false)?);
            import.charts[0].id = "new".into();
            assert!(store.merge(scope, source, &import, 3, false)?);
            let (_, charts) = store.load(scope)?;
            let mut ids: Vec<_> = charts.iter().map(|chart| chart.id.as_str()).collect();
            ids.sort_unstable();
            assert_eq!(ids, expected_ids);
        }
        Ok(())
    }
}
