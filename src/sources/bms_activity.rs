use crate::{
    activity::{Activity, GameActivity},
    model::japan_time,
};
use rusqlite::Connection;
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Estimate {
    pub presses: Option<u64>,
    pub seconds: Option<u64>,
}

#[derive(Deserialize)]
struct Replay {
    #[serde(default)]
    events: Vec<Event>,
}
#[derive(Deserialize)]
struct Event {
    kind: String,
    time: i64,
}

type Cache = HashMap<PathBuf, (SystemTime, u64, Option<Estimate>)>;
static REPLAYS: OnceLock<Mutex<Cache>> = OnceLock::new();

pub(super) fn replay(profile: &Path, name: &str) -> Option<Estimate> {
    let relative = Path::new(name);
    if name.is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let path = profile.join(relative);
    let metadata = std::fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > 32_000_000 {
        return None;
    }
    let modified = metadata.modified().ok()?;
    let cache = REPLAYS.get_or_init(Default::default);
    if let Some((_, _, value)) = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&path)
        .filter(|(m, n, _)| *m == modified && *n == metadata.len())
    {
        return *value;
    }
    let value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| toml::from_str::<Replay>(&s).ok())
        .and_then(|r| {
            let min = r.events.iter().map(|e| e.time).filter(|t| *t >= 0).min()?;
            let max = r.events.iter().map(|e| e.time).filter(|t| *t >= 0).max()?;
            Some(Estimate {
                presses: Some(
                    r.events
                        .iter()
                        .filter(|e| e.kind.eq_ignore_ascii_case("press"))
                        .count() as u64,
                ),
                seconds: Some((max - min) as u64 / 1_000_000),
            })
        });
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path, (modified, metadata.len(), value));
    value
}

// Each player row is a cumulative sample. Keep each counter separate so a
// reset in one column cannot be hidden by growth in another.
fn cumulative(samples: Vec<(i64, [u64; 9])>) -> GameActivity {
    let mut result = GameActivity::default();
    let mut previous = None;
    for (date, values) in samples {
        let mut delta = [0u64; 9];
        for i in 0..9 {
            delta[i] = previous
                .and_then(|prior: [u64; 9]| values[i].checked_sub(prior[i]))
                .unwrap_or(values[i]);
        }
        let has_baseline = previous.replace(values).is_some();
        let presses = delta[..8].iter().copied().fold(0u64, u64::saturating_add);
        let seconds = delta[8];
        result.lifetime.presses =
            Some(result.lifetime.presses.unwrap_or(0).saturating_add(presses));
        result.lifetime.seconds =
            Some(result.lifetime.seconds.unwrap_or(0).saturating_add(seconds));
        // A first cumulative sample can include earlier, undated plays.
        if date <= 0 || !has_baseline {
            continue;
        }
        if let Some(day) = japan_time(date).map(|t| t.date_naive()) {
            let entry = result.days.entry(day).or_insert(Activity::default());
            entry.presses = Some(entry.presses.unwrap_or(0).saturating_add(presses));
            entry.seconds = Some(entry.seconds.unwrap_or(0).saturating_add(seconds));
        }
    }
    result
}

pub(super) fn player(db: &Connection) -> Option<GameActivity> {
    // Missing legacy tables/columns mean unavailable, rather than zero.
    let mut query = db
        .prepare("SELECT date,epg,lpg,egr,lgr,egd,lgd,ebd,lbd,playtime FROM player ORDER BY date")
        .ok()?;
    let samples = query
        .query_map([], |r| {
            let date: i64 = r.get(0)?;
            let mut values = [0; 9];
            for (i, v) in values.iter_mut().enumerate() {
                *v = r.get::<_, Option<i64>>(i + 1)?.unwrap_or(0).max(0) as u64;
            }
            Ok((date, values))
        })
        .ok()?
        .collect::<rusqlite::Result<Vec<_>>>()
        .ok()?;
    if samples.iter().all(|(date, _)| *date <= 0) {
        None
    } else {
        Some(cumulative(samples))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cumulative_samples_handle_resets_and_zero_baseline() {
        let first = [10, 5, 0, 0, 0, 0, 0, 0, 30];
        let second = [3, 9, 0, 0, 0, 0, 0, 0, 5];
        let game = cumulative(vec![
            (0, [0; 9]),
            (1_700_000_000, first),
            (1_700_086_400, second),
        ]);
        assert_eq!(game.lifetime.presses, Some(22));
        assert_eq!(game.lifetime.seconds, Some(35));
        assert_eq!(game.days.len(), 2);
    }
    #[test]
    fn first_sample_without_a_baseline_counts_toward_lifetime() {
        let game = cumulative(vec![(1_700_000_000, [0, 0, 8, 0, 0, 0, 0, 0, 90])]);
        assert_eq!(game.lifetime.presses, Some(8));
        assert_eq!(game.lifetime.seconds, Some(90));
        assert!(game.days.is_empty());
    }

    #[test]
    fn missing_player_table_is_unavailable() {
        assert!(player(&Connection::open_in_memory().unwrap()).is_none());
    }
}
