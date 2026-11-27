use crate::{
    model::{japan_time, Kind, Play, Source},
    stats::Filter,
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    pub presses: Option<u64>,
    pub seconds: Option<u64>,
}

impl Activity {
    fn add(&mut self, other: Self) {
        for (total, value) in [
            (&mut self.presses, other.presses),
            (&mut self.seconds, other.seconds),
        ] {
            if let Some(value) = value {
                *total = Some(total.unwrap_or(0).saturating_add(value));
            }
        }
    }
}

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct GameActivity {
    pub days: BTreeMap<NaiveDate, Activity>,
    pub lifetime: Activity,
}

#[derive(Default)]
pub struct ActivityIndex(BTreeMap<Source, GameActivity>);

impl ActivityIndex {
    pub fn build(plays: &[Play], beatoraja: Option<GameActivity>) -> Self {
        let mut games = BTreeMap::<Source, GameActivity>::new();
        if let Some(stats) = beatoraja {
            games.insert(Source::Beatoraja, stats);
        }
        for play in plays.iter().filter(|p| {
            p.kind == Kind::Attempt && matches!(p.source, Source::Bmz | Source::Osu | Source::Rizu)
        }) {
            let Some(day) = play.at.and_then(japan_time).map(|t| t.date_naive()) else {
                continue;
            };
            let sample = Activity {
                presses: play.estimated_presses,
                seconds: play.estimated_seconds,
            };
            let game = games.entry(play.source).or_default();
            game.days.entry(day).or_default().add(sample);
            game.lifetime.add(sample);
        }
        Self(games)
    }

    /// Sum per-play estimates within an inclusive timestamp range. Daily-only
    /// beatoraja totals cannot be apportioned to a session.
    pub fn session(plays: &[Play], filter: Filter, start: i64, end: i64) -> Activity {
        let mut total = Activity::default();
        for play in plays.iter().filter(|play| {
            play.kind == Kind::Attempt
                && matches!(play.source, Source::Bmz | Source::Osu | Source::Rizu)
                && filter.matches(play.source)
                && play.at.is_some_and(|at| (start..=end).contains(&at))
        }) {
            total.add(Activity {
                presses: play.estimated_presses,
                seconds: play.estimated_seconds,
            });
        }
        total
    }

    pub fn totals(&self, filter: Filter, date: NaiveDate) -> (Activity, Activity) {
        let mut day = Activity::default();
        let mut lifetime = Activity::default();
        for (source, game) in &self.0 {
            if filter.matches(*source) {
                if let Some(activity) = game.days.get(&date) {
                    day.add(*activity);
                }
                lifetime.add(game.lifetime);
            }
        }
        (day, lifetime)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_sums_supported_attempts_at_inclusive_boundaries() {
        let play = |source: &str, kind: &str, at: i64| -> Play {
            serde_json::from_value(serde_json::json!({
                "source": source, "id": "1", "chart": "c", "title": "Song",
                "artist": "", "mode": "", "level": "", "variant": "",
                "at": at, "kind": kind, "score": null, "max_score": null,
                "accuracy": null, "lamp": null,
                "estimated_presses": 10, "estimated_seconds": 20
            }))
            .unwrap()
        };
        let plays = [
            play("Osu", "Attempt", 10),
            play("Rizu", "Attempt", 20),
            play("Bmz", "Attempt", 21),
            play("Osu", "Snapshot", 15),
            play("Beatoraja", "Attempt", 15),
        ];
        assert_eq!(
            ActivityIndex::session(&plays, Filter::All, 10, 20),
            Activity {
                presses: Some(20),
                seconds: Some(40),
            }
        );
    }

    #[test]
    fn adds_available_values_without_turning_missing_data_into_zero() {
        let mut total = Activity::default();
        total.add(Activity {
            presses: Some(0),
            seconds: None,
        });
        assert_eq!(total.presses, Some(0));
        assert_eq!(total.seconds, None);
        total.add(Activity {
            presses: Some(3),
            seconds: Some(7),
        });
        assert_eq!(
            total,
            Activity {
                presses: Some(3),
                seconds: Some(7)
            }
        );
    }
}
