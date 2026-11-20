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
    let mut q = db.prepare("SELECT hash, `index`, coalesce(title,''), coalesce(artist,''), coalesce(inputmode,''), coalesce(name,''), level FROM chartmetas")?;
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
        let level = level
            .filter(|level| level.is_finite() && *level > 0.0)
            .map_or(name, |level| level.to_string());
        let m = Meta {
            title,
            artist,
            mode,
            level,
        };
        out.charts.push(Chart {
            source: Source::Rizu,
            id: id.clone(),
            title: m.title.clone(),
            artist: m.artist.clone(),
            mode: m.mode.clone(),
            level: m.level.clone(),
            table: String::new(),
        });
        metadata.insert(id, m);
    }
    let mut q = db.prepare("SELECT d.hash,d.`index`,t.name,d.level FROM difftable_chartmetas d JOIN difftables t ON t.id=d.difftable_id WHERE d.is_deleted=0")?;
    for row in q.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, f64>(3)?,
        ))
    })? {
        let (hash, index, table, level) = row?;
        let id = chart_id(&hash, index);
        let m = metadata.get(&id).cloned().unwrap_or_default();
        out.charts.push(Chart {
            source: Source::Rizu,
            id,
            title: m.title,
            artist: m.artist,
            mode: m.mode,
            level: level.to_string(),
            table,
        });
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
            at: (at > 0).then_some(at), score: None, max_score: None,
            accuracy: if valid { normalized_accuracy(sigma) } else { None },
            lamp: valid.then(|| Lamp { rank: if pass != 0 { 1 } else { 0 }, name: if pass != 0 { "Passed" } else { "Failed" }.into() }),
            kind: Kind::Attempt,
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
    use super::normalized_accuracy;
    #[test]
    fn converts_rizu_timing_deviation_to_normal_score() {
        assert!((normalized_accuracy(0.032).unwrap() - 68.268949).abs() < 0.001);
        assert_eq!(normalized_accuracy(0.0), Some(100.0));
        assert!(normalized_accuracy(f64::INFINITY).unwrap() < 0.001);
        assert_eq!(normalized_accuracy(-1.0), None);
    }
}
