use super::open_sqlite;
use crate::model::{Chart, Import, Kind, Lamp, Play, Source};
use anyhow::Result;
use std::{collections::HashMap, path::Path};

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
    let mut q = db.prepare("SELECT id,hash,`index`,created_at,accuracy,pass,compute_state,user_id,rate,mode,modifiers,nearest,tap_only,timings,subtimings,healths,custom,`const`,rate_type FROM chartplays")?;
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
        ) = row?;
        let chart = chart_id(&hash, index);
        let m = metadata.get(&chart).cloned().unwrap_or_default();
        // Computation state 0 is new and 2 is invalid; neither has a reliable result.
        let valid = state == 1;
        out.plays.push(Play {
            source: Source::Rizu, id: format!("play:{id}"), chart,
            title: m.title, artist: m.artist, mode: m.mode, level: m.level,
            variant: format!("user {user} / rate {rate} / mode {mode} / {modifiers} / nearest {nearest} / tap {tap} / timings {timings:?} / subtimings {subtimings:?} / healths {healths:?} / custom {custom} / const {constant} / rate type {rate_type}"),
            at: (at > 0).then_some(at), score: None, exscore: None, max_score: None,
            accuracy: if valid { normalized_accuracy(sigma) } else { None },
            lamp: valid.then(|| Lamp { rank: if pass != 0 { 1 } else { 0 }, name: if pass != 0 { "Passed" } else { "Failed" }.into() }),
            kind: Kind::Attempt,
            misses: None,
            total_notes: None,
            options: options_label(rate, &modifiers, nearest, tap, constant),
            bmz_rule: None, bmz_input: None,
        });
    }
    out.notices.push(
        "Rizu のプレー履歴を読み込みます。精度は Rizu の normal score を百分率に換算した値です。"
            .into(),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{normalized_accuracy, options_label, table_tags};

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
    fn converts_rizu_timing_deviation_to_normal_score() {
        assert!((normalized_accuracy(0.032).unwrap() - 68.268949).abs() < 0.001);
        assert_eq!(normalized_accuracy(0.0), Some(100.0));
        assert!(normalized_accuracy(f64::INFINITY).unwrap() < 0.001);
        assert_eq!(normalized_accuracy(-1.0), None);
    }
}
