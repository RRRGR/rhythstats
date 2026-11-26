use super::{djmax, ksm_result, sdvx_capture};
use crate::model::{Chart, Kind, Play, Source};
use anyhow::Result;
use chrono::Utc;
use std::path::Path;

#[derive(Default)]
pub struct Tracker {
    in_result: bool,
    absent_polls: u8,
    pub pending: Option<Play>,
}

impl Tracker {
    pub fn scan(&mut self, root: &Path, running: bool, charts: &[Chart]) -> Result<()> {
        if !running {
            self.in_result = false;
            self.absent_polls = 0;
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
        if let Some(result) = ksm_result::parse(&data) {
            self.absent_polls = 0;
            if !self.in_result {
                self.in_result = true;
                self.pending = Some(to_play(result, charts, at.timestamp_micros()));
            }
        } else if !ksm_result::is_result(&data) {
            self.absent_polls = self.absent_polls.saturating_add(1);
            if self.absent_polls >= 2 {
                self.in_result = false;
            }
        }
        Ok(())
    }
}

fn normalized(text: &str) -> String {
    text.to_lowercase().split_whitespace().collect()
}

fn to_play(result: ksm_result::ResultFrame, charts: &[Chart], micros: i64) -> Play {
    let title_key = normalized(&result.title);
    let matches = |chart: &&Chart| {
        chart.source == Source::Ksm
            && normalized(&chart.title) == title_key
            && chart.mode.eq_ignore_ascii_case(&result.mode)
            && chart.level == result.level
            && chart.table.is_empty()
    };
    let mut candidates = charts.iter().filter(matches);
    let chart = candidates
        .next()
        .filter(|first| candidates.all(|other| other.id == first.id));
    Play {
        source: Source::Ksm,
        id: format!("ksm-live:{micros}"),
        chart: chart.map_or_else(
            || format!("ksm:result:{title_key}:{}:{}", result.mode, result.level),
            |chart| chart.id.clone(),
        ),
        title: chart.map_or(result.title, |chart| chart.title.clone()),
        artist: result.artist,
        mode: result.mode,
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
