use crate::model::{Chart, Import, Kind, Lamp, Play, Source};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};
use walkdir::WalkDir;

const OS_US_URL: &str = "https://docs.google.com/spreadsheets/d/13KWwfk0_gyNdVad-8Bhy7F1r2mYRSykh9vC0qx6fSkM/gviz/tq?gid=144278610&tqx=out:json&headers=1&range=A:E";
const OS_US_CACHE: &str = "ksm-os-us-v5";
type TableRow = [String; 5];

#[derive(Deserialize)]
struct SheetResponse {
    status: String,
    table: Option<SheetTable>,
}

#[derive(Deserialize)]
struct SheetTable {
    cols: Vec<SheetColumn>,
    rows: Vec<SheetRow>,
}

#[derive(Deserialize)]
struct SheetColumn {
    label: String,
}

#[derive(Deserialize)]
struct SheetRow {
    c: Vec<Option<SheetCell>>,
}

#[derive(Deserialize)]
struct SheetCell {
    v: serde_json::Value,
}

pub fn refresh_table() -> Result<()> {
    let (_, raw) = super::table_download::get(OS_US_URL)?;
    let rows = parse_table(&raw)?;
    super::table_download::write_cache(OS_US_CACHE, &rows)
}

fn parse_table(raw: &[u8]) -> Result<Vec<TableRow>> {
    let text = std::str::from_utf8(raw)?.trim();
    let json = text
        .strip_prefix("/*O_o*/")
        .unwrap_or(text)
        .trim_start()
        .strip_prefix("google.visualization.Query.setResponse(")
        .and_then(|body| body.strip_suffix(");"))
        .context("OS/US v5: invalid Google Sheets response")?;
    let response: SheetResponse = serde_json::from_str(json)?;
    ensure!(
        response.status == "ok",
        "OS/US v5: Google Sheets query failed"
    );
    let table = response.table.context("OS/US v5: missing table")?;
    ensure!(
        table.cols.iter().map(|column| column.label.trim()).eq([
            "os/us難易度",
            "曲名",
            "難易度",
            "設定Lv",
            "パッケージ"
        ]),
        "OS/US v5: unexpected columns"
    );
    let mut rows = Vec::new();
    for row in table.rows {
        let fields = row
            .c
            .into_iter()
            .map(|cell| match cell.map(|cell| cell.v) {
                Some(serde_json::Value::String(value)) => value.trim().to_owned(),
                Some(serde_json::Value::Number(value)) => value.to_string(),
                _ => String::new(),
            })
            .collect::<Vec<_>>();
        if fields.iter().all(String::is_empty) {
            continue;
        }
        let row: TableRow = fields
            .try_into()
            .ok()
            .context("OS/US v5: unexpected row length")?;
        ensure!(
            (row[0].starts_with("os") || row[0].starts_with("us"))
                && !row[1].is_empty()
                && !row[2].is_empty()
                && !row[3].is_empty(),
            "OS/US v5: incomplete difficulty entry"
        );
        rows.push(row);
    }
    ensure!(!rows.is_empty(), "OS/US v5: empty difficulty table");
    Ok(rows)
}

fn table_id(row: &TableRow) -> String {
    let mut hash = Sha256::new();
    for field in &row[1..] {
        let field = norm(field);
        hash.update((field.len() as u64).to_be_bytes());
        hash.update(field.as_bytes());
    }
    format!("ksm:online:{:x}", hash.finalize())
}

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

pub(super) fn valid_profile(profile: &str) -> bool {
    !profile.is_empty() && profile != "." && profile != ".." && !profile.contains(['/', '\\', ':'])
}

pub(super) fn auxiliary_base(chart: &Path) -> Option<std::path::PathBuf> {
    let stem = chart.file_stem()?.to_str()?;
    let suffix = "_additional";
    stem.to_ascii_lowercase()
        .ends_with(suffix)
        .then(|| chart.with_file_name(format!("{}.ksh", &stem[..stem.len() - suffix.len()])))
}

pub fn read(root: &Path, profile: &str) -> Result<Import> {
    if !valid_profile(profile) {
        anyhow::bail!("invalid K-Shoot MANIA profile name");
    }
    let score_root = root.join("score").join(profile);
    ensure!(
        root.is_dir(),
        "K-Shoot MANIA folder not found: {}",
        root.display()
    );
    let rows: Vec<TableRow> = super::table_download::read_cache(OS_US_CACHE).unwrap_or_default();
    let mut out = Import {
        ksm_os_us_loaded: !rows.is_empty(),
        ..Import::default()
    };
    let ids: Vec<_> = rows.iter().map(table_id).collect();
    let mut seen = HashSet::new();
    let mut index: HashMap<(String, String, String), Vec<usize>> = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        if !seen.insert(&ids[i]) {
            continue;
        }
        index
            .entry((norm(&row[1]), norm(&row[2]), norm(&row[3])))
            .or_default()
            .push(i);
        out.charts.push(Chart {
            source: Source::Ksm,
            id: ids[i].clone(),
            title: row[1].clone(),
            artist: String::new(),
            mode: row[2].clone(),
            level: row[0].clone(),
            table: "OS/US v5".into(),
            symbol: String::new(),
        });
        out.charts.push(Chart {
            source: Source::Ksm,
            id: ids[i].clone(),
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
    let entries = score_root.is_dir().then(|| WalkDir::new(&score_root));
    for entry in entries.into_iter().flatten() {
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
        let base = auxiliary_base(&chart_path);
        let auxiliary = base.is_some();
        let header = chart_header(&chart_path)
            .ok()
            .or_else(|| chart_header(&base?).ok())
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
            ids[i].clone()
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
                previous_best: None,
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
                chart_score: None,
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
    if out.ksm_os_us_loaded && unknown > 0 {
        out.notices.push(format!("{unknown} 件のスコアファイルは OS/US v5 の譜面に一意に対応付けられなかったため、別譜面として扱います。"));
    }
    out.incomplete = unreadable > 0;
    if malformed > 0 || unreadable > 0 {
        out.notices.push(format!("K-Shoot MANIA: 不正な値 {malformed} 件、読み取れないファイルまたはフォルダー {unreadable} 件をスキップしました。"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_table_keeps_chart_id_when_difficulty_changes() -> Result<()> {
        let source = r#"/*O_o*/
google.visualization.Query.setResponse({"status":"ok","table":{
    "cols":[{"label":"os/us難易度"},{"label":"曲名"},{"label":"難易度"},{"label":"設定Lv"},{"label":"パッケージ"}],
    "rows":[{"c":[{"v":"os2"},{"v":"譜面"},{"v":"extended"},{"v":18},{"v":"Package"}]}]
}});"#;
        let rows = parse_table(source.as_bytes())?;
        assert_eq!(rows[0], ["os2", "譜面", "extended", "18", "Package"]);
        let mut updated = rows[0].clone();
        updated[0] = "os3".into();
        assert_eq!(table_id(&rows[0]), table_id(&updated));
        updated[4] = "Other package".into();
        assert_ne!(table_id(&rows[0]), table_id(&updated));
        assert!(parse_table(b"<html>Sign in</html>").is_err());
        Ok(())
    }
}
