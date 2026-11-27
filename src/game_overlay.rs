use crate::model::{japan_time, today, Kind, Play, Source};
use anyhow::Result;
use chrono::NaiveDate;
use std::{collections::BTreeSet, fmt::Write as _, fs, path::Path};

const NAMES: [&str; 4] = ["overlay", "nowplaying", "history", "today"];

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn details(play: &Play) -> String {
    let mut fields = Vec::new();
    if !play.mode.is_empty() {
        fields.push(format!("[{}]", escape(&play.mode)));
    }
    if !play.level.is_empty() {
        fields.push(format!("Lv.{}", escape(&play.level)));
    }
    if let Some(score) = play.score {
        fields.push(score.to_string());
    }
    if let Some(accuracy) = play.accuracy.filter(|v| v.is_finite()) {
        fields.push(format!("{accuracy:.2}%"));
    }
    if let Some(score) = &play.chart_score {
        fields.push(score.to_string());
    }
    if let Some(lamp) = &play.lamp {
        fields.push(escape(&lamp.name));
    }
    fields.join(" ")
}

fn row(play: &Play) -> String {
    let title = if play.is_course() {
        if play.title.is_empty() {
            play.course_stage_count().map_or_else(
                || "コース".to_owned(),
                |count| format!("コース（{count}譜面）"),
            )
        } else {
            format!("{} [コース]", play.title)
        }
    } else {
        play.title.clone()
    };
    format!("{} {}", escape(&title), details(play))
}

fn contents(sources: &BTreeSet<Source>, plays: &[Play], day: NaiveDate) -> [String; 4] {
    // Snapshots are best records, not evidence of a recent play or update.
    let mut records: Vec<_> = plays
        .iter()
        .filter(|p| {
            sources.contains(&p.source)
                && p.kind != Kind::Snapshot
                && p.at.and_then(japan_time).is_some()
        })
        .collect();
    records.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
    let game_label = |p: &Play| {
        if sources.len() > 1 {
            format!("<small>{}</small> ", escape(p.source.label()))
        } else {
            String::new()
        }
    };
    let latest = records.first().copied();
    let nowplaying = latest.map_or_else(String::new, |p| {
        let artist = if p.artist.is_empty() {
            String::new()
        } else {
            format!("<p>{}</p>", escape(&p.artist))
        };
        format!(
            "{}<h1>{}</h1>{artist}<p>{}</p>",
            game_label(p),
            escape(&p.title),
            details(p)
        )
    });
    let mut history = String::from("<ul>");
    if let Some(latest) = latest {
        for p in records
            .iter()
            .filter(|p| {
                p.source == latest.source && p.chart == latest.chart && p.variant == latest.variant
            })
            .take(8)
        {
            let at = p.at.and_then(japan_time).expect("records have valid dates");
            let _ = write!(
                history,
                "<li>{} {}</li>",
                at.format("%Y-%m-%d %H:%M"),
                row(p)
            );
        }
    }
    history.push_str("</ul>");
    let recent: Vec<_> = records
        .iter()
        .filter(|p| {
            p.at.and_then(japan_time)
                .is_some_and(|at| at.date_naive() == day)
        })
        .collect();
    let mut daily = format!("<p>{day} · {} 記録</p><ul>", recent.len());
    for p in recent.iter().take(10) {
        let _ = write!(daily, "<li>{}{}</li>", game_label(p), row(p));
    }
    daily.push_str("</ul>");
    let combined = format!("{nowplaying}<section><h2>履歴</h2>{history}</section><section><h2>今日</h2>{daily}</section>");
    [combined, nowplaying, history, daily]
}

fn write_pages(dir: &Path, contents: [String; 4]) -> Result<()> {
    fs::create_dir_all(dir)?;
    for (name, content) in NAMES.into_iter().zip(contents) {
        let html = format!("<!doctype html><meta charset=utf-8><meta http-equiv=refresh content=2><style>body{{background:transparent;color:white;font:600 24px 'Segoe UI',sans-serif;text-shadow:0 1px 4px #000}}h1{{font-size:1.4em}}li{{margin:.3em 0}}</style>{content}");
        let temp = dir.join(format!("game-{name}.tmp"));
        fs::write(&temp, html)?;
        fs::rename(temp, dir.join(format!("game-{name}.html")))?;
    }
    Ok(())
}

/// Write the selected game's latest record, chart history, and today's records.
pub fn write_overlay(dir: &Path, sources: &BTreeSet<Source>, plays: &[Play]) -> Result<()> {
    write_pages(dir, contents(sources, plays, today()))
}

/// Leave refreshable empty pages for existing browser sources when disabled.
pub fn clear_overlay(dir: &Path) -> Result<()> {
    for name in NAMES {
        let path = dir.join(format!("game-{name}.html"));
        if path.exists() {
            let html = "<!doctype html><meta charset=utf-8><meta http-equiv=refresh content=2>";
            let temp = dir.join(format!("game-{name}.tmp"));
            fs::write(&temp, html)?;
            fs::rename(temp, path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn play(source: Source, chart: &str, at: i64, kind: Kind, title: &str) -> Play {
        serde_json::from_value(json!({
            "source": source, "id": format!("{chart}:{at}"), "chart": chart,
            "title": title, "artist": "", "mode": "<mode>", "level": "12",
            "variant": "", "kind": kind, "at": at, "score": 123,
            "max_score": null, "accuracy": null, "lamp": {"rank": 1, "name": "A&B"}
        }))
        .unwrap()
    }

    #[test]
    fn latest_and_history_use_source_chart_and_dates() {
        let day = NaiveDate::from_ymd_opt(1970, 1, 2).unwrap();
        let records = vec![
            play(Source::Ksm, "same", 54002, Kind::Attempt, "<new>"),
            play(Source::Ksm, "other", 54003, Kind::Snapshot, "snapshot"),
            play(Source::Bmz, "same", 54004, Kind::Attempt, "other game"),
            play(Source::Ksm, "same", 53999, Kind::Update, "old"),
            play(Source::Ksm, "other", 54001, Kind::Attempt, "other chart"),
        ];
        let [combined, latest, history, daily] = contents(&[Source::Ksm].into(), &records, day);
        assert!(
            latest.contains("&lt;new&gt;")
                && latest.contains("&lt;mode&gt;")
                && latest.contains("A&amp;B")
        );
        assert!(!latest.contains("snapshot") && !latest.contains("other game"));
        assert!(history.contains("old") && !history.contains("other chart"));
        let [_, mixed_latest, mixed_history, mixed_day] =
            contents(&[Source::Bmz, Source::Ksm].into(), &records, day);
        assert!(mixed_latest.contains("BMZ Player") && mixed_latest.contains("other game"));
        assert!(!mixed_history.contains("&lt;new&gt;") && mixed_history.contains("other game"));
        assert!(
            mixed_day.contains("3 記録")
                && mixed_day.contains("BMZ Player")
                && mixed_day.contains("K-Shoot MANIA")
        );
        assert!(history.contains("1970-01-02 00:00"));
        assert!(daily.contains("2 記録") && !daily.contains("old"));
        assert!(
            combined.contains(&latest) && combined.contains(&history) && combined.contains(&daily)
        );
    }

    #[test]
    fn clear_replaces_pages_with_refreshable_empty_documents() {
        let dir =
            std::env::temp_dir().join(format!("rhythstats-game-overlay-{}", std::process::id()));
        let records = [play(
            Source::Ksm,
            "chart",
            chrono::Utc::now().timestamp(),
            Kind::Attempt,
            "visible",
        )];
        write_overlay(&dir, &[Source::Ksm].into(), &records).unwrap();
        assert!(fs::read_to_string(dir.join("game-overlay.html"))
            .unwrap()
            .contains("visible"));
        clear_overlay(&dir).unwrap();
        for name in NAMES {
            let html = fs::read_to_string(dir.join(format!("game-{name}.html"))).unwrap();
            assert!(html.contains("http-equiv=refresh"));
            assert!(!html.contains("visible"));
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
