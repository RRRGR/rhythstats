use crate::model::{Chart, Lamp, Play, Source};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Bms,
    Game(Source),
}

impl Filter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全ゲーム",
            Self::Bms => "BMS 両プレイヤー",
            Self::Game(source) => source.label(),
        }
    }

    pub fn matches(self, source: Source) -> bool {
        match self {
            Self::All => true,
            Self::Bms => source.is_bms(),
            Self::Game(wanted) => source == wanted,
        }
    }

    pub fn choices(statistics: bool) -> impl Iterator<Item = Self> {
        [Self::All, Self::Bms]
            .into_iter()
            .filter(move |choice| !statistics || *choice != Self::All)
            .chain(
                Source::ALL
                    .into_iter()
                    .filter(move |source| !statistics || *source != Source::Osu)
                    .map(Self::Game),
            )
    }

    pub fn metric(self, value: f64) -> String {
        if self == Self::Game(Source::Ksm) {
            format!("{value:.0}")
        } else {
            format!("{value:.2}%")
        }
    }
}

#[derive(Default)]
pub struct Best<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub score: Option<f64>,
    pub lamp: Option<&'a Lamp>,
    pub played: bool,
}

pub struct Difficulty<'a> {
    pub level: String,
    pub charts: Vec<Best<'a>>,
    pub average: Option<f64>,
    pub lamps: BTreeMap<(i32, &'a str), usize>,
}

pub fn difficulties<'a>(
    charts: &'a [Chart],
    plays: &'a [Play],
    filter: Filter,
    table: &str,
    mode: &str,
) -> Vec<Difficulty<'a>> {
    let mut groups = BTreeMap::<String, BTreeMap<&str, Best<'_>>>::new();
    let mut chart_levels = HashMap::<&str, BTreeSet<&str>>::new();
    for chart in charts.iter().filter(|chart| {
        filter.matches(chart.source)
            && chart.table == table
            && (mode.is_empty()
                || mode == chart.mode
                || (!table.is_empty() && chart.mode.is_empty()))
    }) {
        if chart.source == Source::Djmax && table.is_empty() {
            continue;
        }
        let level = level_label(&chart.level);
        chart_levels.entry(&chart.id).or_default().insert(level);
        let best = groups
            .entry(level.to_owned())
            .or_default()
            .entry(&chart.id)
            .or_default();
        if best.title.is_empty() {
            best.title = &chart.title;
            best.artist = &chart.artist;
        }
    }
    for play in plays
        .iter()
        .filter(|play| filter.matches(play.source) && (mode.is_empty() || mode == play.mode))
    {
        if table.is_empty() {
            if play.source == Source::Djmax {
                if !play.mode.is_empty() && !play.variant.is_empty() {
                    let level = [&play.mode, &play.variant, &play.level]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(" ");
                    add(&mut groups, &level, play);
                }
            } else {
                add(&mut groups, level_label(&play.level), play);
            }
        } else if let Some(levels) = chart_levels.get(play.chart.as_str()) {
            for level in levels {
                add(&mut groups, level, play);
            }
        }
    }
    let mut output = Vec::new();
    for (level, entries) in groups {
        let mut sum = 0.0;
        let mut scored = 0;
        let mut lamps = BTreeMap::new();
        let mut charts = entries.into_values().collect::<Vec<_>>();
        for best in &charts {
            if let Some(score) = best.score {
                sum += score;
                scored += 1;
            }
            let status = best.lamp.map_or_else(
                || {
                    if best.played {
                        (-1, "ランプ不明")
                    } else {
                        (-2, "未記録")
                    }
                },
                |lamp| (lamp.rank, lamp.name.as_str()),
            );
            *lamps.entry(status).or_default() += 1;
        }
        charts.sort_by_cached_key(|chart| chart.title.to_lowercase());
        output.push(Difficulty {
            level,
            charts,
            average: (scored > 0).then(|| sum / f64::from(scored)),
            lamps,
        });
    }
    output.sort_by(|a, b| {
        let (prefix_a, value_a, label_a) = natural_level(&a.level);
        let (prefix_b, value_b, label_b) = natural_level(&b.level);
        prefix_a
            .cmp(prefix_b)
            .then_with(|| value_a.total_cmp(&value_b))
            .then_with(|| label_a.cmp(label_b))
    });
    output
}

fn add<'a>(
    groups: &mut BTreeMap<String, BTreeMap<&'a str, Best<'a>>>,
    level: &str,
    play: &'a Play,
) {
    let best = groups
        .entry(level.to_owned())
        .or_default()
        .entry(&play.chart)
        .or_default();
    best.played = true;
    if best.title.is_empty() || best.title == play.chart {
        best.title = &play.title;
        best.artist = &play.artist;
    }
    if let Some(score) = play.metric().filter(|value| value.is_finite()) {
        best.score = Some(best.score.map_or(score, |previous| previous.max(score)));
    }
    if let Some(lamp) = &play.lamp {
        if best.lamp.is_none_or(|previous| lamp.rank > previous.rank) {
            best.lamp = Some(lamp);
        }
    }
}

fn level_label(value: &str) -> &str {
    if value.is_empty() {
        "難易度不明"
    } else {
        value
    }
}

fn natural_level(label: &str) -> (&str, f64, &str) {
    let without_suffix = label.trim_end_matches(['+', '-']);
    let start = without_suffix
        .trim_end_matches(|c: char| c.is_ascii_digit() || c == '.')
        .len();
    let (prefix, number) = without_suffix.split_at(start);
    let offset = if label.ends_with('-') {
        -0.0001
    } else if label.ends_with('+') {
        0.0001
    } else {
        0.0
    };
    (
        prefix,
        number.parse::<f64>().unwrap_or(f64::INFINITY) + offset,
        label,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    #[test]
    fn uses_one_best_per_chart_across_bms_players() {
        let chart = |source, id: &str| Chart {
            source,
            id: id.into(),
            title: id.into(),
            artist: String::new(),
            mode: "7K".into(),
            level: "1".into(),
            table: "Satellite".into(),
        };
        let play = |source, id: &str, accuracy, rank| Play {
            source,
            id: format!("{id}-{accuracy}"),
            chart: id.into(),
            title: id.into(),
            artist: String::new(),
            mode: "7K".into(),
            level: "12".into(),
            variant: String::new(),
            at: None,
            score: None,
            max_score: None,
            accuracy: Some(accuracy),
            lamp: Some(Lamp {
                rank,
                name: if rank == 2 { "Higher" } else { "Lower" }.into(),
            }),
            kind: Kind::Snapshot,
        };
        let charts = [
            chart(Source::Bmz, "a"),
            chart(Source::Beatoraja, "a"),
            chart(Source::Bmz, "b"),
            chart(Source::Bmz, "unplayed"),
        ];
        let plays = [
            play(Source::Bmz, "a", 90.0, 1),
            play(Source::Beatoraja, "a", 80.0, 2),
            play(Source::Bmz, "b", 70.0, 1),
        ];
        let levels = difficulties(&charts, &plays, Filter::Bms, "Satellite", "7K");
        assert_eq!(levels.len(), 1);
        assert_eq!(levels[0].charts.len(), 3);
        assert_eq!(levels[0].average, Some(80.0));
        assert_eq!(levels[0].lamps[&(2, "Higher")], 1);
        assert_eq!(levels[0].lamps[&(-2, "未記録")], 1);
    }
}
