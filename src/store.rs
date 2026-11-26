use crate::model::{Chart, Import, Kind, Play, Source};
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::{
    collections::HashMap,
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
        Ok((
            read_json(&self.0, "SELECT data FROM records WHERE scope = ?1", scope)?,
            read_json(&self.0, "SELECT data FROM charts WHERE scope = ?1", scope)?,
        ))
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
        let changed = merge_records(&tx, scope, std::slice::from_ref(play), 0, false)?;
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
        let was_scanned = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM scanned WHERE scope = ?1)",
            [scope],
            |row| row.get::<_, bool>(0),
        )?;
        let detect_updates = source == Source::Ksm && was_scanned && watching_ksm;
        let records_changed = merge_records(&tx, scope, &import.plays, time, detect_updates)?;
        let activity_changed = if let Some(activity) = &import.player_activity {
            tx.execute(
                "INSERT INTO player_activity(scope,data) VALUES (?1,?2)
                ON CONFLICT(scope) DO UPDATE SET data=excluded.data WHERE data != excluded.data",
                params![scope, serde_json::to_string(activity)?],
            )? > 0
        } else {
            false
        };
        let charts_changed = sync_catalog(&tx, scope, source, &import.charts)?;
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
        Ok(records_changed || charts_changed || activity_changed)
    }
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
