use crate::model::{Chart, Import, Kind, Lamp, Play, Source};
use anyhow::{Context, Result};
use std::{collections::HashMap, fs, path::Path};
use walkdir::WalkDir;

fn norm(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}
fn text(path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(match String::from_utf8(bytes) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_owned(),
        Err(e) => encoding_rs::SHIFT_JIS.decode(e.as_bytes()).0.into_owned(),
    })
}
fn path_id(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
fn chart_header(path: &Path) -> Result<HashMap<String, String>> {
    let content = text(path)?;
    let mut out = HashMap::new();
    for line in content.lines() {
        if line.trim() == "--" {
            break;
        }
        if let Some((k, v)) = line.split_once('=') {
            out.insert(k.trim().to_lowercase(), v.trim().to_owned());
        }
    }
    Ok(out)
}
fn lamp(gauge: &str, clear: i64) -> Option<Lamp> {
    let (rank, name) = match clear {
        0 => (1, "Failed"),
        1 if gauge == "hard" => (4, "Hard clear"),
        1 if gauge == "easy" => (2, "Easy clear"),
        1 => (3, "Clear"),
        2 => (5, "Full combo"),
        3 => (6, "Perfect"),
        _ => return None,
    };
    Some(Lamp {
        rank,
        name: name.into(),
    })
}

pub fn read(root: &Path, profile: &str) -> Result<Import> {
    if profile.is_empty() || profile == "." || profile == ".." || profile.contains(['/', '\\', ':'])
    {
        anyhow::bail!("invalid K-Shoot MANIA profile name");
    }
    let score_root = root.join("score").join(profile);
    if !score_root.is_dir() {
        anyhow::bail!(
            "K-Shoot MANIA score profile not found: {}",
            score_root.display()
        );
    }
    let rows: Vec<Vec<String>> = serde_json::from_str(include_str!("../../data/ksm-os-us.json"))?;
    let mut out = Import::default();
    let mut index: HashMap<(String, String, String), Vec<usize>> = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        if row.len() < 5 {
            continue;
        }
        index
            .entry((norm(&row[1]), norm(&row[2]), norm(&row[3])))
            .or_default()
            .push(i);
        out.charts.push(Chart {
            source: Source::Ksm,
            id: format!("ksm:table:{i}"),
            title: row[1].clone(),
            artist: String::new(),
            mode: row[2].clone(),
            level: row[0].clone(),
            table: "OS/US v5".into(),
            symbol: String::new(),
        });
        out.charts.push(Chart {
            source: Source::Ksm,
            id: format!("ksm:table:{i}"),
            title: row[1].clone(),
            artist: String::new(),
            mode: row[2].clone(),
            level: row[3].clone(),
            table: String::new(),
            symbol: String::new(),
        });
    }
    let mut unknown = 0usize;
    let mut malformed = 0usize;
    let mut unreadable = 0usize;
    for entry in WalkDir::new(&score_root).into_iter() {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => {
                unreadable += 1;
                continue;
            }
        };
        if !entry.file_type().is_file()
            || !entry
                .path()
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("ksc"))
        {
            continue;
        }
        let relative = entry.path().strip_prefix(&score_root)?;
        let relative_id = path_id(relative);
        let chart_path = root.join("songs").join(relative).with_extension("ksh");
        // Some installations contain auxiliary *_additional.ksc files. Their
        // relationship to the original score is not documented by KSM v1, so
        // use the base chart only for display and keep the record separate.
        let auxiliary = relative
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.to_ascii_lowercase().ends_with("_additional"));
        let header = chart_header(&chart_path)
            .or_else(|_| {
                let stem = chart_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                if auxiliary {
                    chart_header(
                        &chart_path.with_file_name(format!("{}.ksh", &stem[..stem.len() - 11])),
                    )
                } else {
                    Err(anyhow::anyhow!("chart metadata unavailable"))
                }
            })
            .unwrap_or_default();
        let title = header.get("title").cloned().unwrap_or_else(|| {
            relative
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
        let artist = header.get("artist").cloned().unwrap_or_default();
        let mode = header.get("difficulty").cloned().unwrap_or_default();
        let chart_level = header.get("level").cloned().unwrap_or_default();
        let key = (norm(&title), norm(&mode), norm(&chart_level));
        let candidates = index.get(&key).map(Vec::as_slice).unwrap_or(&[]);
        let found = if auxiliary {
            None
        } else if candidates.len() == 1 {
            Some(candidates[0])
        } else if candidates.len() > 1 {
            let path = norm(&relative_id);
            let matching: Vec<_> = candidates
                .iter()
                .copied()
                .filter(|&i| {
                    let p = norm(&rows[i][4]);
                    !p.is_empty() && path.contains(&p)
                })
                .collect();
            if matching.len() == 1 {
                Some(matching[0])
            } else {
                None
            }
        } else {
            None
        };
        let chart = if let Some(i) = found {
            format!("ksm:table:{i}")
        } else {
            unknown += 1;
            let id = format!("ksm:file:{relative_id}");
            out.charts.push(Chart {
                source: Source::Ksm,
                id: id.clone(),
                title: title.clone(),
                artist: artist.clone(),
                mode: mode.clone(),
                level: chart_level.clone(),
                table: String::new(),
                symbol: String::new(),
            });
            id
        };
        let content = match text(entry.path()) {
            Ok(s) => s,
            Err(_) => {
                unreadable += 1;
                continue;
            }
        };
        for line in content.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let Some((options, values)) = line.split_once('=') else {
                malformed += 1;
                continue;
            };
            let nums: Vec<_> = values.split(',').collect();
            let (Some(score), Some(clear)) = (
                nums.first().and_then(|s| s.trim().parse::<i64>().ok()),
                nums.get(1).and_then(|s| s.trim().parse::<i64>().ok()),
            ) else {
                malformed += 1;
                continue;
            };
            let gauge = options.split(',').next().unwrap_or("").trim();
            let base = format!("ksm:{profile}:{relative_id}:{options}");
            let common = |id: String,
                          score: Option<i64>,
                          max_score: Option<i64>,
                          accuracy: Option<f64>,
                          lamp: Option<Lamp>| Play {
                source: Source::Ksm,
                id,
                chart: chart.clone(),
                title: title.clone(),
                artist: artist.clone(),
                mode: mode.clone(),
                level: chart_level.clone(),
                variant: options.to_owned(),
                at: None,
                score,
                exscore: None,
                max_score,
                accuracy,
                // A stored full combo or perfect proves a minimum of zero errors.
                misses: (matches!(clear, 2 | 3) && lamp.is_some()).then_some(0),
                estimated_presses: None,
                estimated_seconds: None,
                total_notes: None,
                lamp,
                kind: Kind::Snapshot,
                options: options.to_owned(),
                bmz_rule: None,
                bmz_input: None,
            };
            if (0..=10_000_000).contains(&score) {
                out.plays.push(common(
                    format!("{base}:score"),
                    Some(score),
                    Some(10_000_000),
                    Some(score as f64 * 100.0 / 10_000_000.0),
                    None,
                ));
            } else {
                malformed += 1;
            }
            if let Some(lamp) = lamp(gauge, clear) {
                out.plays
                    .push(common(format!("{base}:lamp"), None, None, None, Some(lamp)));
            } else {
                malformed += 1;
            }
        }
    }
    out.notices.push("K-Shoot MANIA の .ksc は設定別の累積ベスト記録です。スコアとランプは別々の日付不明の記録として扱い、累積回数から個別プレーを生成しません。診断ログはプレー履歴ではありません。".into());
    if unknown > 0 {
        out.notices.push(format!("{unknown} 件のスコアファイルは OS/US v5 の譜面に一意に対応付けられなかったため、別譜面として扱います。"));
    }
    if malformed > 0 || unreadable > 0 {
        out.notices.push(format!("K-Shoot MANIA: 不正な値 {malformed} 件、読み取れないファイルまたはフォルダー {unreadable} 件をスキップしました。"));
    }
    Ok(out)
}
