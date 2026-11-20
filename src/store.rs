use crate::model::{Chart, Import, Kind, Play, Source};
use anyhow::Result;
use rusqlite::{params, Connection};
use std::{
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

    pub fn merge(
        &mut self,
        scope: &str,
        source: Source,
        import: &Import,
        time: i64,
        watching_ksm: bool,
    ) -> Result<bool> {
        let tx = self.0.transaction()?;
        let mut changed = false;
        let was_scanned = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM scanned WHERE scope = ?1)",
            [scope],
            |row| row.get::<_, bool>(0),
        )?;
        let detect_updates = source == Source::Ksm && was_scanned && watching_ksm;
        let prior = if detect_updates {
            read_json::<Play>(&tx, "SELECT data FROM records WHERE scope = ?1", scope)?
                .into_iter()
                .filter(|play| play.kind == Kind::Snapshot)
                .map(|play| (play.id.clone(), play))
                .collect::<std::collections::HashMap<_, _>>()
        } else {
            Default::default()
        };
        {
            let mut write = tx.prepare_cached(
                "INSERT INTO records (scope, id, data) VALUES (?1, ?2, ?3)
                 ON CONFLICT(scope, id) DO UPDATE SET data = excluded.data WHERE data != excluded.data",
            )?;
            for play in &import.plays {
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
                    changed |= write.execute(params![
                        scope,
                        update.id,
                        serde_json::to_string(&update)?
                    ])? > 0;
                }
                changed |=
                    write.execute(params![scope, play.id, serde_json::to_string(play)?])? > 0;
            }
        }
        let signature = catalog_signature(&import.charts);
        let catalog_unchanged = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM catalog_state WHERE scope = ?1 AND signature = ?2)",
            params![scope, signature],
            |row| row.get::<_, bool>(0),
        )?;
        if source == Source::Djmax || !catalog_unchanged {
            if source != Source::Djmax {
                changed |= tx.execute("DELETE FROM charts WHERE scope = ?1", [scope])? > 0;
            }
            let mut write = tx.prepare_cached(
                "INSERT INTO charts (scope, chart_id, category, data) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(scope, chart_id, category) DO UPDATE SET data = excluded.data
                 WHERE data != excluded.data",
            )?;
            for chart in &import.charts {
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
        }
        tx.execute("INSERT OR IGNORE INTO scanned (scope) VALUES (?1)", [scope])?;
        tx.commit()?;
        Ok(changed)
    }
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
