//! OBS browser sources based on oraja_helper's view names.
use crate::model::{japan_time, today, updates_for_range, Chart, Kind, Play, ReviewRange, Source};
use crate::oraja::{Snapshot, Stats};
use crate::oraja_live::Live;
use anyhow::Result;
use std::{collections::BTreeSet, fmt::Write as _, fs, path::Path};

const STYLE: &str = r#"
:root { --num:20; --skip-no-update:0; --enable-header:1; --grid-columns:6; }
* { box-sizing:border-box } body { margin:0; background:transparent; color:white; font:600 28px 'Segoe UI',sans-serif; text-shadow:1px 2px 3px #000 }
.panel { background:rgba(0,0,18,.92); border:3px solid #235490; overflow:hidden }
header { background:linear-gradient(#001133,#235593); padding:16px 24px; display:var(--header-display,block) }
h1 { margin:0; font-size:1.8em } .stats { display:grid; grid-template-columns:repeat(var(--grid-columns),1fr); gap:3px }
.stat { padding:12px 20px; background:rgba(10,36,70,.92); text-align:center } .stat small { display:block; color:#8ddcff; font-size:.6em } .stat strong { display:block }
table { width:100%; border-collapse:collapse; table-layout:fixed } td,th { padding:8px 12px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap }
th { background:#204478; text-align:left } tr:nth-child(even) { background:rgba(70,110,160,.15) } .level { color:#ffddaa; width:15% } .title { color:#bbffee } .value { text-align:right; width:15% } .muted { color:#abb9cc } .updates h2 { background:#472686; margin:12px 0 0; padding:8px }
.compact { background:transparent; border:0 } .compact .stats { gap:5px } .compact .stat { border:1px solid #2c7aaa }
.period { margin:6px 0 } .period h2 { font-size:.7em; color:#8ddcff; margin:4px 0 } .period .stats { grid-template-columns:repeat(var(--grid-columns),1fr) }
.keys { display:flex; position:relative; width:max-content; margin:3px; gap:2px } .key { width:54px; height:80px; display:flex; align-items:end; justify-content:center; padding-bottom:5px; font:bold 30px sans-serif; color:#172033; background:#eff4fa; border:2px solid #61728c; text-shadow:none } .key.dark { background:#33465d; color:white; height:60px } .key.invalid { background:repeating-linear-gradient(135deg,#303b4d 0 8px,#6d7887 8px 16px) } .random-label { position:absolute; inset:20px 0 auto; text-align:center; background:#111b; color:white; font-size:25px }
.layout { display:grid; grid-template-columns:2fr 1fr; grid-template-rows:auto 1fr; gap:12px; min-height:100vh } .layout .layout-info { grid-column:1 / 3 } .layout .layout-log { grid-column:2; align-self:start } .layout .layout-log table { font-size:.48em }
"#;

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn number(value: Option<u64>) -> String {
    value.map_or_else(|| "—".into(), |v| v.to_string())
}

fn stats(snapshot: &Snapshot) -> String {
    let today = &snapshot.today;
    let rate = today
        .score_rate
        .filter(|n| n.is_finite())
        .map_or_else(|| "—".into(), |n| format!("{n:.2}%"));
    let values = [
        ("TODAY NOTES", number(today.notes)),
        ("PLAYS", today.plays.to_string()),
        ("SCORE RATE", rate),
        ("MONTH NOTES", number(snapshot.month.notes)),
        ("TOTAL NOTES", number(snapshot.lifetime.notes)),
        ("TOTAL PLAYS", snapshot.lifetime.plays.to_string()),
    ];
    values
        .into_iter()
        .map(|(label, value)| {
            format!("<div class=stat><small>{label}</small><strong>{value}</strong></div>")
        })
        .collect()
}

fn duration(seconds: Option<u64>) -> String {
    seconds.map_or_else(
        || "—".into(),
        |n| format!("{}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60),
    )
}

fn period(label: &str, stats: &Stats) -> String {
    let rate = stats
        .score_rate
        .filter(|v| v.is_finite())
        .map_or_else(|| "—".into(), |v| format!("{v:.2}%"));
    let mut values = vec![
        ("NOTES", number(stats.notes)),
        ("PLAYS", stats.plays.to_string()),
        ("SCORE RATE", rate),
        ("PLAY TIME", duration(stats.seconds)),
    ];
    for (index, name) in ["PGREAT", "GREAT", "GOOD", "BAD", "MISS", "EMPTY POOR"]
        .into_iter()
        .enumerate()
    {
        values.push((name, number(stats.judgments.map(|v| v[index]))));
    }
    let cells: String = values
        .into_iter()
        .map(|(name, value)| {
            format!("<div class=stat><small>{name}</small><strong>{value}</strong></div>")
        })
        .collect();
    format!("<section class=period><h2>{label}</h2><div class=stats>{cells}</div></section>")
}

fn full_stats(snapshot: &Snapshot) -> String {
    format!(
        "{}{}{}",
        period("TODAY", &snapshot.today),
        period("MONTH", &snapshot.month),
        period("TOTAL", &snapshot.lifetime)
    )
}

fn parse_global_2p(value: &str) -> Option<String> {
    fn parse(value: &str, used: u8, output: &mut String) -> bool {
        if output.len() == 7 {
            return value.is_empty();
        }
        for n in (9..=15).rev() {
            let bit = 1 << (n - 9);
            if used & bit != 0 {
                continue;
            }
            let token = n.to_string();
            if let Some(rest) = value.strip_prefix(&token) {
                output.push(char::from(b'1' + (n - 9) as u8));
                if parse(rest, used | bit, output) {
                    return true;
                }
                output.pop();
            }
        }
        false
    }
    let mut output = String::new();
    parse(value, 0, &mut output).then_some(output)
}

fn pattern(placement: &str, option: &str, second: bool) -> Option<String> {
    let placement = placement.trim();
    let local = |s: &str| s.len() == 7 && s.bytes().all(|b| (b'1'..=b'7').contains(&b));
    if local(placement) {
        return Some(placement.to_owned());
    }
    if second {
        let compact = placement.replace([',', ' ', ';', '|', '/'], "");
        if let Some(value) = parse_global_2p(&compact) {
            return Some(value);
        }
    }
    if let Some(value) = option
        .split(|c: char| !c.is_ascii_digit())
        .find(|v| local(v))
    {
        return Some(value.to_owned());
    }
    let upper = option.to_uppercase();
    if upper.contains("S-RANDOM")
        || upper.contains("S RANDOM")
        || upper.contains("S-RAN")
        || upper.contains("SRANDOM")
        || upper.contains("SUPER RANDOM")
        || option.contains("S乱")
    {
        return Some("S-RANDOM".into());
    }
    if upper.contains("MIRROR") {
        return Some("7654321".into());
    }
    if upper.contains("RANDOM") || upper.contains("R-RAN") || upper.contains("H-RAN") {
        return None;
    }
    if upper.is_empty()
        || upper.contains("NORMAL")
        || upper.contains("REGULAR")
        || upper.contains("OFF")
        || option.contains("正規")
    {
        return Some("1234567".into());
    }
    None
}

fn keys(pattern: Option<String>, side: &str) -> String {
    let Some(pattern) = pattern else {
        return String::new();
    };
    let random = pattern == "S-RANDOM";
    let digits = if random { "       " } else { &pattern };
    let mut cells = String::new();
    for (index, digit) in digits.chars().enumerate() {
        let class = if random {
            "invalid"
        } else if index % 2 == 1 {
            "dark"
        } else {
            ""
        };
        let _ = write!(cells, "<span class=\"key {class}\">{digit}</span>");
    }
    if random {
        cells.push_str("<span class=random-label>S-RANDOM</span>");
    }
    format!(
        "<div class=keys aria-label=\"{} {}\">{cells}</div>",
        escape(side),
        escape(&pattern)
    )
}

fn row(play: &Play, updated: bool, levels: &std::collections::HashMap<&str, &Chart>) -> String {
    let chart = levels
        .get(play.chart.as_str())
        .filter(|chart| !chart.level.is_empty());
    let level = if let Some(chart) = chart {
        format!("{}{}", escape(&chart.symbol), escape(&chart.level))
    } else if play.level.is_empty() {
        escape(&play.mode)
    } else {
        format!("{} {}", escape(&play.mode), escape(&play.level))
    };
    let lamp = play.lamp.as_ref().map_or("—", |v| v.name.as_str());
    let score = play.score.map_or_else(|| "—".into(), |n| n.to_string());
    let bp = play.misses.map_or_else(|| "—".into(), |n| n.to_string());
    let time = play
        .at
        .and_then(japan_time)
        .map_or_else(String::new, |v| v.format("%H:%M").to_string());
    format!("<tr class=\"{}\"><td class=level>{level}</td><td class=title>{}</td><td>{}</td><td class=value>{score}</td><td class=value>{bp}</td><td>{time}</td></tr>", if updated { "updated" } else { "unchanged" }, escape(&play.title), escape(lamp))
}

fn document(content: &str, class: &str) -> String {
    format!("<!doctype html><html lang=ja><meta charset=utf-8><meta http-equiv=refresh content=2><style>{STYLE}</style><body><main class=\"panel {class}\">{content}</main><script>const s=getComputedStyle(document.documentElement);if(parseInt(s.getPropertyValue('--enable-header'))===0)document.querySelectorAll('header').forEach(x=>x.remove());const rows=[...document.querySelectorAll('tr[data-result]')];let n=parseInt(s.getPropertyValue('--num'));let skip=parseInt(s.getPropertyValue('--skip-no-update'));rows.filter(x=>skip===1&&x.classList.contains('unchanged')).forEach(x=>x.remove());document.querySelectorAll('tr[data-result]').forEach((x,i)=>{{if(i>=n)x.remove()}});</script></body></html>")
}

pub fn daily_summary(day: chrono::NaiveDate, snapshot: &Snapshot) -> String {
    format!(
        "{day} プレー: {}回 / ノーツ: {}",
        snapshot.today.plays,
        number(snapshot.today.notes)
    )
}

pub fn intent(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    format!("https://twitter.com/intent/tweet?text={encoded}")
}

fn pages(
    source: Source,
    plays: &[Play],
    charts: &[Chart],
    tables: &BTreeSet<String>,
    snapshot: &Snapshot,
    live: &Live,
    day: chrono::NaiveDate,
) -> Vec<(&'static str, String)> {
    let mut levels = std::collections::HashMap::new();
    for chart in charts
        .iter()
        .filter(|c| c.source == source && (tables.is_empty() || tables.contains(&c.table)))
    {
        levels.entry(chart.id.as_str()).or_insert(chart);
    }
    let records: Vec<_> = plays
        .iter()
        .filter(|p| {
            p.source == source && (tables.is_empty() || levels.contains_key(p.chart.as_str()))
        })
        .collect();
    let updates = updates_for_range(&records, &ReviewRange::Date(day), true);
    let updated: BTreeSet<_> = updates.iter().map(|v| v.play.id.as_str()).collect();
    let mut daily: Vec<_> = records
        .iter()
        .copied()
        .filter(|p| {
            p.kind != Kind::Snapshot
                && p.at
                    .and_then(japan_time)
                    .is_some_and(|at| at.date_naive() == day)
        })
        .collect();
    daily.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
    let header = format!(
        "<header><h1>{day} PLAY LOG</h1><div class=stats>{}</div></header>",
        stats(snapshot)
    );
    let headings = "<tr><th>DIFFICULTY</th><th>TITLE</th><th>LAMP</th><th>EX SCORE</th><th>BP</th><th>TIME</th></tr>";
    let mut rows = String::new();
    for play in &daily {
        let line = row(play, updated.contains(play.id.as_str()), &levels).replacen(
            "<tr ",
            "<tr data-result ",
            1,
        );
        rows.push_str(&line);
    }
    let results = format!("{header}<table>{headings}{rows}</table>");
    let mut receipt = format!("{header}<div class=updates>");
    for (name, select) in [("CLEAR", 0), ("SCORE", 1), ("BP", 2)] {
        let mut section = String::new();
        for update in updates.iter().rev().filter(|v| match select {
            0 => v.lamp.is_some(),
            1 => v.score.is_some(),
            _ => v.misses.is_some(),
        }) {
            section.push_str(&row(update.play, true, &levels));
            let change = match select {
                0 => update.lamp.as_ref().map(|(old, new)| {
                    format!("{} → {}", old.map_or("—", |v| v.name.as_str()), new.name)
                }),
                1 => update.score.map(|(old, new)| {
                    format!(
                        "{} → {new:.2}%",
                        old.map_or_else(|| "—".into(), |v| format!("{v:.2}%"))
                    )
                }),
                _ => update.misses.map(|(old, new)| {
                    format!(
                        "{} → {new}",
                        old.map_or_else(|| "—".into(), |v| v.to_string())
                    )
                }),
            };
            if let Some(change) = change {
                let _ = write!(
                    section,
                    "<tr><td colspan=6 class=muted>{}</td></tr>",
                    escape(&change)
                );
            }
        }
        if !section.is_empty() {
            let _ = write!(
                receipt,
                "<h2>{name} UPDATE</h2><table>{headings}{section}</table>"
            );
        }
    }
    receipt.push_str("</div>");
    let info = format!("<div class=stats>{}</div>", stats(snapshot));
    let detailed = full_stats(snapshot);
    let daily_text = daily_summary(day, snapshot);
    let monthly_text = format!(
        "{} プレー: {}回 / ノーツ: {}",
        day.format("%Y-%m"),
        snapshot.month.plays,
        number(snapshot.month.notes)
    );
    let share = format!("<h1>共有</h1><p>{}</p><p><a href=\"{}\">今日の記録を投稿</a></p><p>{}</p><p><a href=\"{}\">今月の記録を投稿</a></p>", escape(&daily_text), intent(&daily_text), escape(&monthly_text), intent(&monthly_text));
    let live_title = if live.scene == "play" {
        let difficulty = charts
            .iter()
            .find(|c| {
                c.source == source
                    && ((!live.sha256.is_empty() && c.id.eq_ignore_ascii_case(&live.sha256))
                        || (!live.md5.is_empty() && c.id.eq_ignore_ascii_case(&live.md5)))
                    && (tables.is_empty() || tables.contains(&c.table))
            })
            .map_or_else(String::new, |c| {
                format!("{}{} ", escape(&c.symbol), escape(&c.level))
            });
        format!("<div class=title>{difficulty}{}</div>", escape(&live.title))
    } else {
        String::new()
    };
    let mut history = String::new();
    let mut best_score = None;
    let mut best_bp = None;
    let mut best_lamp: Option<&crate::model::Lamp> = None;
    if !live.sha256.is_empty() || !live.md5.is_empty() {
        let mut matches: Vec<_> = records
            .iter()
            .copied()
            .filter(|p| {
                (!live.sha256.is_empty() && p.chart.eq_ignore_ascii_case(&live.sha256))
                    || (!live.md5.is_empty() && p.chart.eq_ignore_ascii_case(&live.md5))
            })
            .collect();
        for play in &matches {
            best_score = best_score.max(play.score);
            if let Some(bp) = play.misses.filter(|v| *v >= 0) {
                best_bp = Some(best_bp.map_or(bp, |old: i64| old.min(bp)));
            }
            if play
                .lamp
                .as_ref()
                .is_some_and(|lamp| best_lamp.is_none_or(|old| lamp.rank > old.rank))
            {
                best_lamp = play.lamp.as_ref();
            }
        }
        matches.retain(|p| p.kind != Kind::Snapshot);
        matches.sort_by(|a, b| b.at.cmp(&a.at));
        for play in matches.iter().take(20) {
            history.push_str(&row(play, false, &levels));
        }
    }
    let history = format!("<div class=stats><div class=stat><small>BEST EX</small>{}</div><div class=stat><small>BEST BP</small>{}</div><div class=stat><small>BEST LAMP</small>{}</div></div><table>{headings}{history}</table>", best_score.map_or_else(|| "—".into(), |v| v.to_string()), best_bp.map_or_else(|| "—".into(), |v| v.to_string()), escape(best_lamp.map_or("—", |v| v.name.as_str())));
    let (one_option, combined_two) = live
        .option
        .split_once('/')
        .map_or((live.option.as_str(), ""), |(one, two)| (one, two));
    let two_option = if live.option_2p.is_empty() {
        combined_two
    } else {
        &live.option_2p
    };
    let first = if live.scene == "play" {
        keys(pattern(&live.random_placement, one_option, false), "1P")
    } else {
        String::new()
    };
    let second = if live.scene == "play" {
        keys(pattern(&live.random_placement_2p, two_option, true), "2P")
    } else {
        String::new()
    };
    let pattern_dp = format!("{first}{second}");
    vec![
        ("share", document(&share, "")),
        ("now_playing", document(&live_title, "compact")),
        ("history_cursong", document(&history, "compact")),
        ("random_pattern", document(&first, "compact")),
        ("random_pattern_dp", document(&pattern_dp, "compact")),
        ("today_result", document(&results, "")),
        ("receipt", document(&receipt, "")),
        ("info", document(&info, "compact")),
        ("info_detailed", document(&detailed, "compact")),
        ("info_grid", document(&detailed, "compact")),
        (
            "whole_layout",
            document(&format!("<div class=layout><div class=layout-info>{info}</div><section class=layout-log>{results}</section></div>"), "compact"),
        ),
    ]
}

/// Regenerate browser source documents after results or the date change.
pub fn write_overlay(
    dir: &Path,
    source: Source,
    plays: &[Play],
    charts: &[Chart],
    tables: &BTreeSet<String>,
    snapshot: &Snapshot,
    live: &Live,
) -> Result<()> {
    fs::create_dir_all(dir)?;
    for (name, html) in pages(source, plays, charts, tables, snapshot, live, today()) {
        let temp = dir.join(format!("{name}.tmp"));
        fs::write(&temp, html)?;
        fs::rename(temp, dir.join(format!("{name}.html")))?;
    }
    Ok(())
}

/// Clear generated sources when the integration is disabled.
pub fn clear_overlay(dir: &Path) -> Result<()> {
    for name in [
        "today_result",
        "receipt",
        "info",
        "info_detailed",
        "info_grid",
        "whole_layout",
        "now_playing",
        "history_cursong",
        "random_pattern",
        "random_pattern_dp",
        "share",
    ] {
        let path = dir.join(format!("{name}.html"));
        if path.exists() {
            let temp = dir.join(format!("{name}.tmp"));
            fs::write(
                &temp,
                "<!doctype html><meta charset=utf-8><meta http-equiv=refresh content=2>",
            )?;
            fs::rename(temp, path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn patterns_and_complete_statistics_are_rendered() {
        assert_eq!(
            pattern("1191514121013", "RANDOM", true).as_deref(),
            Some("3176425")
        );
        assert_eq!(pattern("", "MIRROR", false).as_deref(), Some("7654321"));
        assert_eq!(pattern("", "S-RANDOM", false).as_deref(), Some("S-RANDOM"));
        assert_eq!(pattern("", "RANDOM", false), None);
        assert_eq!(
            keys(pattern("", "S-RANDOM", false), "1P")
                .matches("key invalid")
                .count(),
            7
        );
        let snapshot = Snapshot {
            today: Stats {
                plays: 2,
                seconds: Some(3661),
                notes: Some(123),
                score_rate: Some(87.5),
                judgments: Some([1, 2, 3, 4, 5, 6]),
            },
            ..Snapshot::default()
        };
        let rendered = full_stats(&snapshot);
        for value in [
            "1:01:01",
            "87.50%",
            "PGREAT",
            "EMPTY POOR",
            "MONTH",
            "TOTAL",
        ] {
            assert!(rendered.contains(value));
        }
        assert!(rendered.contains('—'));
    }

    #[test]
    fn generated_files_refresh_and_clear() {
        let dir =
            std::env::temp_dir().join(format!("rhythstats-oraja-overlay-{}", std::process::id()));
        let snapshot = Snapshot::default();
        let live = Live {
            scene: "play".into(),
            title: "first title".into(),
            ..Live::default()
        };
        write_overlay(
            &dir,
            Source::Bmz,
            &[],
            &[],
            &BTreeSet::new(),
            &snapshot,
            &live,
        )
        .unwrap();
        assert!(fs::read_to_string(dir.join("now_playing.html"))
            .unwrap()
            .contains("first title"));
        write_overlay(
            &dir,
            Source::Bmz,
            &[],
            &[],
            &BTreeSet::new(),
            &snapshot,
            &Live::default(),
        )
        .unwrap();
        assert!(!fs::read_to_string(dir.join("now_playing.html"))
            .unwrap()
            .contains("first title"));
        clear_overlay(&dir).unwrap();
        assert!(fs::read_to_string(dir.join("today_result.html"))
            .unwrap()
            .contains("http-equiv=refresh"));
        assert!(!fs::read_to_string(dir.join("share.html"))
            .unwrap()
            .contains("twitter.com"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pages_escape_records_and_show_only_actual_current_song() {
        let day = chrono::NaiveDate::from_ymd_opt(1970, 1, 2).unwrap();
        let play: Play = serde_json::from_value(json!({
            "source": "Beatoraja", "id": "one", "chart": "abc", "title": "<song>",
            "artist": "", "mode": "SP", "level": "12", "variant": "", "kind": "Attempt",
            "at": 54000, "score": 100, "max_score": 200, "accuracy": 50,
            "lamp": {"rank": 1, "name": "A&B"}
        }))
        .unwrap();
        let mut live = Live::default();
        live.sha256 = "ABC".into();
        live.title = "<live>".into();
        let snapshot = Snapshot::default();
        let output = pages(
            Source::Beatoraja,
            &[play.clone()],
            &[],
            &BTreeSet::new(),
            &snapshot,
            &live,
            day,
        );
        let page = |name| &output.iter().find(|(n, _)| *n == name).unwrap().1;
        assert!(page("today_result").contains("&lt;song&gt;"));
        assert!(page("today_result").contains("A&amp;B"));
        assert!(page("history_cursong").contains("&lt;song&gt;"));
        assert!(page("history_cursong").contains("BEST EX"));
        assert!(page("history_cursong").contains("BEST BP"));
        assert!(page("history_cursong").contains("A&amp;B"));
        assert!(!page("now_playing").contains("&lt;live&gt;"));
        assert!(page("info").contains('—'));
        assert!(page("share").contains("twitter.com/intent/tweet?text="));
        let charts = [Chart {
            source: Source::Beatoraja,
            id: "abc".into(),
            title: String::new(),
            artist: String::new(),
            mode: String::new(),
            level: "12".into(),
            table: "table A".into(),
            symbol: "★".into(),
        }];
        let selected = BTreeSet::from(["table A".to_owned()]);
        let filtered = pages(
            Source::Beatoraja,
            &[play.clone()],
            &charts,
            &selected,
            &snapshot,
            &live,
            day,
        );
        let result = &filtered
            .iter()
            .find(|(n, _)| *n == "today_result")
            .unwrap()
            .1;
        assert!(result.contains("★12") && result.contains("&lt;song&gt;"));
        let selected = BTreeSet::from(["other".to_owned()]);
        let filtered = pages(
            Source::Beatoraja,
            &[play.clone()],
            &charts,
            &selected,
            &snapshot,
            &live,
            day,
        );
        assert!(!filtered
            .iter()
            .find(|(n, _)| *n == "today_result")
            .unwrap()
            .1
            .contains("&lt;song&gt;"));
        live.scene = "play".into();
        let output = pages(
            Source::Beatoraja,
            &[play],
            &[],
            &BTreeSet::new(),
            &snapshot,
            &live,
            day,
        );
        assert!(output
            .iter()
            .find(|(n, _)| *n == "now_playing")
            .unwrap()
            .1
            .contains("&lt;live&gt;"));
    }
}
