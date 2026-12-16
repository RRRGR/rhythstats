//! Reports derived from sdvx_helper's personal result records.
use crate::model::{japan_time, Kind, Lamp, Play, Source};
use anyhow::Result;
use std::{collections::BTreeMap, fs, path::Path, sync::OnceLock};

#[derive(Clone, Debug)]
pub struct Best {
    pub title: String,
    pub difficulty: String,
    pub level: Option<i64>,
    pub score: Option<i64>,
    pub exscore: Option<i64>,
    pub lamp: Option<Lamp>,
    pub last_played: Option<i64>,
    pub vf: i64,
    pub grade: &'static str,
}

pub fn grade(score: i64) -> &'static str {
    match score {
        9_900_000.. => "S",
        9_800_000.. => "AAA+",
        9_700_000.. => "AAA",
        9_500_000.. => "AA+",
        9_200_000.. => "AA",
        8_900_000.. => "A+",
        8_600_000.. => "A",
        8_000_000.. => "B",
        7_000_000.. => "C",
        _ => "D",
    }
}

pub fn volforce(level: i64, score: i64, lamp: i32) -> i64 {
    let grade_coef = match grade(score) {
        "S" => 1.05,
        "AAA+" => 1.02,
        "AAA" => 1.00,
        "AA+" => 0.97,
        "AA" => 0.94,
        "A+" => 0.91,
        "A" => 0.88,
        "B" => 0.85,
        "C" => 0.82,
        _ => 0.80,
    };
    let lamp_coef = match lamp {
        6 => 1.10,
        5 => 1.05,
        4 => 1.04,
        3 => 1.02,
        2 => 1.00,
        1 => 0.50,
        _ => 0.0,
    };
    if level <= 0 || score <= 0 {
        return 0;
    }
    (level as f64 * score as f64 * grade_coef * lamp_coef * 20.0 / 10_000_000.0) as i64
}

pub fn bests(plays: &[Play]) -> Vec<Best> {
    bests_with_levels(
        plays.iter().filter(|p| p.source == Source::Sdvx).map(|play| {
            (play, play.level.parse::<i64>().ok().filter(|v| *v > 0))
        }),
    )
}

fn bests_with_levels<'a>(plays: impl Iterator<Item = (&'a Play, Option<i64>)>) -> Vec<Best> {
    let mut charts = BTreeMap::<&str, Best>::new();
    for (play, level) in plays {
        let best = charts.entry(&play.chart).or_insert_with(|| Best {
            title: play.title.clone(),
            difficulty: play.mode.clone(),
            level: None,
            score: None,
            exscore: None,
            lamp: None,
            last_played: None,
            vf: 0,
            grade: "D",
        });
        if best.level.is_none() {
            best.level = level;
        }
        best.score = best.score.max(play.score);
        best.exscore = best.exscore.max(play.exscore);
        if play
            .lamp
            .as_ref()
            .is_some_and(|v| best.lamp.as_ref().is_none_or(|old| v.rank > old.rank))
        {
            best.lamp = play.lamp.clone();
        }
        if play.kind == Kind::Attempt {
            best.last_played = best.last_played.max(play.at);
        }
    }
    let mut values: Vec<_> = charts.into_values().collect();
    for best in &mut values {
        best.grade = grade(best.score.unwrap_or(0));
        best.vf = volforce(
            best.level.unwrap_or(0),
            best.score.unwrap_or(0),
            best.lamp.as_ref().map_or(0, |l| l.rank),
        );
    }
    values.sort_by(|a, b| {
        b.vf.cmp(&a.vf)
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.difficulty.cmp(&b.difficulty))
    });
    values
}

pub fn ranking(plays: &[Play]) -> Vec<Best> {
    static MASTER: OnceLock<BTreeMap<String, Vec<serde_json::Value>>> = OnceLock::new();
    let master = MASTER.get_or_init(|| {
        serde_json::from_str(include_str!("../data/sdvx/master.json")).expect("bundled SDVX master")
    });
    let valid = plays.iter().filter_map(|play| {
            if play.source != Source::Sdvx {
                return None;
            }
            let index = match play.mode.as_str() {
                "NOV" => 0,
                "ADV" => 1,
                "EXH" => 2,
                "APPEND" | "MXM" => 3,
                _ => return None,
            };
            let recorded = play.level.parse::<i64>().ok().filter(|v| *v > 0);
            if play.title == "Everlasting Message" && index == 3 && recorded == Some(20) {
                return None;
            }
            let level = master.get(&play.title)?.get(index)?;
            let master_level = level
                .as_i64()
                .or_else(|| level.as_str().and_then(|s| s.parse().ok()))
                .filter(|v| *v > 0)?;
            if recorded.is_some_and(|v| v != master_level)
                && !(play.title == "Everlasting Message" && index == 3 && recorded == Some(19))
            {
                return None;
            }
            Some((play, recorded.or(Some(master_level))))
        });
    bests_with_levels(valid).into_iter().take(50).collect()
}

pub fn total_vf(ranking: &[Best]) -> i64 {
    ranking.iter().map(|b| b.vf).sum()
}

fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

fn csv_row(fields: &[String]) -> String {
    format!(
        "{}\r\n",
        fields
            .iter()
            .map(|f| csv_field(f))
            .collect::<Vec<_>>()
            .join(",")
    )
}

/// Write the two CSV files generated by sdvx_helper into the chosen directory.
pub fn export(outdir: &Path, plays: &[Play]) -> Result<()> {
    fs::create_dir_all(outdir)?;
    let mut score =
        String::from("\u{feff}LV,Title,Difficulty,Lamp,Score,EXScore,Grade,VF,Last Played\r\n");
    for b in bests(plays) {
        score.push_str(&csv_row(&[
            b.level.map_or_else(String::new, |v| v.to_string()),
            b.title,
            b.difficulty,
            b.lamp.map_or_else(String::new, |l| l.name),
            b.score.map_or_else(String::new, |v| v.to_string()),
            b.exscore.map_or_else(String::new, |v| v.to_string()),
            b.grade.into(),
            b.vf.to_string(),
            b.last_played
                .and_then(japan_time)
                .map_or_else(String::new, |v| v.format("%Y-%m-%d %H:%M").to_string()),
        ]));
    }
    let mut days = BTreeMap::<String, usize>::new();
    for play in plays
        .iter()
        .filter(|p| p.source == Source::Sdvx && p.kind == Kind::Attempt)
    {
        if let Some(day) = play.at.and_then(japan_time) {
            *days.entry(day.format("%Y-%m-%d").to_string()).or_default() += 1;
        }
    }
    let mut counts = String::from("\u{feff}Date,PlayCount\r\n");
    for (day, count) in days {
        counts.push_str(&csv_row(&[day, count.to_string()]));
    }
    fs::write(outdir.join("sdvx_score.csv"), score)?;
    fs::write(outdir.join("sdvx_playcount.csv"), counts)?;
    let mut logs = String::from("\u{feff}Date,Title,Difficulty,Level,Lamp,Score,EXScore,Type\r\n");
    let mut records: Vec<_> = plays.iter().filter(|p| p.source == Source::Sdvx).collect();
    records.sort_by_key(|p| p.at);
    for p in records {
        logs.push_str(&csv_row(&[
            p.at.and_then(japan_time)
                .map_or_else(String::new, |v| v.format("%Y-%m-%d %H:%M:%S").to_string()),
            p.title.clone(),
            p.mode.clone(),
            p.level.clone(),
            p.lamp.as_ref().map_or_else(String::new, |v| v.name.clone()),
            p.score.map_or_else(String::new, |v| v.to_string()),
            p.exscore.map_or_else(String::new, |v| v.to_string()),
            match p.kind {
                Kind::Attempt => "Play",
                Kind::Update => "Update",
                Kind::Snapshot => "Snapshot",
            }
            .into(),
        ]));
    }
    fs::write(outdir.join("sdvx_playlog.csv"), logs)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn play(id: &str, score: i64, exscore: i64, rank: i32, kind: Kind) -> Play {
        Play {
            previous_best: None,
            source: Source::Sdvx,
            id: id.into(),
            chart: "chart".into(),
            title: "Song, \"A\"".into(),
            artist: String::new(),
            mode: "EXH".into(),
            level: "20".into(),
            variant: String::new(),
            options: String::new(),
            misses: None,
            estimated_presses: None,
            estimated_seconds: None,
            total_notes: None,
            bmz_rule: None,
            bmz_input: None,
            at: Some(1_700_000_000),
            score: Some(score),
            max_score: Some(10_000_000),
            chart_score: None,
            accuracy: None,
            exscore: Some(exscore),
            lamp: Some(Lamp {
                rank,
                name: if rank == 6 { "PUC" } else { "COMP" }.into(),
            }),
            kind,
        }
    }
    #[test]
    fn grade_boundaries_and_vf() {
        assert_eq!(grade(9_899_999), "AAA+");
        assert_eq!(grade(9_900_000), "S");
        assert_eq!(volforce(20, 10_000_000, 6), 462);
        assert_eq!(volforce(20, 10_000_000, 0), 0);
        assert_eq!(csv_field("a,\"b\""), "\"a,\"\"b\"\"\"");
    }

    #[test]
    fn selection_snapshot_preserves_best_without_advancing_last_played() {
        let attempt = play("attempt", 9_800_000, 1000, 2, Kind::Attempt);
        let mut snapshot = play("selection", 9_900_000, 1100, 6, Kind::Snapshot);
        snapshot.at = Some(1_700_000_100);
        let result = bests(&[attempt.clone(), snapshot]);
        assert_eq!(result[0].score, Some(9_900_000));
        assert_eq!(result[0].last_played, attempt.at);
    }

    #[test]
    fn independent_bests_and_csv_count_only_attempts() {
        let plays = [
            play("1", 9_900_000, 1000, 2, Kind::Attempt),
            play("2", 9_800_000, 1100, 6, Kind::Update),
        ];
        let b = bests(&plays);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].score, Some(9_900_000));
        assert_eq!(b[0].exscore, Some(1100));
        assert_eq!(b[0].lamp.as_ref().unwrap().rank, 6);
        assert_eq!(total_vf(&ranking(&plays)), 0); // Unlisted songs do not enter the VF ranking.
        let mut known = play("3", 9_900_000, 1000, 6, Kind::Attempt);
        known.title = "Profession".into();
        known.mode = "NOV".into();
        known.level = "3".into();
        assert_eq!(
            total_vf(&ranking(&[known.clone()])),
            volforce(3, 9_900_000, 6)
        );
        known.level = "4".into();
        assert_eq!(total_vf(&ranking(&[known])), 0);
        let dir =
            std::env::temp_dir().join(format!("rhythstats-sdvx-report-{}", std::process::id()));
        export(&dir, &plays).unwrap();
        let scores = fs::read_to_string(dir.join("sdvx_score.csv")).unwrap();
        assert!(scores.starts_with('\u{feff}'));
        assert!(scores.contains("\"Song, \"\"A\"\"\""));
        assert!(scores.contains(",9900000,1100,S,"));
        let counts = fs::read_to_string(dir.join("sdvx_playcount.csv")).unwrap();
        assert!(counts.contains(",1\r\n"));
        let logs = fs::read_to_string(dir.join("sdvx_playlog.csv")).unwrap();
        assert!(logs.contains(",Play\r\n"));
        assert!(logs.contains(",Update\r\n"));
        fs::remove_dir_all(dir).unwrap();
    }
}
