use super::{djmax, ksm_result, sdvx_capture};
use crate::model::{Chart, Kind, Play, Source};
use anyhow::Result;
use chrono::Utc;
use std::path::Path;

#[derive(Default)]
pub struct Tracker {
    absent_polls: u8,
    pub pending: Option<Play>,
    last_chart: Option<(String, String, String, Option<i64>)>,
    next_chart: Option<(String, String, String, Option<i64>)>,
}

impl Tracker {
    pub fn scan(&mut self, root: &Path, running: bool, charts: &[Chart]) -> Result<()> {
        if !running {
            self.absent_polls = 0;
            self.last_chart = None;
            self.next_chart = None;
        }
        if !running || root.as_os_str().is_empty() || self.pending.is_some() {
            return Ok(());
        }

        let at = Utc::now();
        let frame = std::env::temp_dir().join(format!(
            "rhythstats-ksm-{}-{}.png",
            std::process::id(),
            at.timestamp_micros()
        ));
        let result = (|| {
            for exe in [
                "ksm-enhanced-vertical.exe",
                "ksm-enhanced.exe",
                "kshootmania.exe",
                #[cfg(unix)]
                "ksm-enhanced-vertical",
                #[cfg(unix)]
                "ksm-enhanced",
                #[cfg(unix)]
                "kshootmania",
            ] {
                let exe = root.join(exe);
                if exe.is_file() && sdvx_capture::capture(&exe, &frame)? {
                    return djmax::recognize_text(&frame);
                }
            }
            Ok(None)
        })();
        if frame.is_file() {
            let _ = std::fs::remove_file(frame);
        }
        let Some(data) = result? else {
            // The game can stay on the same result while it is in the background.
            return Ok(());
        };
        if data["lines"]
            .as_array()
            .is_none_or(|lines| lines.is_empty())
        {
            return Ok(());
        }
        if let Some(result) = ksm_result::parse(&data) {
            self.absent_polls = 0;
            let play = to_play(result, charts, at.timestamp_micros());
            if self.new_result(&play.title, &play.mode, &play.level, play.score) {
                self.pending = Some(play);
            }
        } else if !ksm_result::is_result(&data) {
            self.next_chart = None;
            self.absent_polls = self.absent_polls.saturating_add(1);
            if self.absent_polls >= 2 {
                self.last_chart = None;
            }
        } else {
            self.next_chart = None;
        }
        Ok(())
    }

    fn new_result(&mut self, title: &str, mode: &str, level: &str, score: Option<i64>) -> bool {
        let chart = (normalized(title), mode.to_owned(), level.to_owned(), score);
        if let Some(last) = &self.last_chart {
            let same_chart = last.0 == chart.0
                && last.2 == chart.2
                && (last.1 == chart.1 || last.1.is_empty() || chart.1.is_empty());
            let different_score = last.3.zip(chart.3).is_some_and(|(a, b)| a != b);
            if (same_chart && !different_score) || last.2.is_empty() || chart.2.is_empty() {
                self.next_chart = None;
                return false;
            }
            // Two consistent readings distinguish a different chart or score
            // from a transient OCR error when the intermediate screen was missed.
            if self.next_chart.as_ref() != Some(&chart) {
                self.next_chart = Some(chart);
                return false;
            }
        }
        self.last_chart = Some(chart);
        self.next_chart = None;
        true
    }
}

fn normalized(text: &str) -> String {
    text.to_lowercase().split_whitespace().collect()
}

// Only correct a single OCR error in a reasonably long title.
fn one_edit_apart(left: &str, right: &str) -> bool {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    if left.len().min(right.len()) < 8 || left.len().abs_diff(right.len()) > 1 {
        return false;
    }
    let (mut i, mut j, mut edits) = (0, 0, 0);
    while i < left.len() && j < right.len() {
        if left[i] == right[j] {
            i += 1;
            j += 1;
        } else {
            edits += 1;
            if edits > 1 {
                return false;
            }
            if left.len() >= right.len() {
                i += 1;
            }
            if right.len() >= left.len() {
                j += 1;
            }
        }
    }
    edits + usize::from(i < left.len() || j < right.len()) == 1
}

pub(crate) fn match_chart<'a>(
    title: &str,
    alternate_title: Option<&str>,
    mode: &str,
    level: &str,
    charts: &'a [Chart],
) -> Option<&'a Chart> {
    let title = normalized(title);
    let alternate_title = alternate_title.map(normalized);
    let eligible = |chart: &&Chart| {
        chart.source == Source::Ksm
            && chart.table.is_empty()
            && chart.level == level
            && !chart
                .id
                .strip_prefix("ksm:file:")
                .is_some_and(|file| super::ksm::auxiliary_base(Path::new(file)).is_some())
            && (chart.mode.eq_ignore_ascii_case(mode) || (mode.is_empty() && !level.is_empty()))
    };
    let unique = |fuzzy: bool| {
        let mut candidates = charts.iter().filter(eligible).filter(|chart| {
            let candidate = normalized(&chart.title);
            let matches = |query: &str| {
                if fuzzy {
                    one_edit_apart(query, &candidate)
                } else {
                    query == candidate
                }
            };
            matches(&title) || alternate_title.as_deref().is_some_and(matches)
        });
        candidates
            .next()
            .filter(|first| candidates.all(|other| other.id == first.id))
    };
    // Ambiguous exact matches must not fall through to a fuzzy match.
    let has_exact = charts.iter().filter(eligible).any(|chart| {
        let candidate = normalized(&chart.title);
        candidate == title || alternate_title.as_ref() == Some(&candidate)
    });
    if has_exact {
        unique(false)
    } else {
        unique(true)
    }
}

fn to_play(result: ksm_result::ResultFrame, charts: &[Chart], micros: i64) -> Play {
    let title_key = normalized(&result.title);
    let chart = match_chart(
        &result.title,
        result.native_title.as_deref(),
        &result.mode,
        &result.level,
        charts,
    );
    Play {
        previous_best: None,
        source: Source::Ksm,
        id: format!("ksm-live:{micros}"),
        chart: chart.map_or_else(
            || format!("ksm:result:{title_key}:{}:{}", result.mode, result.level),
            |chart| chart.id.clone(),
        ),
        title: chart.map_or(result.title, |chart| chart.title.clone()),
        artist: chart
            .filter(|c| !c.artist.is_empty())
            .map_or(result.artist, |c| c.artist.clone()),
        mode: chart.map_or(result.mode, |c| c.mode.clone()),
        level: result.level,
        variant: String::new(),
        options: String::new(),
        at: Some(micros.div_euclid(1_000_000)),
        score: Some(result.score),
        max_score: Some(10_000_000),
        accuracy: Some(result.score as f64 / 100_000.0),
        lamp: result.lamp,
        misses: result.misses,
        total_notes: result.total_notes,
        exscore: None,
        chart_score: None,
        estimated_presses: None,
        estimated_seconds: None,
        bmz_rule: None,
        bmz_input: None,
        kind: Kind::Attempt,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(id: &str, title: &str) -> Chart {
        Chart {
            source: Source::Ksm,
            id: id.into(),
            title: title.into(),
            artist: String::new(),
            mode: "infinite".into(),
            level: "18".into(),
            table: String::new(),
            symbol: String::new(),
        }
    }

    #[test]
    fn corrects_unambiguous_ocr_title_but_not_a_different_arrangement() {
        let charts = [
            chart("original", "Ethereal Ray[IDMSP]"),
            chart("modern", "Ethereal Ray[modern]"),
        ];
        assert_eq!(
            match_chart("Ethereal RayCIDMSP]", None, "infinite", "18", &charts)
                .map(|c| c.id.as_str()),
            Some("original")
        );
        assert_eq!(
            match_chart("Ethereal Ray[modern]", None, "infinite", "18", &charts)
                .map(|c| c.id.as_str()),
            Some("modern")
        );
    }

    #[test]
    fn fuzzy_matching_requires_a_unique_eligible_chart() {
        let charts = [chart("one", "Long title A"), chart("two", "Long title B")];
        assert!(match_chart("Long title C", None, "infinite", "18", &charts).is_none());
        assert_eq!(
            match_chart("Long title A", None, "infinite", "18", &charts).map(|c| c.id.as_str()),
            Some("one")
        );
        assert!(match_chart("Long title C", None, "infinite", "19", &charts).is_none());
        assert!(match_chart("Long title C", None, "exhaust", "18", &charts).is_none());
        assert_eq!(
            match_chart("unrelated", Some("Long title A"), "infinite", "18", &charts)
                .map(|c| c.id.as_str()),
            Some("one")
        );
    }

    #[test]
    fn records_result_with_unreadable_badge_against_the_playable_chart() -> Result<()> {
        let result = ksm_result::ResultFrame {
            title: "Musical chairs in the train".into(),
            native_title: None,
            artist: "BenzeneDog".into(),
            mode: String::new(),
            level: "18".into(),
            score: 9_160_694,
            lamp: None,
            misses: None,
            total_notes: None,
        };
        let chart = Chart {
            source: Source::Ksm,
            id: "ksm:online:chart".into(),
            title: result.title.clone(),
            artist: result.artist.clone(),
            mode: "infinite".into(),
            level: "18".into(),
            table: String::new(),
            symbol: String::new(),
        };
        let auxiliary = Chart {
            id: "ksm:file:4_IN_additional.ksc".into(),
            ..chart.clone()
        };
        let play = to_play(result, &[auxiliary, chart.clone()], 1_000_000);
        let mut store = crate::store::Store::open(Path::new(":memory:"))?;
        assert!(store.record_attempt("ksm", &play)?);
        assert!(!store.record_attempt("ksm", &play)?);
        let (saved, _) = store.load("ksm")?;
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].chart, chart.id);
        assert_eq!(saved[0].mode, "infinite");
        assert_eq!(saved[0].score, Some(9_160_694));
        assert_eq!(saved[0].kind, Kind::Attempt);
        Ok(())
    }

    #[test]
    fn requires_stable_new_chart_when_intermediate_screen_was_missed() {
        let mut tracker = Tracker::default();
        assert!(tracker.new_result("One", "infinite", "19", Some(100)));
        assert!(!tracker.new_result("One", "infinite", "19", Some(100)));
        assert!(!tracker.new_result("Two", "infinite", "19", Some(100)));
        assert!(tracker.new_result("Two", "infinite", "19", Some(100)));
        assert!(!tracker.new_result("Two", "infinite", "19", Some(100)));
    }

    #[test]
    fn accepts_stable_changed_score_on_same_chart() {
        let mut tracker = Tracker::default();
        assert!(tracker.new_result("One", "infinite", "19", Some(100)));
        assert!(!tracker.new_result("One", "infinite", "19", Some(200)));
        assert!(!tracker.new_result("One", "infinite", "19", Some(100)));
        assert!(!tracker.new_result("One", "infinite", "19", Some(200)));
        assert!(tracker.new_result("One", "infinite", "19", Some(200)));
        assert!(!tracker.new_result("One", "infinite", "19", Some(200)));
    }

    #[test]
    fn changing_ocr_reading_does_not_duplicate_the_result() {
        let charts = [chart("original", "Ethereal Ray[IDMSP]")];
        let mut tracker = Tracker::default();
        let frame = |title: &str| ksm_result::ResultFrame {
            title: title.into(),
            native_title: None,
            artist: String::new(),
            mode: "infinite".into(),
            level: "18".into(),
            score: 1,
            lamp: None,
            misses: None,
            total_notes: None,
        };
        let first = to_play(frame("Ethereal RayCIDMSP]"), &charts, 1);
        let next = to_play(frame("Ethereal Ray[IDMSP]"), &charts, 2);
        assert!(tracker.new_result(&first.title, &first.mode, &first.level, first.score));
        assert!(!tracker.new_result(&next.title, &next.mode, &next.level, next.score));
        assert!(!tracker.new_result(&next.title, &next.mode, &next.level, next.score));
    }
}
