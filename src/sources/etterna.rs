use crate::model::{Chart, Import, Kind, Lamp, Play, Source};
use anyhow::{ensure, Context, Result};
use chrono::{FixedOffset, NaiveDateTime, TimeZone};
use flate2::read::GzDecoder;
use roxmltree::{Document, Node};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const PROFILE_XML: &str = "Etterna.xml";
const PROFILE_GZIP: &str = "Etterna.xml.gz";

pub fn profiles_dir(root: &Path) -> PathBuf {
    root.join("Save").join("LocalProfiles")
}

pub fn valid_profile(id: &str) -> bool {
    id.len() == 8 && id.bytes().all(|b| b.is_ascii_digit())
}

pub fn default_profile(root: &Path) -> String {
    if let Ok(prefs) = fs::read_to_string(root.join("Save").join("Preferences.ini")) {
        if let Some(id) = prefs
            .lines()
            .filter_map(|line| line.trim().split_once('='))
            .find(|(key, id)| key.trim() == "DefaultLocalProfileIDP1" && valid_profile(id.trim()))
            .map(|(_, id)| id.trim())
        {
            return id.to_owned();
        }
    }
    fs::read_dir(profiles_dir(root))
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|id| valid_profile(id))
        .min()
        .unwrap_or_else(|| "00000000".into())
}

pub fn profile_dir(root: &Path, id: &str) -> Option<PathBuf> {
    valid_profile(id).then(|| profiles_dir(root).join(id))
}

pub fn cache_path(root: &Path) -> PathBuf {
    root.join("Cache").join("cache.db")
}

pub fn read(root: &Path, profile: &str, local_time: bool) -> Result<Import> {
    if root.as_os_str().is_empty() {
        return Ok(Import::default());
    }
    let dir = profile_dir(root, profile).context("Etterna: プロフィール ID が無効です")?;
    let plain = dir.join(PROFILE_XML);
    let gzip = dir.join(PROFILE_GZIP);
    let path = if plain.try_exists()? || !gzip.try_exists()? {
        plain
    } else {
        gzip
    };
    const MAX_PROFILE_BYTES: u64 = 256 * 1024 * 1024;
    let mut bytes = Vec::new();
    fs::File::open(&path)
        .with_context(|| format!("読み込み: {}", path.display()))?
        .take(MAX_PROFILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_PROFILE_BYTES,
        "Etterna profile is too large"
    );
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut decoded = Vec::new();
        GzDecoder::new(bytes.as_slice())
            .take(MAX_PROFILE_BYTES + 1)
            .read_to_end(&mut decoded)
            .with_context(|| format!("読み込み: {}", path.display()))?;
        ensure!(
            decoded.len() as u64 <= MAX_PROFILE_BYTES,
            "Etterna profile is too large"
        );
        bytes = decoded;
    }
    let metadata = read_metadata(&cache_path(root)).unwrap_or_default();
    let mut import = parse_scores(&decode_xml(&bytes), &metadata, local_time)
        .with_context(|| format!("読み込み: {}", path.display()))?;
    import.notices.push(
        "Etterna のローカルプロフィールを読み込みます。精度は保存された J4 換算値を優先します。"
            .into(),
    );
    Ok(import)
}

fn decode_xml(bytes: &[u8]) -> Cow<'_, str> {
    if let Ok(xml) = std::str::from_utf8(bytes) {
        return Cow::Borrowed(xml);
    }
    // Some simfiles contribute Windows-1252 text to otherwise UTF-8 profiles.
    let mut xml = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        xml.push_str(chunk.valid());
        xml.push_str(
            &encoding_rs::WINDOWS_1252
                .decode_without_bom_handling(chunk.invalid())
                .0,
        );
    }
    Cow::Owned(xml)
}

struct Metadata {
    artist: String,
    mode: String,
    meter: Option<i64>,
}

fn read_metadata(path: &Path) -> Result<HashMap<String, Metadata>> {
    let conn = super::open_sqlite(path)?;
    let mut query = conn.prepare(
        "SELECT steps.CHARTKEY, songs.ARTIST, steps.STEPSTYPE, steps.METER
         FROM steps JOIN songs ON songs.ID = steps.SONGID ORDER BY steps.ID",
    )?;
    let rows = query.query_map([], |row| {
        let mode: Option<String> = row.get(2)?;
        let mode = match mode.as_deref() {
            Some("dance-single") => "4K",
            Some("dance-solo") => "6K",
            Some("dance-double") => "8K",
            Some("pump-single") => "5K",
            Some(mode) => mode,
            None => "",
        };
        Ok((
            row.get::<_, String>(0)?,
            Metadata {
                artist: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                mode: mode.to_owned(),
                meter: row.get(3)?,
            },
        ))
    })?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn text<'a, 'input: 'a>(node: Node<'a, 'input>, name: &str) -> Option<&'a str> {
    node.children().find(|node| node.has_tag_name(name))?.text()
}

fn timestamp(value: &str, local_time: bool) -> Option<i64> {
    let local = NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S").ok()?;
    // Preserve the original JST interpretation by default. In local-time mode
    // use the host's historical DST rules rather than today's UTC offset.
    if local_time {
        return chrono::Local
            .from_local_datetime(&local)
            .single()
            .map(|at| at.timestamp());
    }
    FixedOffset::east_opt(9 * 3600)?
        .from_local_datetime(&local)
        .single()
        .map(|at| at.timestamp())
}

fn grade(value: &str) -> Option<Lamp> {
    const GRADES: [&str; 16] = [
        "AAAAA", "AAAA:", "AAAA.", "AAAA", "AAA:", "AAA.", "AAA", "AA:", "AA.", "AA", "A:", "A.",
        "A", "B", "C", "D",
    ];
    if value == "Failed" {
        return Some(Lamp {
            rank: 0,
            name: "F".into(),
        });
    }
    let tier = value.strip_prefix("Tier")?.parse::<usize>().ok()?;
    let name = GRADES.get(tier.checked_sub(1)?)?;
    Some(Lamp {
        rank: 17 - tier as i32,
        name: name.to_string(),
    })
}

fn finite_number(value: Option<&str>) -> Option<f64> {
    value?.parse::<f64>().ok().filter(|value| value.is_finite())
}

fn parse_scores(
    xml: &str,
    metadata: &HashMap<String, Metadata>,
    local_time: bool,
) -> Result<Import> {
    let document = Document::parse(xml)?;
    let root = document.root_element();
    ensure!(
        root.has_tag_name("Stats"),
        "Etterna: プロフィール形式が無効です"
    );
    let Some(scores) = root
        .children()
        .find(|node| node.has_tag_name("PlayerScores"))
    else {
        return Ok(Import::default());
    };
    let mut import = Import::default();
    let mut seen = HashSet::new();
    for node in scores.children().filter(|node| node.has_tag_name("Chart")) {
        let Some(id) = node.attribute("Key").filter(|key| !key.is_empty()) else {
            continue;
        };
        let info = metadata.get(id);
        let title = node
            .attribute("Song")
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let chart = Chart {
            source: Source::Etterna,
            id: id.into(),
            title: title.into(),
            artist: info.map_or_else(String::new, |info| info.artist.clone()),
            mode: info.map_or_else(String::new, |info| info.mode.clone()),
            level: info
                .and_then(|info| info.meter.filter(|meter| *meter > 0))
                .map_or_else(
                    || node.attribute("Steps").unwrap_or_default().into(),
                    |meter| meter.to_string(),
                ),
            table: String::new(),
            symbol: String::new(),
        };
        for bucket in node.children().filter(|node| node.has_tag_name("ScoresAt")) {
            let rate = finite_number(bucket.attribute("Rate")).filter(|rate| *rate > 0.0);
            let variant = rate.map_or_else(String::new, |rate| format!("{rate:.3}x"));
            for score in bucket.children().filter(|node| node.has_tag_name("Score")) {
                let Some(id) = score.attribute("Key").filter(|key| !key.is_empty()) else {
                    continue;
                };
                if !seen.insert(id) {
                    continue;
                }
                let accuracy = finite_number(text(score, "SSRNormPercent"))
                    .or_else(|| finite_number(text(score, "WifeScore")))
                    .map(|fraction| fraction * 100.0)
                    .filter(|percent| percent.is_finite());
                let judgments = score
                    .children()
                    .find(|node| node.has_tag_name("TapNoteScores"));
                let count = |name| {
                    text(judgments?, name)?
                        .parse::<i64>()
                        .ok()
                        .filter(|value| *value >= 0)
                };
                let total_notes = ["W1", "W2", "W3", "W4", "W5", "Miss"]
                    .into_iter()
                    .try_fold(0_i64, |sum, name| sum.checked_add(count(name)?));
                let modifiers = text(score, "Modifiers").unwrap_or_default();
                let options = match (rate, modifiers.is_empty()) {
                    (Some(rate), false) => format!("{rate:.2}x, {modifiers}"),
                    (Some(rate), true) => format!("{rate:.2}x"),
                    (None, _) => modifiers.into(),
                };
                import.plays.push(Play {
                    previous_best: None,
                    source: chart.source,
                    id: id.into(),
                    chart: chart.id.clone(),
                    title: chart.title.clone(),
                    artist: chart.artist.clone(),
                    mode: chart.mode.clone(),
                    level: chart.level.clone(),
                    variant: variant.clone(),
                    options,
                    misses: count("Miss"),
                    total_notes,
                    estimated_presses: None,
                    estimated_seconds: None,
                    bmz_rule: None,
                    bmz_input: None,
                    at: text(score, "DateTime").and_then(|value| timestamp(value, local_time)),
                    score: None,
                    exscore: None,
                    max_score: None,
                    chart_score: None,
                    accuracy,
                    lamp: text(score, "Grade").and_then(grade),
                    kind: Kind::Attempt,
                });
            }
        }
        import.charts.push(chart);
    }
    Ok(import)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etterna_timestamps_keep_jst_default_and_offer_local_time() {
        let wall = "2026-01-15 21:00:00";
        let naive = NaiveDateTime::parse_from_str(wall, "%Y-%m-%d %H:%M:%S").unwrap();
        assert_eq!(timestamp(wall, false), Some(naive.and_utc().timestamp() - 9 * 3600));
        assert_eq!(
            timestamp(wall, true),
            chrono::Local.from_local_datetime(&naive).single().map(|time| time.timestamp())
        );
    }

    #[test]
    fn imports_saved_scores_by_rate_and_keeps_mixed_encoding_titles() -> Result<()> {
        let mut xml = String::from(
            r#"<Stats><PlayerScores><Chart Key="chart" Song="日本語 &amp; F@ngad" Steps="Hard">
                <ScoresAt Rate="1.000">
                    <Score Key="first">
                        <SSRNormPercent>0.97</SSRNormPercent><WifeScore>0.98</WifeScore>
                        <Grade>Tier10</Grade><DateTime>2026-11-26 00:01:02</DateTime>
                        <TapNoteScores><W1>10</W1><W2>3</W2><W3>2</W3><W4>1</W4><W5>1</W5>
                        <Miss>3</Miss><HitMine>2</HitMine></TapNoteScores>
                    </Score>
                    <Score Key="second"><WifeScore>0.98</WifeScore></Score>
                </ScoresAt><ScoresAt Rate="1.100">
                    <Score Key="third"><Grade>Failed</Grade><Modifiers>Mirror</Modifiers></Score>
                </ScoresAt>
            </Chart></PlayerScores></Stats>"#,
        )
        .into_bytes();
        let marker = xml.iter().position(|byte| *byte == b'@').unwrap();
        xml[marker] = 0xe5;
        let metadata = HashMap::from([(
            "chart".into(),
            Metadata {
                artist: "Artist".into(),
                mode: "4K".into(),
                meter: Some(12),
            },
        )]);
        let import = parse_scores(&decode_xml(&xml), &metadata, false)?;
        assert_eq!(import.charts.len(), 1);
        assert_eq!(import.plays.len(), 3);
        let first = &import.plays[0];
        assert_eq!(first.title, "日本語 & Fångad");
        assert_eq!(first.artist, "Artist");
        assert_eq!(first.mode, "4K");
        assert_eq!(first.level, "12");
        assert_eq!(first.metric(), Some(97.0));
        assert_eq!(first.misses, Some(3));
        assert_eq!(first.total_notes, Some(20));
        assert_eq!(
            first.lamp.as_ref().map(|lamp| lamp.name.as_str()),
            Some("AA")
        );
        assert_eq!(
            first
                .at
                .and_then(crate::model::japan_time)
                .unwrap()
                .to_string(),
            "2026-11-26 00:01:02 +09:00"
        );
        assert_eq!(import.plays[1].metric(), Some(98.0));
        assert_eq!(first.variant, import.plays[1].variant);
        assert_ne!(first.variant, import.plays[2].variant);
        assert_eq!(import.plays[2].options, "1.10x, Mirror");
        assert_eq!(import.plays[2].lamp.as_ref().map(|lamp| lamp.rank), Some(0));
        Ok(())
    }
}
