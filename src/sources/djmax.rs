//! Local-only DJMAX result recognition. Windows' built-in OCR runs in a child
//! PowerShell process; it never uploads the captured image.
use crate::model::{Import, Kind, Lamp, Play, Source};
use crate::process::CommandTimeout;
use anyhow::{Context, Result};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(windows)]
const OCR: &str = include_str!("djmax/ocr.ps1");

#[derive(Default)]
pub struct Tracker {
    seen_files: HashSet<PathBuf>,
    cursor: usize,
    pending_records: Vec<Play>,
    in_result: bool,
    absent_polls: u8,
    sequence: u64,
    warned: bool,
}

impl Tracker {
    pub(crate) fn acknowledge(&mut self) {
        self.pending_records.clear();
    }

    pub fn scan(&mut self, game_dir: &Path, screenshots: &Path, running: bool) -> Result<Import> {
        if !self.pending_records.is_empty() {
            return Ok(Import {
                plays: self.pending_records.clone(),
                ..Import::default()
            });
        }
        let mut output = Import::default();
        if running {
            match recognize(None, &game_dir.join("DJMAX RESPECT V.exe")) {
                Ok(Some(data)) => {
                    if let Some(mut play) = parse(&data) {
                        self.absent_polls = 0;
                        if !self.in_result {
                            self.sequence += 1;
                            let now = now();
                            play.id = format!("live-{now}-{}", self.sequence);
                            play.at = Some(now);
                            output.plays.push(play);
                            self.in_result = true;
                        }
                    } else {
                        self.absent_polls = self.absent_polls.saturating_add(1);
                        if self.absent_polls >= 2 {
                            self.in_result = false;
                        }
                    }
                }
                // No capture means the game is not foreground; keep the previous
                // result state so alt-tabbing does not duplicate an attempt.
                Ok(None) => {}
                Err(e) => self.notice(&mut output, &e),
            }
        } else {
            self.in_result = false;
            self.absent_polls = 0;
        }
        // One old screenshot per poll limits disk and OCR work during gameplay.
        if let Ok(entries) = std::fs::read_dir(screenshots) {
            let mut files: Vec<_> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|s| s.to_str())
                        .map(|s| matches!(s.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png"))
                        .unwrap_or(false)
                        && !self.seen_files.contains(p)
                })
                .collect();
            files.sort();
            if !files.is_empty() {
                let path = files[self.cursor % files.len()].clone();
                self.cursor = self.cursor.wrapping_add(1);
                match recognize(Some(&path), &game_dir.join("DJMAX RESPECT V.exe")) {
                    Ok(Some(data)) => {
                        self.seen_files.insert(path.clone());
                        if let Some(mut play) = parse(&data) {
                            play.id = format!(
                                "screenshot-{:016x}",
                                hash(&path.to_string_lossy().to_lowercase())
                            );
                            play.at = std::fs::metadata(&path)
                                .and_then(|m| m.modified())
                                .ok()
                                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64);
                            output.plays.push(play);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => self.notice(&mut output, &e),
                }
            }
        }
        self.pending_records.clone_from(&output.plays);
        Ok(output)
    }

    fn notice(&mut self, output: &mut Import, e: &anyhow::Error) {
        if !self.warned {
            output.notices.push(format!("DJMAX OCR unavailable: {e:#}"));
            self.warned = true;
        }
    }

}

// Keep both raw observations in SQLite. Pair live and screenshot results only
// when producing a history snapshot, so matching survives restarts and never
// permanently discards an ambiguous observation.
pub(crate) fn deduplicate_observations(plays: &mut Vec<Play>) {
    let key = |play: &Play| {
        (play.chart.clone(), play.score, play.accuracy.map(f64::to_bits))
    };
    let mut live = BTreeMap::<_, BTreeSet<(i64, usize)>>::new();
    let mut screenshots = Vec::new();
    for (index, play) in plays.iter().enumerate() {
        if play.source != Source::Djmax || play.kind != Kind::Attempt {
            continue;
        }
        let Some(at) = play.at else { continue };
        if play.id.starts_with("live-") {
            live.entry(key(play)).or_default().insert((at, index));
        } else if play.id.starts_with("screenshot-") {
            screenshots.push((at, index));
        }
    }
    screenshots.sort_by(|(a, i), (b, j)| a.cmp(b).then_with(|| plays[*i].id.cmp(&plays[*j].id)));
    let mut duplicates = HashSet::new();
    for (at, index) in screenshots {
        let Some(choices) = live.get_mut(&key(&plays[index])) else { continue };
        let nearest = choices
            .range((at.saturating_sub(30), 0)..=(at.saturating_add(30), usize::MAX))
            .min_by_key(|(time, i)| (time.abs_diff(at), plays[*i].id.as_str()))
            .copied();
        if let Some(entry) = nearest {
            choices.remove(&entry);
            duplicates.insert(index);
        }
    }
    let mut index = 0;
    plays.retain(|_| {
        let keep = !duplicates.contains(&index);
        index += 1;
        keep
    });
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

#[cfg(windows)]
fn recognize(file: Option<&Path>, exe: &Path) -> Result<Option<Value>> {
    run_ocr(file, exe, false)
}

#[cfg(windows)]
pub(super) fn recognize_text(file: &Path) -> Result<Option<Value>> {
    run_ocr(Some(file), Path::new(""), true)
}

#[cfg(windows)]
fn run_ocr(file: Option<&Path>, exe: &Path, text_only: bool) -> Result<Option<Value>> {
    use std::os::windows::process::CommandExt;
    let output = Command::new("powershell.exe")
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", OCR])
        .env(
            "DJMAX_OCR_FILE",
            file.map(|p| p.as_os_str()).unwrap_or_default(),
        )
        .env("DJMAX_EXE", exe)
        .env(
            "RHYTHSTATS_OCR_TEXT_ONLY",
            if text_only { "1" } else { "0" },
        )
        .creation_flags(0x08000000)
        .output_with_timeout(std::time::Duration::from_secs(15))
        .context("starting Windows OCR")?;
    if !output.status.success() {
        anyhow::bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    if output.stdout.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    Ok(Some(
        serde_json::from_slice(&output.stdout).context("reading Windows OCR result")?,
    ))
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
include!("djmax/ocr_unix.rs");
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn recognize(_: Option<&Path>, _: &Path) -> Result<Option<Value>> {
    Ok(None)
}
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub(super) fn recognize_text(_: &Path) -> Result<Option<Value>> {
    Ok(None)
}

fn judgement_count(text: &str) -> Option<i64> {
    text.replace([',', ' '], "")
        .parse::<i64>()
        .ok()
        .filter(|n| (0..=100_000).contains(n))
}

fn count_at(items: &[(&str, f64, f64)], row_y: f64, tolerance: f64) -> Option<i64> {
    items
        .iter()
        .filter_map(|(text, x, y)| {
            let distance = (y - row_y).abs();
            if distance > tolerance || !(0.02..0.27).contains(x) {
                return None;
            }
            let upper = text.to_ascii_uppercase();
            let value = if let Some((_, count)) = upper.split_once("BREAK") {
                count
            } else if upper.starts_with("MAX") {
                upper.split_once('%')?.1
            } else if *x >= 0.12 {
                text
            } else {
                return None;
            };
            Some((distance, judgement_count(value)?))
        })
        .min_by(|(a, _), (b, _)| a.total_cmp(b))
        .map(|(_, count)| count)
}

fn total_judgements(items: &[(&str, f64, f64)], break_y: f64, misses: i64) -> Option<i64> {
    let start = items.iter().find_map(|(text, x, y)| {
        let text = text.replace(' ', "").to_ascii_uppercase();
        ((0.02..0.24).contains(x) && (0.25..0.29).contains(y) && text.starts_with("MAX100%"))
            .then_some(*y)
    })?;
    // The eleven MAX rows (100%, 90%, ... 10%, 1%) precede BREAK.
    let step = (break_y - start) / 11.0;
    (0..11)
        .try_fold(misses, |total, row| {
            count_at(items, start + f64::from(row) * step, step * 0.44).map(|count| total + count)
        })
        .filter(|total| *total > 0)
}

fn parse(data: &Value) -> Option<Play> {
    let lines = data.get("lines")?.as_array()?;
    let items: Vec<_> = lines
        .iter()
        .filter_map(|v| {
            Some((
                v.get("text")?.as_str()?.trim(),
                v.get("x")?.as_f64()?,
                v.get("y")?.as_f64()?,
            ))
        })
        .collect();
    let find = |x1: f64, x2: f64, y1: f64, y2: f64| {
        items
            .iter()
            .find(|(_, x, y)| *x >= x1 && *x < x2 && *y >= y1 && *y < y2)
            .map(|(s, _, _)| *s)
    };
    // Independent fixed-position anchors guard against importing song menus.
    let has = |needle: &str, x1: f64, x2: f64, y1: f64, y2: f64| {
        items.iter().any(|(s, x, y)| {
            *x >= x1
                && *x < x2
                && *y >= y1
                && *y < y2
                && s.to_ascii_uppercase().replace(' ', "").contains(needle)
        })
    };
    if !has("JUDGEMENT", 0.02, 0.24, 0.18, 0.26) {
        return None;
    }
    let break_y = items.iter().find_map(|(text, x, y)| {
        ((0.02..0.24).contains(x)
            && (0.54..0.60).contains(y)
            && text.to_ascii_uppercase().replace(' ', "").contains("BREAK"))
        .then_some(*y)
    })?;
    let title = find(0.39, 0.72, 0.01, 0.043)?.to_owned();
    let artist = find(0.39, 0.72, 0.043, 0.071).unwrap_or("").to_owned();
    let accuracy = find(0.43, 0.56, 0.55, 0.59)
        .and_then(|s| s.replace([' ', '%'], "").parse::<f64>().ok())
        .filter(|n| (0.0..=100.0).contains(n));
    let score = find(0.38, 0.62, 0.65, 0.74).and_then(|s| {
        let digits: String = s
            .chars()
            .filter_map(|c| match c {
                '0'..='9' => Some(c),
                'O' | 'o' => Some('0'),
                'I' | 'l' => Some('1'),
                ',' | ' ' => None,
                _ => Some('?'),
            })
            .collect();
        digits
            .parse::<i64>()
            .ok()
            .filter(|n| (0..=1_000_000).contains(n))
    });
    if score.is_none() && accuracy.is_none() {
        return None;
    }
    // The small "MAX COMBO" heading is present even on ordinary results, so
    // it is never used as a lamp. Exact score plus exact rate supports Perfect;
    // a recognized zero break needs an independently recognized record banner.
    let failed = items.iter().any(|(s, x, y)| {
        *x > 0.3 && *x < 0.7 && *y > 0.2 && *y < 0.8 && s.trim().eq_ignore_ascii_case("FAILED")
    });
    let zero_break = items
        .iter()
        .any(|(s, x, y)| *x > 0.57 && *x < 0.62 && *y > 0.14 && *y < 0.20 && s.trim() == "0");
    let record = has("NEWRECORD", 0.38, 0.62, 0.77, 0.84);
    let lamp = if failed {
        Some(Lamp {
            rank: 0,
            name: "FAILED".into(),
        })
    } else if score == Some(1_000_000) && accuracy == Some(100.0) {
        Some(Lamp {
            rank: 3,
            name: "PERFECT PLAY".into(),
        })
    } else if zero_break && record {
        Some(Lamp {
            rank: 2,
            name: "MAX COMBO".into(),
        })
    } else if record {
        Some(Lamp {
            rank: 1,
            name: "CLEAR".into(),
        })
    } else {
        None
    };
    let mode = data
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let variant = data
        .get("difficulty")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let level = data
        .get("level")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0 && *n <= 15)
        .map(|n| n.to_string())
        .unwrap_or_default();
    let chart = format!(
        "djmax-{:016x}",
        hash(&format!(
            "{}\0{}\0{}\0{}",
            title.to_lowercase(),
            artist.to_lowercase(),
            mode,
            variant
        ))
    );
    let misses = count_at(&items, break_y, 0.0125)
        .or_else(|| lamp.as_ref().filter(|lamp| lamp.rank >= 2).map(|_| 0));
    let total_notes = misses
        .filter(|_| !failed)
        .and_then(|count| total_judgements(&items, break_y, count));
    Some(Play {
        previous_best: None,
        source: Source::Djmax,
        id: String::new(),
        chart,
        title,
        artist,
        mode,
        level,
        variant,
        at: None,
        score,
        exscore: None,
        max_score: Some(1_000_000),
        chart_score: None,
        accuracy,
        lamp,
        kind: Kind::Attempt,
        misses,
        estimated_presses: None,
        estimated_seconds: None,
        total_notes,
        options: String::new(),
        bmz_rule: None,
        bmz_input: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        json!({"mode":"4B","difficulty":"SC","level":1,"lines":[
            {"text":"You & Me","x":0.405,"y":0.019},
            {"text":"NieN","x":0.405,"y":0.047},
            {"text":"JUDGEMENT DETAILS","x":0.052,"y":0.223},
            {"text":"BREAK","x":0.052,"y":0.572},
            {"text":"100.00 %","x":0.467,"y":0.565},
            {"text":"IOOOOOO","x":0.4,"y":0.665}
        ]})
    }

    #[test]
    fn pending_records_are_retried_until_acknowledged() {
        let play = parse(&fixture()).unwrap();
        let mut tracker = Tracker {
            pending_records: vec![play.clone()],
            ..Tracker::default()
        };
        let result = tracker.scan(Path::new(""), Path::new(""), false).unwrap();
        assert_eq!(result.plays[0].id, play.id);
        assert_eq!(tracker.pending_records.len(), 1);
        tracker.acknowledge();
        assert!(tracker.pending_records.is_empty());
    }

    #[test]
    fn recognizes_result_and_rejects_missing_anchor() {
        let data = fixture();
        let play = parse(&data).unwrap();
        assert_eq!(
            (
                play.mode.as_str(),
                play.variant.as_str(),
                play.level.as_str()
            ),
            ("4B", "SC", "1")
        );
        assert_eq!(play.score, Some(1_000_000));
        assert_eq!(play.accuracy, Some(100.0));
        assert_eq!(play.misses, Some(0));
        assert_eq!(play.lamp.unwrap().name, "PERFECT PLAY");
        let mut not_result = data;
        not_result["lines"][2]["text"] = json!("menu");
        assert!(parse(&not_result).is_none());
    }

    #[test]
    fn ordinary_max_combo_heading_is_not_a_lamp() {
        let mut data = fixture();
        data["lines"][4]["text"] = json!("95.00 %");
        data["lines"][5]["text"] = json!("950000");
        data["lines"]
            .as_array_mut()
            .unwrap()
            .push(json!({"text":"MAX COMBO", "x":0.58, "y":0.53}));
        assert!(parse(&data).unwrap().lamp.is_none());
        assert_eq!(parse(&data).unwrap().misses, None);
        data["lines"][3]["text"] = json!("BREAK 17");
        assert_eq!(parse(&data).unwrap().misses, Some(17));
        data["lines"]
            .as_array_mut()
            .unwrap()
            .push(json!({"text":"0", "x":0.595, "y":0.165}));
        data["lines"]
            .as_array_mut()
            .unwrap()
            .push(json!({"text":"NEW RECORD", "x":0.45, "y":0.8}));
        assert_eq!(parse(&data).unwrap().lamp.unwrap().name, "MAX COMBO");
    }

    #[test]
    fn counts_all_judgement_rows_for_miss_percentage() {
        let mut data = fixture();
        data["lines"][3]["text"] = json!("BREAK 20");
        data["lines"][4]["text"] = json!("95.00 %");
        data["lines"][5]["text"] = json!("950000");
        let lines = data["lines"].as_array_mut().unwrap();
        lines.push(json!({"text":"MAX 100 %", "x":0.05, "y":0.27}));
        for row in 0..11 {
            let count = if row == 0 { "980" } else { "0" };
            lines.push(
                json!({"text":count, "x":0.2, "y":0.27 + (0.572 - 0.27) * f64::from(row) / 11.0}),
            );
        }
        let play = parse(&data).unwrap();
        assert_eq!(play.total_notes, Some(1000));
        assert_eq!(play.miss_percentage(), Some(2.0));
        data["lines"].as_array_mut().unwrap().pop();
        assert_eq!(parse(&data).unwrap().miss_percentage(), None);
    }

    #[test]
    fn cross_source_duplicate_does_not_suppress_repeat_plays() {
        let play = parse(&fixture()).unwrap();
        let observation = |id: &str, at| Play {
            id: id.into(),
            at: Some(at),
            ..play.clone()
        };
        let raw = vec![
            observation("live-1", 1000),
            observation("live-2", 1005),
            observation("screenshot-1", 1001),
            observation("screenshot-2", 1006),
            observation("screenshot-3", 1007),
            observation("screenshot-4", 1100),
        ];
        let mut history = raw.clone();
        deduplicate_observations(&mut history);
        assert_eq!(history.len(), 4);
        assert!(history.iter().any(|p| p.id == "screenshot-3"));
        assert!(history.iter().any(|p| p.id == "screenshot-4"));
        // Rebuilding from the same persisted observations is deterministic.
        let mut rebuilt = raw;
        rebuilt.reverse();
        deduplicate_observations(&mut rebuilt);
        let ids = |plays: &[Play]| plays.iter().map(|p| p.id.clone()).collect::<BTreeSet<_>>();
        assert_eq!(ids(&history), ids(&rebuilt));
    }
}
