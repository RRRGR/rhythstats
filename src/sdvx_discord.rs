//! Discord result uploads and per-destination filters.
use crate::model::{Play, Source};
use anyhow::{anyhow, ensure, Context, Result};
use serde::Deserialize;
use serde_json::json;
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// A destination and its optional result filters. Empty filter lists reject
/// all results when their corresponding `*_filter_enabled` setting is true.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    pub name: String,
    pub webhook_url: String,
    pub enabled: bool,
    pub updated_results_only: bool,
    pub level_filter_enabled: bool,
    pub levels: Vec<i64>,
    pub lamp_filter_enabled: bool,
    pub lamps: Vec<String>,
    pub min_score: i64,
}
impl Default for Rule {
    fn default() -> Self {
        Self {
            name: String::new(),
            webhook_url: String::new(),
            enabled: true,
            updated_results_only: false,
            level_filter_enabled: false,
            levels: Vec::new(),
            lamp_filter_enabled: false,
            lamps: Vec::new(),
            min_score: 0,
        }
    }
}

/// True if any known result metric improves the preceding best for this chart.
/// The just-inserted result and future records must not be included in its PB.
fn is_updated(play: &Play, all: &[Play]) -> bool {
    let mut score = None::<i64>;
    let mut exscore = None::<i64>;
    let mut lamp = None::<i32>;
    for old in all.iter().filter(|old| {
        old.source == Source::Sdvx
            && old.chart == play.chart
            && !(old.source == play.source && old.id == play.id)
    }) {
        // With no timestamps there is no reliable evidence that a record
        // preceded this result; do not treat later records as earlier bests.
        if !matches!((old.at, play.at), (Some(a), Some(b)) if a < b) {
            continue;
        }
        if let Some(n) = old.score {
            score = Some(score.map_or(n, |v| v.max(n)));
        }
        if let Some(n) = old.exscore {
            exscore = Some(exscore.map_or(n, |v| v.max(n)));
        }
        if let Some(n) = old.lamp.as_ref().map(|l| l.rank) {
            lamp = Some(lamp.map_or(n, |v| v.max(n)));
        }
    }
    play.score
        .is_some_and(|n| score.is_none_or(|best| n > best))
        || play
            .exscore
            .is_some_and(|n| exscore.is_none_or(|best| n > best))
        || play
            .lamp
            .as_ref()
            .is_some_and(|l| lamp.is_none_or(|best| l.rank > best))
}
fn matches_rule(rule: &Rule, play: &Play, updated: bool) -> bool {
    rule.enabled
        && !rule.webhook_url.trim().is_empty()
        && (!rule.updated_results_only || updated)
        && (!rule.level_filter_enabled
            || play
                .level
                .parse::<i64>()
                .ok()
                .is_some_and(|v| rule.levels.contains(&v)))
        && (!rule.lamp_filter_enabled
            || play
                .lamp
                .as_ref()
                .is_some_and(|l| rule.lamps.iter().any(|v| v.eq_ignore_ascii_case(&l.name))))
        && (rule.min_score <= 0 || play.score.is_some_and(|v| v >= rule.min_score))
}

/// Send one image to each matching destination. With no configured rules,
/// use RHYTHSTATS_DISCORD_WEBHOOK as the default destination.
pub fn send(rules: &[Rule], play: &Play, path: &Path, all: &[Play]) -> Result<()> {
    let fallback;
    let rules = if rules.is_empty() {
        fallback = vec![Rule {
            webhook_url: std::env::var("RHYTHSTATS_DISCORD_WEBHOOK")
                .context("RHYTHSTATS_DISCORD_WEBHOOK")?,
            ..Rule::default()
        }];
        &fallback
    } else {
        rules
    };
    let updated = is_updated(play, all);
    let mut failures = 0;
    for rule in rules.iter().filter(|r| matches_rule(r, play, updated)) {
        if post_result(&rule.webhook_url, play, path).is_err() {
            failures += 1;
        }
    }
    ensure!(
        failures == 0,
        "Discord upload failed for {failures} destination(s)"
    );
    Ok(())
}
fn post_result(url: &str, play: &Play, path: &Path) -> Result<()> {
    let url = url.trim();
    let parts: Vec<_> = url
        .strip_prefix("https://discord.com/api/webhooks/")
        .unwrap_or("")
        .split('/')
        .collect();
    ensure!(
        matches!(parts.as_slice(), [id,token] if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) &&
        !token.is_empty() && token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')),
        "invalid Discord webhook URL"
    );
    let content = format!(
        "{} [{}] {} {}",
        play.title,
        play.mode,
        play.score.unwrap_or_default(),
        play.lamp.as_ref().map_or("", |l| &l.name)
    );
    let payload = json!({"content":content,"allowed_mentions":{"parse":[]}}).to_string();
    let mut cmd = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .args([
            "--disable",
            "--silent",
            "--fail",
            "--max-time",
            "12",
            "--config",
            "-",
            "--form-string",
        ])
        .arg(format!("payload_json={payload}"))
        .arg("--form")
        .arg(format!(
            "files[0]=@\"{}\";filename=result.png;type=image/png",
            path.to_string_lossy()
                .replace('\\', "/")
                .replace('"', "\\\"")
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("starting curl for Discord")?;
    child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("Discord upload input"))?
        .write_all(format!("url = \"{url}\"\n").as_bytes())?;
    ensure!(child.wait()?.success(), "Discord upload failed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, Lamp};
    fn play() -> Play {
        Play {
            previous_best: None,
            source: Source::Sdvx,
            id: "current".into(),
            chart: "song:2".into(),
            title: "Song".into(),
            artist: String::new(),
            mode: "EXH".into(),
            level: "18".into(),
            variant: String::new(),
            options: String::new(),
            at: Some(200),
            score: Some(9_900_000),
            exscore: Some(1000),
            max_score: Some(10_000_000),
            chart_score: None,
            accuracy: None,
            lamp: Some(Lamp {
                rank: 2,
                name: "COMP".into(),
            }),
            kind: Kind::Attempt,
            misses: None,
            estimated_presses: None,
            estimated_seconds: None,
            total_notes: None,
            bmz_rule: None,
            bmz_input: None,
        }
    }
    #[test]
    fn rule_filters_level_score_lamp_and_enabled() {
        let p = play();
        let mut r = Rule {
            webhook_url: "https://discord.com/api/webhooks/1/token".into(),
            level_filter_enabled: true,
            levels: vec![18],
            lamp_filter_enabled: true,
            lamps: vec!["comp".into()],
            min_score: 9_900_000,
            updated_results_only: true,
            ..Rule::default()
        };
        assert!(matches_rule(&r, &p, true));
        assert!(!matches_rule(&r, &p, false));
        r.levels = vec![19];
        assert!(!matches_rule(&r, &p, true));
        r.levels = vec![18];
        r.min_score += 1;
        assert!(!matches_rule(&r, &p, true));
        r.min_score = 0;
        r.lamps = vec!["UC".into()];
        assert!(!matches_rule(&r, &p, true));
        r.enabled = false;
        assert!(!matches_rule(&r, &p, true));
    }
    #[test]
    fn pb_uses_prior_chart_records_and_any_improvement() {
        let p = play();
        let mut old = p.clone();
        old.id = "old".into();
        old.at = Some(100);
        old.score = Some(9_950_000);
        old.exscore = Some(1100);
        old.lamp = Some(Lamp {
            rank: 3,
            name: "EXC-COMP".into(),
        });
        let mut future = old.clone();
        future.id = "future".into();
        future.at = Some(300);
        future.score = Some(10_000_000);
        assert!(!is_updated(&p, &[old.clone(), future, p.clone()]));
        old.score = Some(9_800_000);
        assert!(is_updated(&p, &[old.clone()]));
        old.score = Some(9_950_000);
        old.exscore = Some(999);
        assert!(is_updated(&p, &[old.clone()]));
        old.exscore = Some(1100);
        old.lamp = Some(Lamp {
            rank: 1,
            name: "PLAYED".into(),
        });
        assert!(is_updated(&p, &[old]));
    }
}
