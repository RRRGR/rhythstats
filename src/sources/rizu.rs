use super::open_sqlite;
use crate::model::{Chart, Import, Kind, Lamp, Play, Source};
use anyhow::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use flate2::read::ZlibDecoder;
use std::{collections::HashMap, io::Read, path::Path};

// Return presses and elapsed milliseconds in chart time. Older replays store
// NanoChart events; version 2 stores variable-length binary input frames.
fn decode_replay(data: &[u8]) -> Option<(u64, u64)> {
    let json: serde_json::Value = serde_json::from_slice(data).ok()?;
    let (encoded, frames) = if let Some(value) = json.get("frames").and_then(|v| v.as_str()) {
        (value, true)
    } else {
        (json.get("events")?.as_str()?, false)
    };
    let compressed = STANDARD.decode(encoded).ok()?;
    let mut decoded = Vec::new();
    ZlibDecoder::new(compressed.as_slice())
        .take(32 * 1024 * 1024 + 1)
        .read_to_end(&mut decoded)
        .ok()?;
    if decoded.len() > 32 * 1024 * 1024 {
        return None;
    }
    let mut presses = 0u64;
    let mut first = f64::INFINITY;
    let mut last = f64::NEG_INFINITY;
    let mut record = |time: f64, press: bool| {
        if time.is_finite() {
            first = first.min(time);
            last = last.max(time);
            presses += u64::from(press);
        }
    };
    if frames {
        let count = u32::from_le_bytes(decoded.get(..4)?.try_into().ok()?) as usize;
        let mut pos = 4;
        for _ in 0..count {
            let entry = decoded.get(pos..pos + 11)?;
            let time = f64::from_le_bytes(entry[..8].try_into().ok()?);
            let column = entry[10] & 0x7f;
            if column != 0 {
                record(time, entry[9] == 2);
            }
            pos += 11 + if entry[10] & 0x80 != 0 { 16 } else { 0 };
            if pos > decoded.len() {
                return None;
            }
        }
    } else {
        let version = *decoded.first()?;
        if !matches!(version, 1 | 2) || decoded.len() < 18 {
            return None;
        }
        let mut pos = 18;
        let mut offset = 0i64;
        let mut fraction = 0u16;
        while pos < decoded.len() {
            let byte = decoded[pos];
            pos += 1;
            let input = byte >> 4;
            if input == 14 {
                let delta = i64::from(byte & 15);
                offset += if version == 2 && delta > 7 {
                    delta - 16
                } else {
                    delta
                };
                continue;
            }
            if input == 15 {
                decoded.get(pos)?;
                pos += 1;
            } else if byte & 4 == 0 {
                fraction = (u16::from(byte & 3) << 8) | u16::from(*decoded.get(pos)?);
                pos += 1;
            }
            if input != 0 {
                record(offset as f64 + f64::from(fraction) / 1024.0, byte & 8 != 0);
            }
        }
    }
    if !first.is_finite() || !last.is_finite() {
        return None;
    }
    Some((presses, ((last - first).max(0.0) * 1000.0).round() as u64))
}

#[derive(Clone, Default)]
struct Meta {
    title: String,
    artist: String,
    mode: String,
    level: String,
}

fn chart_id(hash: &str, index: i64) -> String {
    format!("{}:{index}", hash.to_ascii_lowercase())
}

fn table_tags(name: &str) -> impl Iterator<Item = (&str, &str)> {
    name.strip_prefix("[BMS]")
        .into_iter()
        .flat_map(str::split_whitespace)
        .filter_map(|tag| {
            let (key, level) = tag.strip_prefix('[')?.strip_suffix(']')?.split_once('_')?;
            if !level
                .trim_end_matches(['+', '-'])
                .parse::<f64>()
                .is_ok_and(f64::is_finite)
            {
                return None;
            }
            let symbol = match key {
                "sl" | "st" | "sr" => key,
                "n" => "☆",
                "n2" => "▽",
                "i" => "★",
                "i2" => "▼",
                "oj" => "★★",
                _ => return None,
            };
            Some((symbol, level))
        })
}

// ModifierEncoder serializes a list of Lua tables containing {id, version, value}.
// Split the data without executing it. Custom modifier values can contain nested tables.
fn table_fields(input: &str) -> Option<Vec<&str>> {
    let value = input.trim().strip_prefix('{')?.strip_suffix('}')?;
    if value.trim().is_empty() {
        return Some(Vec::new());
    }
    let mut fields = Vec::new();
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    let mut start = 0;
    for (index, ch) in value.char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
            continue;
        }
        match ch {
            '"' => quoted = true,
            '{' => depth += 1,
            '}' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                fields.push(value[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    if quoted || depth != 0 {
        return None;
    }
    fields.push(value[start..].trim());
    Some(fields)
}

fn modifier_label(entry: &str) -> Option<String> {
    let fields = table_fields(entry)?;
    let id = fields.first()?.parse::<u16>().ok()?;
    // IDs follow the installed game's ModifierRegistry. The value for AutoMap
    // and AMK is the destination key count.
    let name = match id {
        6 => "Wind Up",
        8 => "No Scratch",
        9 => "No Long Note",
        11 => "AutoMap",
        12 => "Multiple Play",
        13 => "Multi Over Play",
        14 => "Alternate",
        15 => "Shift",
        16 => "Mirror",
        17 => "Random",
        18 => "Bracket Swap",
        19 => "Full Long Note",
        20 => "Minimum LN Length",
        22 => "Alternate 2",
        23 => "Less Chord",
        24 => "Max Chord",
        25 => "Taiko",
        26 => "Custom",
        27 => "AMK",
        _ => return Some(format!("Mod #{id}")),
    };
    let value = fields
        .get(2)
        .copied()
        .filter(|value| !matches!(*value, "" | "nil" | "true"));
    Some(match value {
        Some(value) if matches!(id, 11 | 27) && value.parse::<u16>().is_ok() => {
            format!("{name} {value}K")
        }
        Some(value) if value.starts_with('{') => name.to_owned(),
        Some(value) => format!("{name} ({})", value.trim_matches('"')),
        None => name.to_owned(),
    })
}

fn play_mode(chart_mode: &str, modifiers: &str) -> String {
    let mut converted_keys = None;
    let mut remove_scratch = false;
    for entry in table_fields(modifiers).into_iter().flatten() {
        let Some(fields) = table_fields(entry) else {
            continue;
        };
        match fields.first().copied() {
            Some("8") => remove_scratch = true,
            Some("11" | "27") => {
                if let Some(keys) = fields.get(2).and_then(|value| value.parse::<u8>().ok()) {
                    if keys > 0 {
                        converted_keys = Some(keys);
                    }
                }
            }
            _ => {}
        }
    }
    let Some(keys) = converted_keys else {
        return chart_mode.to_owned();
    };
    // Both converters change only the key lanes. Preserve other inputs unless removed by NoScratch.
    let mut suffix = chart_mode
        .split_once("key")
        .map_or("", |(_, suffix)| suffix);
    if remove_scratch {
        if let Some(prefix) = suffix.strip_suffix("scratch") {
            suffix = prefix.trim_end_matches(|ch: char| ch.is_ascii_digit());
        }
    }
    format!("{keys}key{suffix}")
}

fn options_label(rate: i64, modifiers: &str, nearest: i64, tap: i64, constant: i64) -> String {
    let rate = format!("{:.3}", rate as f64 / 1000.0);
    let multiplier = rate.trim_end_matches('0').trim_end_matches('.');
    let mut labels = vec![format!("{multiplier}×")];
    if !modifiers.trim().is_empty() {
        match table_fields(modifiers) {
            Some(entries) => labels.extend(
                entries
                    .into_iter()
                    .map(|entry| modifier_label(entry).unwrap_or_else(|| entry.to_owned())),
            ),
            None => labels.push(modifiers.to_owned()),
        }
    }
    labels.extend(
        [(nearest, "Nearest"), (tap, "Tap Only"), (constant, "C-Mod")]
            .into_iter()
            .filter(|(value, _)| *value != 0)
            .map(|(_, label)| label.to_owned()),
    );
    labels.join(" / ")
}

// Rizu stores normal-score timing deviation in seconds, not a percentage.
// Its Chartplay:getNormAccuracy converts it using erf(0.032 / (sigma * sqrt(2))).
fn normalized_accuracy(sigma: f64) -> Option<f64> {
    if sigma.is_nan() || sigma < 0.0 {
        return None;
    }
    if sigma == 0.0 {
        return Some(100.0);
    }
    let x = 0.032 / (sigma * std::f64::consts::SQRT_2);
    // Abramowitz and Stegun 7.1.26, maximum absolute error 1.5e-7.
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let erf = 1.0
        - (((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t)
            * (-x * x).exp();
    Some((erf * 100.0).clamp(0.0, 100.0))
}

pub fn read(root: &Path) -> Result<Import> {
    let path = if root.is_file() {
        root.to_path_buf()
    } else {
        root.join("userdata").join("data.db")
    };
    let db = open_sqlite(&path)?;
    let mut out = Import::default();
    let mut metadata = HashMap::new();
    let mut q = db.prepare(
        "SELECT m.hash, m.`index`, coalesce(m.title,''), coalesce(m.artist,''),
                coalesce(m.inputmode,''), coalesce(m.name,''), m.level
         FROM (SELECT DISTINCT hash, `index` FROM chartplays) p
         JOIN chartmetas m ON m.hash=p.hash AND m.`index`=p.`index`",
    )?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, Option<f64>>(6)?,
        ))
    })? {
        let (hash, index, title, artist, mode, name, level) = row?;
        let id = chart_id(&hash, index);
        out.charts
            .extend(table_tags(&name).map(|(symbol, level)| Chart {
                source: Source::Rizu,
                id: id.clone(),
                title: title.clone(),
                artist: artist.clone(),
                mode: mode.clone(),
                level: level.into(),
                table: symbol.into(),
                symbol: symbol.into(),
            }));
        let level = level
            .filter(|level| level.is_finite() && *level > 0.0)
            .map_or(name, |level| level.to_string());
        let m = Meta {
            title,
            artist,
            mode,
            level,
        };
        metadata.insert(id, m);
    }
    let has_tables = db.query_row(
        "SELECT count(*)=2 FROM sqlite_master WHERE type='table'
         AND name IN ('difftables','difftable_chartmetas')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if has_tables {
        let mut tables = db.prepare(
            "SELECT d.hash,d.`index`,t.name,t.symbol,d.level
             FROM difftable_chartmetas d JOIN difftables t ON t.id=d.difftable_id
             WHERE d.is_deleted=0",
        )?;
        for row in tables.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, f64>(4)?,
            ))
        })? {
            let (hash, index, table, symbol, level) = row?;
            let id = chart_id(&hash, index);
            if let Some(meta) = metadata.get(&id) {
                out.charts.push(Chart {
                    source: Source::Rizu,
                    id,
                    title: meta.title.clone(),
                    artist: meta.artist.clone(),
                    mode: meta.mode.clone(),
                    level: level.to_string(),
                    table,
                    symbol,
                });
            }
        }
    }
    let has_replay_hash: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('chartplays') WHERE name='replay_hash')",
        [],
        |row| row.get(0),
    )?;
    let replay_column = if has_replay_hash {
        "replay_hash"
    } else {
        "NULL"
    };
    let mut q = db.prepare(&format!("SELECT id,hash,`index`,created_at,accuracy,pass,compute_state,user_id,rate,mode,modifiers,nearest,tap_only,timings,subtimings,healths,custom,`const`,rate_type,{replay_column} FROM chartplays"))?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, f64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, i64>(7)?,
            r.get::<_, i64>(8)?,
            r.get::<_, i64>(9)?,
            r.get::<_, String>(10)?,
            r.get::<_, i64>(11)?,
            r.get::<_, i64>(12)?,
            r.get::<_, Option<i64>>(13)?,
            r.get::<_, Option<i64>>(14)?,
            r.get::<_, Option<i64>>(15)?,
            r.get::<_, i64>(16)?,
            r.get::<_, i64>(17)?,
            r.get::<_, i64>(18)?,
            r.get::<_, Option<String>>(19)?,
        ))
    })? {
        let (
            id,
            hash,
            index,
            at,
            sigma,
            pass,
            state,
            user,
            rate,
            mode,
            modifiers,
            nearest,
            tap,
            timings,
            subtimings,
            healths,
            custom,
            constant,
            rate_type,
            replay_hash,
        ) = row?;
        let chart = chart_id(&hash, index);
        let m = metadata.get(&chart).cloned().unwrap_or_default();
        // Computation state 0 is new and 2 is invalid; neither has a reliable result.
        let valid = state == 1;
        let stats = replay_hash
            .as_deref()
            .filter(|hash| hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hash| {
                super::replay_cache::Game::Rizu
                    .get(&path.parent()?.join("replays").join(hash), decode_replay)
                    .filter(|_| rate > 0)
                    .map(|(presses, millis)| {
                        (presses, (millis as f64 / rate as f64).round() as u64)
                    })
            });
        out.plays.push(Play {
            source: Source::Rizu, id: format!("play:{id}"), chart,
            title: m.title, artist: m.artist, mode: play_mode(&m.mode, &modifiers), level: m.level,
            variant: format!("user {user} / rate {rate} / mode {mode} / {modifiers} / nearest {nearest} / tap {tap} / timings {timings:?} / subtimings {subtimings:?} / healths {healths:?} / custom {custom} / const {constant} / rate type {rate_type}"),
            at: (at > 0).then_some(at), score: None, exscore: None, max_score: None,
            accuracy: if valid { normalized_accuracy(sigma) } else { None },
            lamp: valid.then(|| Lamp { rank: if pass != 0 { 1 } else { 0 }, name: if pass != 0 { "Passed" } else { "Failed" }.into() }),
            kind: Kind::Attempt,
            misses: None,
            total_notes: None,
            options: options_label(rate, &modifiers, nearest, tap, constant),
            bmz_rule: None, bmz_input: None,
            estimated_presses: stats.map(|s| s.0), estimated_seconds: stats.map(|s| s.1),
        });
    }
    super::replay_cache::Game::Rizu.save();
    out.notices.push(
        "Rizu のプレー履歴を読み込みます。精度は Rizu の normal score を百分率に換算した値です。"
            .into(),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{decode_replay, normalized_accuracy, options_label, play_mode, table_tags};

    #[test]
    #[ignore = "requires a local Rizu installation"]
    fn installed_replays() {
        let start = std::time::Instant::now();
        let path = std::env::var_os("RHYTHSTATS_TEST_RIZU").expect("set RHYTHSTATS_TEST_RIZU");
        let import = super::read(std::path::Path::new(&path)).unwrap();
        let count = import
            .plays
            .iter()
            .filter(|p| p.estimated_presses.is_some())
            .count();
        eprintln!(
            "Rizu: {count}/{} replays in {:?}",
            import.plays.len(),
            start.elapsed()
        );
        assert!(count > 0);
    }

    #[test]
    fn decodes_legacy_replay_events() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use flate2::{write::ZlibEncoder, Compression};
        use std::io::Write;
        let mut events = vec![2];
        events.extend([0; 17]);
        // Press at 0, release at 1, then another press at 1.5.
        events.extend([0x18, 0, 0xe1, 0x10, 0, 0x1a, 0]);
        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        z.write_all(&events).unwrap();
        let json = serde_json::json!({"events": STANDARD.encode(z.finish().unwrap())});
        assert_eq!(decode_replay(json.to_string().as_bytes()), Some((2, 1500)));
    }

    #[test]
    fn decodes_binary_replay_frames() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use flate2::{write::ZlibEncoder, Compression};
        use std::io::Write;
        let mut events = 3_u32.to_le_bytes().to_vec();
        for (time, value, column) in [(1.0_f64, 2, 1), (2.0, 1, 0x81), (3.0, 2, 2)] {
            events.extend(time.to_le_bytes());
            events.extend([1, value, column]);
            if column & 0x80 != 0 {
                events.extend([0; 16]);
            }
        }
        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        z.write_all(&events).unwrap();
        let json = serde_json::json!({"frames": STANDARD.encode(z.finish().unwrap())});
        assert_eq!(decode_replay(json.to_string().as_bytes()), Some((2, 2000)));
    }

    #[test]
    fn names_recorded_modifiers_and_table_tags() {
        assert_eq!(
            options_label(
                1250,
                r#"{{17,0,"all"},{11,0,8},{27,0,10},{26,0,{"a,b",4}}}"#,
                0,
                0,
                0
            ),
            "1.25× / Random (all) / AutoMap 8K / AMK 10K / Custom"
        );
        assert_eq!(
            table_tags("[BMS] [sl_4] [i_7] [i2_7]").collect::<Vec<_>>(),
            [("sl", "4"), ("★", "7"), ("▼", "7")]
        );
    }

    #[test]
    fn uses_converted_key_count_for_play_mode() {
        assert_eq!(play_mode("7key1scratch", "{{11,0,8}}"), "8key1scratch");
        assert_eq!(
            play_mode("7key1pedal1scratch", "{{8,0},{27,0,10}}"),
            "10key1pedal"
        );
        assert_eq!(play_mode("7key", "{{11,0,8},{27,0,10}}"), "10key");
        assert_eq!(play_mode("7key", "{{17,0,8}}"), "7key");
        assert_eq!(play_mode("7key", "{{11,0,0}}"), "7key");
        assert_eq!(play_mode("7key", "{{11,0,nil}}"), "7key");
        assert_eq!(play_mode("7key", "invalid"), "7key");
    }
    #[test]
    fn converts_rizu_timing_deviation_to_normal_score() {
        assert!((normalized_accuracy(0.032).unwrap() - 68.268949).abs() < 0.001);
        assert_eq!(normalized_accuracy(0.0), Some(100.0));
        assert!(normalized_accuracy(f64::INFINITY).unwrap() < 0.001);
        assert_eq!(normalized_accuracy(-1.0), None);
    }
}
