use super::{djmax, ksm_result, sdvx_capture};
use crate::model::{Chart, Kind, Play, Source};
use anyhow::Result;
use chrono::Utc;
use std::path::Path;

#[derive(Default)]
pub struct Tracker {
    absent_polls: u8,
    pub pending: Option<Play>,
    last_chart: Option<(String, String, String)>,
    next_chart: Option<(String, String, String)>,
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
            if self.new_result(&result) {
                self.pending = Some(to_play(result, charts, at.timestamp_micros()));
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

    fn new_result(&mut self, result: &ksm_result::ResultFrame) -> bool {
        let chart = (
            normalized(&result.title),
            result.mode.clone(),
            result.level.clone(),
        );
        if let Some(last) = &self.last_chart {
            let same_chart = last.0 == chart.0
                && last.2 == chart.2
                && (last.1 == chart.1 || last.1.is_empty() || chart.1.is_empty());
            if same_chart || last.2.is_empty() || chart.2.is_empty() {
                self.next_chart = None;
                return false;
            }
            // Two consistent readings distinguish a different chart from a transient OCR error.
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

fn to_play(result: ksm_result::ResultFrame, charts: &[Chart], micros: i64) -> Play {
    let title_key = normalized(&result.title);
    let native_key = result.native_title.as_deref().map(normalized);
    let matches = |chart: &&Chart| {
        chart.source == Source::Ksm
            && chart.table.is_empty()
            && chart.level == result.level
            && !chart
                .id
                .strip_prefix("ksm:file:")
                .is_some_and(|file| super::ksm::auxiliary_base(Path::new(file)).is_some())
            && (chart.mode.eq_ignore_ascii_case(&result.mode)
                || (result.mode.is_empty() && !result.level.is_empty()))
            && {
                let title = normalized(&chart.title);
                title == title_key || native_key.as_ref() == Some(&title)
            }
    };
    let mut candidates = charts.iter().filter(matches);
    let chart = candidates
        .next()
        .filter(|first| candidates.all(|other| other.id == first.id));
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
        let mut frame = ksm_result::ResultFrame {
            title: "One".into(),
            native_title: None,
            artist: String::new(),
            mode: "infinite".into(),
            level: "19".into(),
            score: 1,
            lamp: None,
            misses: None,
            total_notes: None,
        };
        assert!(tracker.new_result(&frame));
        assert!(!tracker.new_result(&frame));
        frame.title = "Two".into();
        assert!(!tracker.new_result(&frame));
        assert!(tracker.new_result(&frame));
        assert!(!tracker.new_result(&frame));
    }
}
