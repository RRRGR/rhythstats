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
