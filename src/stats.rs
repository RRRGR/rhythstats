use crate::model::{BmzInput, BmzRule, Chart, Lamp, Play, Source};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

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
                    .filter(move |source| !statistics || Self::supports_stats(*source))
                    .map(Self::Game),
            )
    }

    fn supports_stats(source: Source) -> bool {
        !matches!(source, Source::Osu | Source::Rizu)
    }

    pub fn metric(self, value: f64) -> String {
        if matches!(self, Self::Game(Source::Ksm | Source::Sdvx)) {
            format!("{value:.0}")
        } else {
            format!("{value:.2}%")
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct BmzFilter {
    pub rule: Option<BmzRule>,
    pub input: Option<BmzInput>,
}

impl BmzFilter {
    pub fn matches(self, filter: Filter, play: &Play) -> bool {
        filter.matches(play.source)
            && (filter != Filter::Game(Source::Bmz)
                || (self.rule.is_none_or(|rule| play.bmz_rule == Some(rule))
                    && self.input.is_none_or(|input| play.bmz_input == Some(input))))
    }
}

#[derive(Default)]
pub struct Best<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub score: Option<f64>,
    pub min_miss_percentage: Option<f64>,
    pub lamp: Option<&'a Lamp>,
    pub played: bool,
}

pub struct Difficulty<'a> {
    pub level: String,
    pub charts: Vec<Best<'a>>,
    pub average: Option<f64>,
    pub average_min_miss_percentage: Option<f64>,
    pub miss_charts: usize,
    pub lamps: BTreeMap<(i32, &'a str), usize>,
}

// Owned presentation data avoids borrowing the worker snapshot across UI renders.
pub struct CachedBest {
    pub title: String,
    pub artist: String,
    pub score: Option<f64>,
    pub min_miss_percentage: Option<f64>,
    pub lamp: Option<Lamp>,
    pub played: bool,
}

pub struct CachedDifficulty {
    pub level: String,
    pub charts: Vec<CachedBest>,
    pub average: Option<f64>,
    pub average_min_miss_percentage: Option<f64>,
    pub miss_charts: usize,
    pub lamps: Vec<((i32, String), usize)>,
}

pub struct StatsView {
    pub tables: Vec<String>,
    pub modes: Vec<String>,
    pub table: String,
    pub mode: String,
    pub levels: Vec<CachedDifficulty>,
}

struct StatsEntry {
    charts: Arc<[Chart]>,
    plays: Arc<[Play]>,
    filter: Filter,
    bmz: BmzFilter,
    requested_table: String,
    requested_mode: String,
    view: Arc<StatsView>,
}

/// A single-entry cache: page, expansion, theme and status changes do not
/// invalidate aggregation. Keep the Arc identities alive to avoid pointer reuse.
#[derive(Default)]
pub struct StatsCache(Option<StatsEntry>);

impl StatsCache {
    pub fn get(
        &mut self,
        charts: &Arc<[Chart]>,
        plays: &Arc<[Play]>,
        filter: Filter,
        bmz: BmzFilter,
        requested_table: &str,
        requested_mode: &str,
    ) -> Arc<StatsView> {
        if let Some(entry) = &self.0 {
            if Arc::ptr_eq(&entry.charts, charts)
                && Arc::ptr_eq(&entry.plays, plays)
                && entry.filter == filter
                && entry.bmz == bmz
                && (entry.requested_table == requested_table || entry.view.table == requested_table)
                && (entry.requested_mode == requested_mode || entry.view.mode == requested_mode)
            {
                return entry.view.clone();
            }
        }
        let mut tables = BTreeSet::new();
        let mut modes = BTreeSet::new();
        for chart in charts.iter().filter(|chart| filter.matches(chart.source)) {
            if !chart.table.is_empty() {
                tables.insert(chart.table.as_str());
            }
            if !chart.mode.is_empty() {
                modes.insert(chart.mode.as_str());
            }
        }
        for play in plays.iter().filter(|play| !play.is_course() && bmz.matches(filter, play)) {
            if !play.mode.is_empty() {
                modes.insert(play.mode.as_str());
            }
        }
        let table = if tables.contains(requested_table) { requested_table } else { "" };
        let mode = if modes.contains(requested_mode) { requested_mode } else { "" };
        let levels = difficulties(charts, plays, filter, bmz, table, mode)
            .into_iter()
            .map(|level| CachedDifficulty {
                level: level.level,
                charts: level.charts.into_iter().map(|best| CachedBest {
                    title: best.title.to_owned(),
                    artist: best.artist.to_owned(),
                    score: best.score,
                    min_miss_percentage: best.min_miss_percentage,
                    lamp: best.lamp.cloned(),
                    played: best.played,
                }).collect(),
                average: level.average,
                average_min_miss_percentage: level.average_min_miss_percentage,
                miss_charts: level.miss_charts,
                lamps: level.lamps.into_iter().map(|((rank, name), count)| ((rank, name.to_owned()), count)).collect(),
            })
            .collect();
        let view = Arc::new(StatsView {
            tables: tables.into_iter().map(str::to_owned).collect(),
            modes: modes.into_iter().map(str::to_owned).collect(),
            table: table.to_owned(),
            mode: mode.to_owned(),
            levels,
        });
        self.0 = Some(StatsEntry {
            charts: charts.clone(),
            plays: plays.clone(),
            filter,
            bmz,
            requested_table: requested_table.to_owned(),
            requested_mode: requested_mode.to_owned(),
            view: view.clone(),
        });
        view
    }
}

pub fn difficulties<'a>(
    charts: &'a [Chart],
    plays: &'a [Play],
    filter: Filter,
    bmz: BmzFilter,
    table: &str,
    mode: &str,
) -> Vec<Difficulty<'a>> {
    let mut groups = BTreeMap::<String, BTreeMap<&str, Best<'_>>>::new();
    let mut chart_levels = HashMap::<&str, BTreeSet<&str>>::new();
    for chart in charts.iter().filter(|chart| {
        Filter::supports_stats(chart.source)
            && filter.matches(chart.source)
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
    for play in plays.iter().filter(|play| {
        !play.is_course()
            && Filter::supports_stats(play.source)
            && bmz.matches(filter, play)
            && (mode.is_empty() || mode == play.mode)
    }) {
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
        let mut miss_percentages = 0.0;
        let mut counted_misses = 0usize;
        let mut lamps = BTreeMap::new();
        let mut charts = entries.into_values().collect::<Vec<_>>();
        for best in &charts {
            if let Some(score) = best.score {
                sum += score;
                scored += 1;
            }
            if let Some(value) = best.min_miss_percentage {
                miss_percentages += value;
                counted_misses += 1;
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
            average_min_miss_percentage: (counted_misses > 0)
                .then(|| miss_percentages / counted_misses as f64),
            miss_charts: counted_misses,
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
    if let Some(percentage) = play.miss_percentage() {
        best.min_miss_percentage = Some(
            best.min_miss_percentage
                .map_or(percentage, |previous| previous.min(percentage)),
        );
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
    fn statistics_cache_reuses_unchanged_snapshot_and_invalidates_filters() {
        let charts: Arc<[Chart]> = vec![Chart {
            source: Source::Ksm,
            id: "chart".into(),
            title: "Song".into(),
            artist: String::new(),
            mode: "infinite".into(),
            level: "18".into(),
            table: "table".into(),
            symbol: String::new(),
        }].into();
        let plays: Arc<[Play]> = Vec::new().into();
        let mut cache = StatsCache::default();
        let filter = Filter::Game(Source::Ksm);
        let bmz = BmzFilter::default();
        let first = cache.get(&charts, &plays, filter, bmz, "table", "infinite");
        let same = cache.get(&charts, &plays, filter, bmz, "table", "infinite");
        assert!(Arc::ptr_eq(&first, &same));
        assert_eq!(first.levels.len(), 1);
        let changed = cache.get(&charts, &plays, filter, bmz, "missing", "infinite");
        assert!(!Arc::ptr_eq(&first, &changed));
        assert!(changed.table.is_empty());
        let replacement: Arc<[Chart]> = Vec::new().into();
        let empty = cache.get(&replacement, &plays, filter, bmz, "table", "infinite");
        assert!(empty.levels.is_empty());
        assert!(!Arc::ptr_eq(&changed, &empty));
    }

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
            symbol: "sl".into(),
        };
        let play = |source, id: &str, accuracy, rank| Play {
            previous_best: None,
            source,
            id: format!("{id}-{accuracy}"),
            chart: id.into(),
            title: id.into(),
            artist: String::new(),
            mode: "7K".into(),
            level: "12".into(),
            variant: String::new(),
            options: String::new(),
            misses: Some(if rank == 2 { 0 } else { 12 }),
            estimated_presses: None,
            estimated_seconds: None,
            total_notes: (id == "b").then_some(400),
            bmz_rule: (source == Source::Bmz).then_some(BmzRule::Beatoraja),
            bmz_input: (id == "a" && source == Source::Bmz).then_some(BmzInput::Keyboard),
            at: None,
            score: None,
            exscore: None,
            max_score: (id == "a").then_some(200),
            chart_score: None,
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
        let levels = difficulties(
            &charts,
            &plays,
            Filter::Bms,
            BmzFilter::default(),
            "Satellite",
            "7K",
        );
        assert_eq!(levels.len(), 1);
        assert_eq!(levels[0].charts.len(), 3);
        assert_eq!(levels[0].average, Some(80.0));
        assert_eq!(levels[0].average_min_miss_percentage, Some(1.5));
        assert_eq!(levels[0].miss_charts, 2);
        assert_eq!(levels[0].lamps[&(2, "Higher")], 1);
        assert_eq!(levels[0].lamps[&(-2, "未記録")], 1);

        let filter = BmzFilter {
            rule: Some(BmzRule::Beatoraja),
            input: Some(BmzInput::Keyboard),
        };
        let levels = difficulties(
            &charts,
            &plays,
            Filter::Game(Source::Bmz),
            filter,
            "Satellite",
            "7K",
        );
        assert_eq!(levels[0].charts.len(), 3);
        assert_eq!(levels[0].average, Some(90.0));
        assert_eq!(levels[0].average_min_miss_percentage, Some(12.0));

        let mut course = play(Source::Bmz, "course:2:abc", 99.0, 10);
        course.chart = "course:2:abc".into();
        assert!(
            difficulties(&[], &[course], Filter::Bms, BmzFilter::default(), "", "",).is_empty()
        );
    }
}
