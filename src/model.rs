use crate::i18n::Language;
use chrono::{DateTime, FixedOffset, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[path = "auto_detect.rs"]
mod auto_detect;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
pub enum Source {
    Bmz,
    Beatoraja,
    Ksm,
    Osu,
    Djmax,
    Rizu,
    Sdvx,
    Etterna,
}

impl Source {
    pub const ALL: [Self; 8] = [
        Self::Bmz,
        Self::Beatoraja,
        Self::Ksm,
        Self::Osu,
        Self::Djmax,
        Self::Rizu,
        Self::Sdvx,
        Self::Etterna,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bmz => "BMZ Player",
            Self::Beatoraja => "beatoraja / LR2oraja",
            Self::Ksm => "K-Shoot MANIA",
            Self::Osu => "osu! stable",
            Self::Djmax => "DJMAX RESPECT V",
            Self::Rizu => "Rizu",
            Self::Sdvx => "SOUND VOLTEX",
            Self::Etterna => "Etterna",
        }
    }

    pub fn is_bms(self) -> bool {
        matches!(self, Self::Bmz | Self::Beatoraja)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Attempt,
    Snapshot,
    Update,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Attempt => "プレー",
            Self::Snapshot => "ベスト記録",
            Self::Update => "記録更新",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lamp {
    pub rank: i32,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PreviousBest {
    pub score: Option<f64>,
    pub lamp: Option<Lamp>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum ReviewSection {
    Score,
    Clear,
    Misses,
    NewAaa,
    NewS,
}

impl ReviewSection {
    pub const ALL: [Self; 5] = [
        Self::Score,
        Self::Clear,
        Self::Misses,
        Self::NewAaa,
        Self::NewS,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Score => "スコア更新",
            Self::Clear => "クリア更新",
            Self::Misses => "ミス数更新",
            Self::NewAaa => "新規AAA",
            Self::NewS => "新規S",
        }
    }

    pub fn matches(self, update: &DailyUpdate<'_>) -> bool {
        match self {
            Self::Score => update.score.is_some(),
            Self::Clear => update.lamp.is_some(),
            Self::Misses => update.misses.is_some(),
            Self::NewAaa | Self::NewS => update.new_rank == Some(self),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum BmzRule {
    Beatoraja,
    Lr2oraja,
}

impl BmzRule {
    pub fn label(self) -> &'static str {
        match self {
            Self::Beatoraja => "beatoraja",
            Self::Lr2oraja => "LR2oraja",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum BmzInput {
    Keyboard,
    Controller,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "source")]
pub enum StatsGame {
    Bms,
    Game(Source),
}

impl Default for StatsGame {
    fn default() -> Self {
        Self::Bms
    }
}

impl BmzInput {
    pub fn label(self) -> &'static str {
        match self {
            Self::Keyboard => "キーボード",
            Self::Controller => "コントローラー",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ChartScore {
    OsuManiaV1(f64),
    OsuManiaV2(f64),
    BmsExScore(u64),
    QuaverAccuracy(f64),
}

impl std::fmt::Display for ChartScore {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OsuManiaV1(value) => write!(out, "osu! V1 {value:.2}%"),
            Self::OsuManiaV2(value) => write!(out, "osu! V2 {value:.2}%"),
            Self::BmsExScore(value) => write!(out, "BMS EX {value}"),
            Self::QuaverAccuracy(value) => write!(out, "Quaver {value:.2}%"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Play {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_best: Option<PreviousBest>,
    pub source: Source,
    pub id: String,
    pub chart: String,
    pub title: String,
    pub artist: String,
    pub mode: String,
    pub level: String,
    pub variant: String,
    #[serde(default)]
    pub options: String,
    #[serde(default)]
    pub misses: Option<i64>,
    #[serde(default)]
    pub total_notes: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_presses: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_seconds: Option<u64>,
    #[serde(default)]
    pub bmz_rule: Option<BmzRule>,
    #[serde(default)]
    pub bmz_input: Option<BmzInput>,
    pub at: Option<i64>,
    pub score: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exscore: Option<i64>,
    pub max_score: Option<i64>,
    pub accuracy: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart_score: Option<ChartScore>,
    pub lamp: Option<Lamp>,
    pub kind: Kind,
}

impl Play {
    fn review_rank(&self) -> Option<(ReviewSection, bool, Option<bool>)> {
        let prior_score = self.previous_best.as_ref().and_then(|prior| prior.score);
        let (section, reached, prior) = match self.source {
            Source::Bmz | Source::Beatoraja if !self.is_course() => {
                let max = self.max_score.filter(|&max| max > 0)?;
                let score = self.score.filter(|&score| (0..=max).contains(&score))?;
                (
                    ReviewSection::NewAaa,
                    i128::from(score) * 9 >= i128::from(max) * 8,
                    prior_score.map(|old| old >= 800.0 / 9.0),
                )
            }
            Source::Sdvx | Source::Ksm if !self.is_course() => {
                let score = self
                    .score
                    .filter(|score| (0..=10_000_000).contains(score))?;
                // Use the SDVX S threshold for KSM's 10-million-point score as well.
                (
                    ReviewSection::NewS,
                    crate::sdvx_reports::grade(score) == "S",
                    prior_score.map(|old| old >= 9_900_000.0),
                )
            }
            Source::Osu if self.mode == "Mania" || self.mode.starts_with("Mania ") => (
                ReviewSection::NewS,
                self.accuracy
                    .filter(|accuracy| (0.0..=100.0).contains(accuracy))?
                    > 95.0,
                None,
            ),
            _ => return None,
        };
        Some((section, reached, prior))
    }

    pub fn is_course(&self) -> bool {
        self.chart.starts_with("course:")
    }

    pub fn course_stage_count(&self) -> Option<usize> {
        self.chart
            .strip_prefix("course:")?
            .split_once(':')?
            .0
            .parse()
            .ok()
            .filter(|count| *count > 0)
    }

    pub fn miss_percentage(&self) -> Option<f64> {
        let misses = self.misses.filter(|value| *value >= 0)?;
        if misses == 0
            && (self.source == Source::Ksm
                || (self.source == Source::Djmax
                    && self.lamp.as_ref().is_none_or(|lamp| lamp.rank > 0)))
        {
            return Some(0.0);
        }
        let notes = self
            .total_notes
            .or_else(|| match self.source {
                // BMS records store a maximum EX score of two points per note.
                Source::Bmz | Source::Beatoraja => self.max_score.map(|score| score / 2),
                _ => None,
            })
            .filter(|notes| *notes > 0)?;
        Some(misses as f64 * 100.0 / notes as f64)
    }

    pub fn metric(&self) -> Option<f64> {
        match self.source {
            Source::Bmz | Source::Beatoraja | Source::Djmax | Source::Rizu | Source::Etterna => {
                self.accuracy.or_else(|| {
                    let max = self.max_score.filter(|max| *max > 0)?;
                    Some(self.score? as f64 * 100.0 / max as f64)
                })
            }
            _ => self.score.map(|score| score as f64),
        }
    }
}

pub fn course_chart_id(stage_count: usize, identity: &str) -> String {
    format!("course:{stage_count}:{identity}")
}

#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub struct Chart {
    pub source: Source,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub mode: String,
    pub level: String,
    pub table: String,
    #[serde(default)]
    pub symbol: String,
}

#[derive(Default)]
pub struct Import {
    pub incomplete: bool,
    pub ksm_os_us_loaded: bool,
    pub player_activity: Option<crate::activity::GameActivity>,
    pub plays: Vec<Play>,
    pub charts: Vec<Chart>,
    pub notices: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SdvxMode {
    #[default]
    Capture,
    Helper,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrajaMode {
    #[default]
    Off,
    Beatoraja,
    Bmz,
    Helper,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub language: Language,
    pub light_theme: bool,
    pub raw_counts: bool,
    pub input_overlay_enabled: bool,
    pub bmz: PathBuf,
    pub bmz_profile: String,
    pub beatoraja: PathBuf,
    pub beatoraja_profile: String,
    pub oraja_mode: OrajaMode,
    pub oraja_selection_overlay: bool,
    pub oraja_helper_path: PathBuf,
    pub ksm: PathBuf,
    pub ksm_profile: String,
    pub ksm_capture: bool,
    pub osu: PathBuf,
    pub djmax: PathBuf,
    pub djmax_screenshots: PathBuf,
    pub djmax_capture: bool,
    pub rizu: PathBuf,
    pub etterna: PathBuf,
    pub etterna_profile: String,
    pub etterna_local_time: bool,
    pub sdvx_mode: SdvxMode,
    pub sdvx_path: PathBuf,
    pub sdvx_exe: PathBuf,
    pub sdvx_screenshots: PathBuf,
    #[serde(default, deserialize_with = "deserialize_overlay_games")]
    pub generic_overlay: BTreeSet<Source>,
    #[serde(default)]
    pub history_table: String,
    #[serde(default)]
    pub history_tables: Vec<String>,
    #[serde(default)]
    pub stats_game: StatsGame,
    #[serde(default)]
    pub stats_table: String,
    #[serde(default)]
    pub stats_mode: String,
    #[serde(default)]
    pub stats_bmz_rule: Option<BmzRule>,
    #[serde(default)]
    pub stats_bmz_input: Option<BmzInput>,
    pub auto_review: bool,
    pub review_include_first: bool,
    pub review_sections: BTreeSet<ReviewSection>,
}

fn deserialize_overlay_games<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeSet<Source>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Games {
        Multiple(BTreeSet<Source>),
        Legacy(Option<Source>),
    }
    Ok(match Games::deserialize(deserializer)? {
        Games::Multiple(games) => games,
        Games::Legacy(game) => game.into_iter().collect(),
    })
}

impl Default for Config {
    fn default() -> Self {
        let helper = crate::sources::sdvx::bundled_dir();
        let bundled = helper.join("sdvx_helper.exe").is_file();
        Self {
            language: Language::default(),
            light_theme: false,
            raw_counts: false,
            input_overlay_enabled: false,
            bmz: PathBuf::new(),
            bmz_profile: "default".into(),
            beatoraja: PathBuf::new(),
            beatoraja_profile: "player1".into(),
            oraja_mode: OrajaMode::Off,
            oraja_selection_overlay: false,
            oraja_helper_path: PathBuf::new(),
            ksm: PathBuf::new(),
            ksm_profile: "PLAYER".into(),
            ksm_capture: true,
            osu: PathBuf::new(),
            djmax: PathBuf::new(),
            djmax_screenshots: PathBuf::new(),
            djmax_capture: true,
            rizu: PathBuf::new(),
            etterna: PathBuf::new(),
            etterna_profile: "00000000".into(),
            etterna_local_time: false,
            sdvx_mode: if bundled {
                SdvxMode::Helper
            } else {
                SdvxMode::Capture
            },
            sdvx_path: if bundled { helper } else { PathBuf::new() },
            sdvx_exe: PathBuf::new(),
            sdvx_screenshots: PathBuf::new(),
            generic_overlay: BTreeSet::new(),
            history_table: String::new(),
            history_tables: Vec::new(),
            stats_game: StatsGame::default(),
            stats_table: String::new(),
            stats_mode: String::new(),
            stats_bmz_rule: None,
            stats_bmz_input: None,
            auto_review: false,
            review_include_first: true,
            review_sections: ReviewSection::ALL.into_iter().collect(),
        }
    }
}

impl Config {
    /// Detect common installation locations for a new configuration only.
    pub fn detect_defaults() -> Self {
        auto_detect::detect(Self::default())
    }
}

pub fn japan_time(at: i64) -> Option<DateTime<FixedOffset>> {
    Some(DateTime::from_timestamp(at, 0)?.with_timezone(&FixedOffset::east_opt(9 * 3600)?))
}

/// Unix timestamp at the start of a date in Japan time.
pub fn japan_day_start(date: NaiveDate) -> Option<i64> {
    date.and_hms_opt(0, 0, 0)?
        .and_utc()
        .timestamp()
        .checked_sub(9 * 3600)
}

pub fn today() -> NaiveDate {
    japan_time(Utc::now().timestamp())
        .expect("current time in JST")
        .date_naive()
}

/// A review selection in Japan time, or an inclusive range of Unix timestamps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewRange {
    Date(NaiveDate),
    Dates(BTreeSet<NaiveDate>),
    Timestamps { start: i64, end: i64 },
}

impl ReviewRange {
    pub fn contains(&self, at: i64) -> bool {
        japan_time(at).is_some_and(|time| self.contains_day(at, time.date_naive()))
    }

    fn contains_day(&self, at: i64, day: NaiveDate) -> bool {
        match self {
            Self::Date(date) => day == *date,
            Self::Dates(dates) => dates.contains(&day),
            Self::Timestamps { start, end } => (*start..=*end).contains(&at),
        }
    }

    fn before_start(&self, at: i64, day: NaiveDate) -> bool {
        match self {
            Self::Date(date) => day < *date,
            Self::Dates(dates) => dates.first().is_some_and(|date| day < *date),
            Self::Timestamps { start, .. } => at < *start,
        }
    }

    fn through_end(&self, at: i64, day: NaiveDate) -> bool {
        match self {
            Self::Date(date) => day <= *date,
            Self::Dates(dates) => dates.last().is_some_and(|date| day <= *date),
            Self::Timestamps { start, end } => start <= end && at <= *end,
        }
    }
}

/// Find sessions crossing midnight with at least one attempt on the selected JST date.
/// Attempts exactly 60 minutes apart belong to the same session.
pub fn suggest_sessions(data: &[&Play], date: NaiveDate) -> Vec<ReviewRange> {
    let mut attempts = data
        .iter()
        .filter_map(|play| {
            let at = play.at?;
            let day = japan_time(at)?.date_naive();
            (play.kind == Kind::Attempt).then_some((at, day))
        })
        .collect::<Vec<_>>();
    attempts.sort_unstable();
    attempts
        .chunk_by(|earlier, later| later.0 - earlier.0 <= 60 * 60)
        .filter_map(|session| {
            let &(_, first_day) = session.first()?;
            let &(end, last_day) = session.last()?;
            if first_day != last_day && session.iter().any(|&(_, day)| day == date) {
                Some(ReviewRange::Timestamps {
                    start: japan_day_start(first_day)?,
                    end,
                })
            } else {
                None
            }
        })
        .collect()
}

#[derive(Default, Debug)]
pub struct Review {
    pub attempts: usize,
    pub updates: usize,
    pub new_charts: usize,
    pub score_improvements: usize,
    pub lamp_improvements: usize,
}

/// Improvements made by one dated record, compared with the best before it.
pub struct DailyUpdate<'a> {
    pub play: &'a Play,
    pub score: Option<(Option<f64>, f64)>,
    pub lamp: Option<(Option<&'a Lamp>, &'a Lamp)>,
    pub misses: Option<(Option<i64>, i64)>,
    pub new_rank: Option<ReviewSection>,
}

/// Compare records in chronological order, including earlier plays on the same day.
/// Snapshots are never reported as dated updates.
#[cfg(test)]
pub fn daily_updates<'a>(
    data: &[&'a Play],
    date: NaiveDate,
    include_first: bool,
) -> Vec<DailyUpdate<'a>> {
    daily_updates_for_dates(data, &BTreeSet::from([date]), include_first)
}

#[cfg(test)]
pub fn daily_updates_for_dates<'a>(
    data: &[&'a Play],
    dates: &BTreeSet<NaiveDate>,
    include_first: bool,
) -> Vec<DailyUpdate<'a>> {
    updates_for_range(data, &ReviewRange::Dates(dates.clone()), include_first)
}

fn ksm_saved_charts<'a>(data: &[&'a Play]) -> BTreeSet<&'a str> {
    data.iter()
        .filter(|play| {
            play.source == Source::Ksm
                && play.kind == Kind::Snapshot
                && (play.score.is_some() || play.lamp.is_some())
        })
        .map(|play| play.chart.as_str())
        .collect()
}

pub fn updates_for_range<'a>(
    data: &[&'a Play],
    range: &ReviewRange,
    include_first: bool,
) -> Vec<DailyUpdate<'a>> {
    #[derive(Default)]
    struct Best<'a> {
        score: Option<f64>,
        lamp: Option<&'a Lamp>,
        misses: Option<i64>,
        seen: bool,
    }

    let ksm_saved = ksm_saved_charts(data);
    let mut records = data
        .iter()
        .copied()
        .filter_map(|play| {
            let at = play.at?;
            let day = japan_time(at)?.date_naive();
            (range.through_end(at, day) && (play.kind != Kind::Snapshot || play.source.is_bms()))
                .then_some((at, day, play))
        })
        .collect::<Vec<_>>();
    // Dated BMS snapshots can establish a rank already held, but a play at the
    // same timestamp takes precedence over its snapshot.
    records.sort_by_key(|(at, _, play)| (*at, play.kind == Kind::Snapshot));
    let mut bests = BTreeMap::<_, Best<'a>>::new();
    let mut ranks = BTreeMap::<_, bool>::new();
    let mut updates = Vec::new();
    for (at, day, play) in records {
        // Today's undated best cannot establish what an older attempt improved.
        // Observed changes to .ksc already have their own dated update records.
        let unanchored_ksm = play.source == Source::Ksm
            && play.kind == Kind::Attempt
            && play.previous_best.is_none()
            && ksm_saved.contains(play.chart.as_str());
        let mut new_rank = None;
        if !unanchored_ksm {
            if let Some((section, reached, prior)) = play.review_rank() {
                // A rank is reached once per chart even when the play options differ.
                let key = (play.source, play.chart.as_str());
                let previous = ranks.get(&key).copied();
                let already_reached = previous == Some(true) || prior == Some(true);
                if reached && !already_reached && (include_first || previous.or(prior).is_some()) {
                    new_rank = Some(section);
                }
                ranks.insert(key, already_reached || reached);
            }
        }
        if play.kind == Kind::Snapshot {
            continue;
        }
        let best = bests
            .entry((play.source, play.chart.as_str(), play.variant.as_str()))
            .or_default();
        let score = play.metric().filter(|value| value.is_finite());
        let lamp = play.lamp.as_ref();
        let misses = play.misses.filter(|value| *value >= 0);
        let first = include_first && !best.seen;
        let prior_score = play
            .previous_best
            .as_ref()
            .map_or(best.score, |prior| prior.score);
        let prior_lamp = play
            .previous_best
            .as_ref()
            .map_or(best.lamp, |prior| prior.lamp.as_ref());
        let score_first = if play.previous_best.is_some() {
            include_first && prior_score.is_none()
        } else {
            first
        };
        let lamp_first = if play.previous_best.is_some() {
            include_first && prior_lamp.is_none()
        } else {
            first
        };
        let score_update = score.and_then(|new| {
            (prior_score.is_some_and(|old| new > old) || score_first).then_some((prior_score, new))
        });
        let lamp_update = lamp.and_then(|new| {
            (prior_lamp.is_some_and(|old| new.rank > old.rank) || lamp_first)
                .then_some((prior_lamp, new))
        });
        let miss_update = misses.and_then(|new| {
            (best.misses.is_some_and(|old| new < old) || first).then_some((best.misses, new))
        });
        best.seen = true;
        if range.contains_day(at, day)
            && !unanchored_ksm
            && (score_update.is_some()
                || lamp_update.is_some()
                || miss_update.is_some()
                || new_rank.is_some())
        {
            updates.push(DailyUpdate {
                play,
                score: score_update,
                lamp: lamp_update,
                misses: miss_update,
                new_rank,
            });
        }
        if let Some(value) = score {
            best.score = Some(best.score.map_or(value, |old| old.max(value)));
        }
        if let Some(value) = lamp {
            if best.lamp.is_none_or(|old| value.rank > old.rank) {
                best.lamp = Some(value);
            }
        }
        if let Some(value) = misses {
            best.misses = Some(best.misses.map_or(value, |old| old.min(value)));
        }
    }
    updates
}

#[cfg(test)]
pub fn summarize(data: &[&Play], date: NaiveDate) -> Review {
    summarize_range(data, &ReviewRange::Date(date))
}

pub fn summarize_range(data: &[&Play], range: &ReviewRange) -> Review {
    let mut prior = BTreeMap::<_, (Option<f64>, Option<i32>)>::new();
    let mut current = BTreeMap::<_, (Option<f64>, Option<i32>)>::new();
    let mut known_charts = BTreeSet::new();
    let mut charts_played = BTreeSet::new();
    let mut improved_scores = BTreeSet::new();
    let mut improved_lamps = BTreeSet::new();
    let mut review = Review::default();
    let ksm_saved = ksm_saved_charts(data);
    for play in data {
        let Some((at, day)) = play
            .at
            .and_then(|at| japan_time(at).map(|time| (at, time.date_naive())))
        else {
            continue;
        };
        if !range.through_end(at, day) || play.kind == Kind::Snapshot {
            continue;
        }
        let chart = (play.source, play.chart.as_str());
        let records = if range.contains_day(at, day) {
            if play.source == Source::Ksm && play.kind == Kind::Attempt {
                let known = match &play.previous_best {
                    Some(best) => best.score.is_some() || best.lamp.is_some(),
                    None => ksm_saved.contains(play.chart.as_str()),
                };
                if known {
                    known_charts.insert(chart);
                }
            }
            if let Some(prior) = play
                .previous_best
                .as_ref()
                .filter(|_| play.source != Source::Ksm)
            {
                if play
                    .metric()
                    .zip(prior.score)
                    .is_some_and(|(new, old)| new > old)
                {
                    improved_scores.insert(chart);
                }
                if play
                    .lamp
                    .as_ref()
                    .zip(prior.lamp.as_ref())
                    .is_some_and(|(new, old)| new.rank > old.rank)
                {
                    improved_lamps.insert(chart);
                }
            }
            match play.kind {
                Kind::Attempt => {
                    review.attempts += 1;
                    if !play.is_course() {
                        charts_played.insert(chart);
                    }
                }
                Kind::Update => review.updates += 1,
                Kind::Snapshot => {}
            }
            &mut current
        } else if range.before_start(at, day) {
            if !play.is_course() {
                known_charts.insert(chart);
            }
            &mut prior
        } else {
            continue;
        };
        if play.source == Source::Ksm {
            continue;
        }
        let key = (chart, play.variant.as_str());
        let best = records.entry(key).or_default();
        if let Some(metric) = play.metric() {
            best.0 = Some(best.0.map_or(metric, |old| old.max(metric)));
        }
        best.1 = best.1.max(play.lamp.as_ref().map(|lamp| lamp.rank));
    }
    for (key, value) in current {
        if let Some(old) = prior.get(&key) {
            if matches!((old.0, value.0), (Some(a), Some(b)) if b > a) {
                improved_scores.insert(key.0);
            }
            if matches!((old.1, value.1), (Some(a), Some(b)) if b > a) {
                improved_lamps.insert(key.0);
            }
        }
    }
    let ksm: Vec<_> = data
        .iter()
        .copied()
        .filter(|play| play.source == Source::Ksm)
        .collect();
    for update in updates_for_range(&ksm, range, false) {
        let chart = (Source::Ksm, update.play.chart.as_str());
        if update.score.is_some() {
            improved_scores.insert(chart);
        }
        if update.lamp.is_some() {
            improved_lamps.insert(chart);
        }
    }
    review.new_charts = charts_played.difference(&known_charts).count();
    review.score_improvements = improved_scores.len();
    review.lamp_improvements = improved_lamps.len();
    review
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review_play(at: i64, score: i64, misses: i64, rank: i32, kind: Kind) -> Play {
        Play {
            previous_best: None,
            source: Source::Bmz,
            id: at.to_string(),
            chart: "chart".into(),
            title: "Chart".into(),
            artist: String::new(),
            mode: String::new(),
            level: String::new(),
            variant: String::new(),
            options: String::new(),
            misses: Some(misses),
            estimated_presses: None,
            estimated_seconds: None,
            total_notes: None,
            bmz_rule: None,
            bmz_input: None,
            at: Some(at),
            score: Some(score),
            exscore: None,
            max_score: Some(100),
            chart_score: None,
            accuracy: None,
            lamp: Some(Lamp {
                rank,
                name: rank.to_string(),
            }),
            kind,
        }
    }

    #[test]
    fn daily_updates_compare_each_play_to_earlier_records() {
        let midnight = 15 * 3600;
        let data = [
            review_play(midnight + 2, 80, 8, 2, Kind::Attempt),
            review_play(midnight - 1, 50, 20, 1, Kind::Attempt),
            review_play(midnight + 1, 70, 10, 2, Kind::Attempt),
            review_play(midnight, 100, 0, 9, Kind::Snapshot),
        ];
        let updates = daily_updates(
            &data.iter().collect::<Vec<_>>(),
            NaiveDate::from_ymd_opt(1970, 1, 2).unwrap(),
            false,
        );
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0].score, Some((Some(50.0), 70.0)));
        assert_eq!(updates[0].misses, Some((Some(20), 10)));
        assert_eq!(
            updates[0]
                .lamp
                .map(|(old, new)| (old.unwrap().rank, new.rank)),
            Some((1, 2))
        );
        assert_eq!(updates[1].score, Some((Some(70.0), 80.0)));
        assert_eq!(updates[1].misses, Some((Some(10), 8)));
        assert!(updates[1].lamp.is_none());
        let first = [&data[2]];
        let date = NaiveDate::from_ymd_opt(1970, 1, 2).unwrap();
        assert!(daily_updates(&first, date, false).is_empty());
        let included = daily_updates(&first, date, true);
        assert_eq!(included.len(), 1);
        assert_eq!(included[0].score, Some((None, 70.0)));
        assert_eq!(included[0].misses, Some((None, 10)));
        assert!(matches!(included[0].lamp, Some((None, _))));
    }

    #[test]
    fn new_aaa_reaches_the_exact_boundary_once_per_chart() {
        let midnight = 15 * 3600;
        let date = NaiveDate::from_ymd_opt(1970, 1, 2).unwrap();
        for source in [Source::Bmz, Source::Beatoraja] {
            let make_play = |at, score, variant: &str| Play {
                source,
                max_score: Some(180),
                variant: variant.into(),
                ..review_play(at, score, 0, 1, Kind::Attempt)
            };
            let below = make_play(midnight - 1, 159, "regular");
            let aaa = make_play(midnight, 160, "alternate");
            let repeat = make_play(midnight + 1, 180, "regular");
            let rank_updates = |data: &[&Play], include_first| {
                daily_updates(data, date, include_first)
                    .into_iter()
                    .filter(|update| ReviewSection::NewAaa.matches(update))
                    .map(|update| update.play.at.unwrap())
                    .collect::<Vec<_>>()
            };
            assert_eq!(rank_updates(&[&repeat, &below, &aaa], false), [midnight]);
            assert_eq!(rank_updates(&[&aaa, &repeat], true), [midnight]);
            assert!(rank_updates(&[&aaa, &repeat], false).is_empty());

            let snapshot = Play {
                kind: Kind::Snapshot,
                ..make_play(midnight - 1, 160, "regular")
            };
            assert!(rank_updates(&[&snapshot, &aaa], true).is_empty());
            let same_time = Play {
                at: aaa.at,
                ..snapshot
            };
            assert_eq!(rank_updates(&[&same_time, &aaa], true), [midnight]);
        }
    }

    #[test]
    fn new_s_uses_prior_score_or_mania_accuracy() {
        let midnight = 15 * 3600;
        let date = NaiveDate::from_ymd_opt(1970, 1, 2).unwrap();
        for source in [Source::Sdvx, Source::Ksm] {
            let previous_best = |score| {
                Some(PreviousBest {
                    score: Some(score),
                    lamp: None,
                })
            };
            let mut play = Play {
                source,
                previous_best: previous_best(9_899_999.0),
                ..review_play(midnight, 9_900_000, 0, 1, Kind::Update)
            };
            let updates = daily_updates(&[&play], date, false);
            assert!(ReviewSection::NewS.matches(&updates[0]));
            play.previous_best = previous_best(9_900_000.0);
            assert!(daily_updates(&[&play], date, true)
                .iter()
                .all(|update| !ReviewSection::NewS.matches(update)));
        }

        let mania = |at, accuracy, score| Play {
            source: Source::Osu,
            mode: "Mania 4K".into(),
            accuracy: Some(accuracy),
            lamp: None,
            misses: None,
            ..review_play(at, score, 0, 1, Kind::Attempt)
        };
        let below = mania(midnight - 1, 95.0, 950_000);
        let first_s = mania(midnight, 95.01, 900_000);
        let repeat = mania(midnight + 1, 100.0, 1_000_000);
        let standard = Play {
            chart: "standard".into(),
            mode: "Standard".into(),
            ..mania(midnight, 100.0, 1_000_000)
        };
        let updates = daily_updates(&[&below, &first_s, &repeat, &standard], date, true);
        let firsts = updates
            .iter()
            .filter(|update| ReviewSection::NewS.matches(update))
            .collect::<Vec<_>>();
        assert_eq!(firsts.len(), 1);
        assert!(std::ptr::eq(firsts[0].play, &first_s));
        assert!(!ReviewSection::Score.matches(firsts[0]));
    }

    #[test]
    fn review_sections_default_to_all_and_round_trip_an_empty_selection() {
        let mut config: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config.review_sections, BTreeSet::from(ReviewSection::ALL));
        config.review_sections.clear();
        let restored: Config =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert!(restored.review_sections.is_empty());
    }

    #[test]
    fn jst_review_counts_one_chart_across_variants() {
        let make_play = |at, variant: &str, score, kind| Play {
            previous_best: None,
            source: Source::Bmz,
            id: format!("{at}:{variant}"),
            chart: "chart".into(),
            title: "Chart".into(),
            artist: "Artist".into(),
            mode: "7K".into(),
            level: "12".into(),
            variant: variant.into(),
            options: String::new(),
            misses: None,
            estimated_presses: None,
            estimated_seconds: None,
            total_notes: None,
            bmz_rule: None,
            bmz_input: None,
            at: Some(at),
            score: Some(score),
            exscore: None,
            max_score: Some(100),
            chart_score: None,
            accuracy: None,
            lamp: None,
            kind,
        };
        let midnight = 15 * 3600;
        let data = [
            make_play(midnight - 1, "A", 50, Kind::Attempt),
            make_play(midnight - 1, "B", 60, Kind::Attempt),
            make_play(midnight, "A", 70, Kind::Attempt),
            make_play(midnight + 1, "B", 80, Kind::Attempt),
            make_play(midnight + 2, "A", 100, Kind::Snapshot),
        ];
        let review = summarize(
            &data.iter().collect::<Vec<_>>(),
            NaiveDate::from_ymd_opt(1970, 1, 2).unwrap(),
        );
        assert_eq!(review.attempts, 2);
        assert_eq!(review.new_charts, 0);
        assert_eq!(review.score_improvements, 1);

        let mut course = make_play(midnight + 3, "C", 75, Kind::Attempt);
        course.chart = course_chart_id(3, "course-hash");
        let review = summarize(&[&course], NaiveDate::from_ymd_opt(1970, 1, 2).unwrap());
        assert_eq!(review.attempts, 1);
        assert_eq!(review.new_charts, 0);

        // A session can cross midnight, and an exact 60-minute gap stays joined.
        let session_data = [
            make_play(midnight - 1800, "A", 50, Kind::Attempt),
            make_play(midnight + 1800, "A", 60, Kind::Attempt),
            make_play(midnight + 5401, "A", 70, Kind::Attempt),
            make_play(midnight + 84600, "A", 80, Kind::Attempt),
            make_play(midnight + 86401, "A", 90, Kind::Attempt),
            make_play(midnight + 9000, "A", 90, Kind::Snapshot),
        ];
        let refs = session_data.iter().collect::<Vec<_>>();
        let date = NaiveDate::from_ymd_opt(1970, 1, 2).unwrap();
        let sessions = suggest_sessions(&refs, date);
        assert_eq!(
            sessions,
            vec![
                ReviewRange::Timestamps {
                    start: -9 * 3600,
                    end: midnight + 1800
                },
                ReviewRange::Timestamps {
                    start: midnight,
                    end: midnight + 86401
                },
            ]
        );
        assert_eq!(summarize_range(&refs, &sessions[0]).attempts, 2);
        assert_eq!(updates_for_range(&refs, &sessions[1], false).len(), 4);
        assert!(!sessions[0].contains(midnight + 1801));
        assert!(sessions[0].contains(midnight - 1800));
        assert!(sessions[0].contains(midnight + 1800));
        assert_eq!(
            suggest_sessions(&refs, NaiveDate::from_ymd_opt(1970, 1, 1).unwrap()),
            vec![sessions[0].clone()]
        );
        assert_eq!(
            suggest_sessions(&refs, NaiveDate::from_ymd_opt(1970, 1, 3).unwrap()).len(),
            1
        );

        // Earlier plays on the starting day are included, but the prior day is not.
        let day_plus_data = [
            make_play(-9 * 3600 - 1, "A", 10, Kind::Attempt),
            make_play(-9 * 3600, "A", 20, Kind::Attempt),
            make_play(midnight - 1800, "A", 50, Kind::Attempt),
            make_play(midnight + 1800, "A", 60, Kind::Attempt),
        ];
        let day_plus_refs = day_plus_data.iter().collect::<Vec<_>>();
        let range = &suggest_sessions(&day_plus_refs, date)[0];
        assert!(!range.contains(-9 * 3600 - 1));
        assert!(range.contains(-9 * 3600));
        assert_eq!(summarize_range(&day_plus_refs, range).attempts, 3);
    }
}
