//! Walkure Offline recommendation algorithm, adapted from oraja_helper (MIT).
use anyhow::{bail, Context, Result};
use flate2::read::GzDecoder;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Read, path::Path};

const STARS: [f64; 25] = [
    -1.733416, -1.267753, -1.005333, -0.773576, -0.492296, -0.295568, -0.117352, -0.024362,
    0.131138, 0.250968, 0.347091, 0.570961, 0.705563, 0.844181, 0.975833, 1.091015, 1.253882,
    1.379527, 1.630195, 1.742435, 1.901627, 2.338225, 2.641079, 2.961704, 3.991477,
];
const LAMPS: [&str; 4] = ["easy", "normal", "hard", "fullCombo"];

fn ordinal(lamp: &str) -> usize {
    match lamp {
        "failed" => 1,
        "easy" => 2,
        "normal" => 3,
        "hard" => 4,
        "fullCombo" => 5,
        _ => 0,
    }
}
fn lamp(clear: i64) -> &'static str {
    match clear {
        1..=3 => "failed",
        4 => "easy",
        5 => "normal",
        6..=7 => "hard",
        8..=10 => "fullCombo",
        _ => "",
    }
}
fn sigmoid(x: f64) -> f64 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}
fn number(v: &Value) -> Result<f64> {
    v.as_f64().context("invalid Walkure model number")
}
fn derivative(theta: f64, obs: &[(&Value, &str)]) -> Result<f64> {
    let mut total = 0.0;
    for (entry, lamp) in obs {
        let a = number(&entry["chartDiscrimination"])?;
        let mut thresholds = vec![f64::NEG_INFINITY];
        for key in LAMPS {
            thresholds.push(number(&entry["clearDifficulty"][key])?);
        }
        thresholds.push(f64::INFINITY);
        let i = ordinal(lamp);
        let upper = sigmoid(a * (theta - thresholds[i]));
        let lower = sigmoid(a * (theta - thresholds[i - 1]));
        total += (a * lower * (1.0 - lower) - a * upper * (1.0 - upper))
            / (lower - upper).max(f64::MIN_POSITIVE);
    }
    Ok(total)
}
fn estimate(obs: &[(&Value, &str)]) -> Result<(f64, f64)> {
    if obs.is_empty() {
        bail!("リコメンドモデルに一致するスコアがありません。")
    }
    if derivative(20.0, obs)? > 0.0 || derivative(-20.0, obs)? < 0.0 {
        bail!("現在のランプ分布からリコメンド値を推定できません。")
    }
    let (mut lo, mut hi) = (-20.0, 20.0);
    while hi - lo > 1e-6 {
        let mid = (lo + hi) / 2.0;
        if derivative(mid, obs)? > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let i = if hi >= STARS[24] {
        23
    } else {
        (0..24).find(|&i| hi <= STARS[i + 1]).unwrap_or(0)
    };
    let star = (i + 1) as f64 + (hi - STARS[i]) / (STARS[i + 1] - STARS[i]);
    Ok((hi, (star * 100.0).round() / 100.0))
}
fn read_gzip(path: &Path) -> Result<Value> {
    let mut s = String::new();
    GzDecoder::new(fs::File::open(path)?).read_to_string(&mut s)?;
    Ok(serde_json::from_str(&s)?)
}
fn db(path: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}
fn str_field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .with_context(|| format!("Walkure model missing {key}"))
}
fn valid_course(name: &str) -> bool {
    let Some(suffix) = name.strip_prefix("GENOCIDE 2018 ") else {
        return false;
    };
    suffix.eq_ignore_ascii_case("overjoy")
        || [
            "初段", "二段", "三段", "四段", "五段", "六段", "七段", "八段", "九段", "十段", "皆伝",
        ]
        .iter()
        .any(|d| suffix == format!("発狂{d}"))
}

type Courses = BTreeMap<String, (String, Vec<String>)>;
fn bmz_courses(
    library: &Connection,
    scores: &Connection,
    reverse: &BTreeMap<String, String>,
    lamps: &mut BTreeMap<String, &'static str>,
) -> Result<Courses> {
    let mut courses = Courses::new();
    if !crate::sources::bms::table_exists(library, "course_entries")? {
        return Ok(courses);
    }
    let mut entries = library.prepare("SELECT c.source, c.course_key, c.title, lower(e.md5), lower(coalesce(nullif(e.sha256,''),ch.sha256))
        FROM courses c JOIN course_entries e ON e.course_id=c.id LEFT JOIN charts ch ON ch.id=e.chart_id
        WHERE c.kind='dan' AND c.gauge_constraint='lr2' ORDER BY c.id,e.position")?;
    let mut groups = BTreeMap::new();
    let mut rows = entries.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(2)?;
        if !valid_course(&name) {
            continue;
        }
        let key = (row.get::<_, String>(0)?, row.get::<_, String>(1)?, name);
        let sha: Option<String> = row.get(4)?;
        let hash = row
            .get::<_, Option<String>>(3)?
            .filter(|m| !m.is_empty())
            .or_else(|| reverse.get(sha.as_ref()?).cloned());
        groups
            .entry(key)
            .or_insert_with(Vec::new)
            .push(hash.unwrap_or_default());
    }
    groups.retain(|_, hashes| hashes.len() == 4 && hashes.iter().all(|m| m.len() == 32));
    for ((_, _, name), hashes) in &groups {
        courses.insert(hashes.concat(), (name.clone(), hashes.clone()));
    }
    if groups.is_empty() || !crate::sources::bms::table_exists(scores, "course_scores")? {
        return Ok(courses);
    }
    let mut query = String::from(
        "SELECT source,course_key,title,chart_sha256s_json,clear_type FROM course_scores",
    );
    if crate::sources::bms::column(scores, "course_scores", "replay_only")? != "NULL" {
        query.push_str(" WHERE replay_only=0");
    }
    let mut stmt = scores.prepare(&query)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let key = (
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        );
        let Some(expected) = groups.get(&key) else {
            continue;
        };
        let Ok(mut shas) = serde_json::from_str::<[String; 4]>(
            &row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        ) else {
            continue;
        };
        for sha in &mut shas {
            sha.make_ascii_lowercase();
        }
        if shas
            .iter()
            .zip(expected)
            .all(|(sha, md5)| reverse.get(sha) == Some(md5))
        {
            let clear: String = row.get(4)?;
            let level = bmz_level(&clear);
            let saved = lamps.entry(shas.concat()).or_default();
            if ordinal(level) > ordinal(saved) {
                *saved = level;
            }
        }
    }
    Ok(courses)
}

fn bmz_level(clear: &str) -> &'static str {
    crate::sources::bms::bmz_lamp(clear).map_or("", |l| lamp(i64::from(l.rank)))
}

pub(crate) fn load_model(model: &Path) -> Result<Value> {
    if model.is_file() {
        read_gzip(model)
    } else {
        let mut raw = String::new();
        GzDecoder::new(&include_bytes!("../data/oraja/walkure-recommendation-model.json.gz")[..])
            .read_to_string(&mut raw)?;
        Ok(serde_json::from_str(&raw)?)
    }
}

pub fn calculate(
    model: &Path,
    root: &Path,
    profile: &str,
    source: crate::model::Source,
) -> Result<Value> {
    let model_data = load_model(model)?;
    let mut entries = model_data
        .as_array()
        .context("invalid Walkure model")?
        .clone();
    let bmz = source == crate::model::Source::Bmz;
    let root = if bmz {
        crate::sources::bms::bmz_root(root)
    } else {
        root.to_owned()
    };
    let song = db(&root.join(if bmz { "library.db" } else { "songdata.db" }))?;
    let mut mapping: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut statement = song.prepare(if bmz {
        "SELECT lower(md5),lower(sha256) FROM charts WHERE md5 IS NOT NULL AND sha256 IS NOT NULL"
    } else {
        "SELECT lower(md5), lower(sha256) FROM song WHERE md5 IS NOT NULL AND sha256 IS NOT NULL"
    })?;
    for row in statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (md5, sha) = row?;
        mapping.entry(md5).or_default().push(sha);
    }
    for shas in mapping.values_mut() {
        shas.sort();
        shas.dedup();
    }
    let score = db(&root
        .join(if bmz { "profiles" } else { "player" })
        .join(if profile.is_empty() {
            if bmz {
                "default"
            } else {
                "player1"
            }
        } else {
            profile
        })
        .join("score.db"))?;
    let mut lamps: BTreeMap<String, &str> = BTreeMap::new();
    let mut statement = score.prepare(if bmz {
        "SELECT lower(chart_sha256),clear_type FROM score_best WHERE chart_sha256 IS NOT NULL"
    } else {
        "SELECT lower(sha256), clear FROM score WHERE sha256 IS NOT NULL"
    })?;
    for row in statement.query_map([], |r| {
        let level = if bmz {
            bmz_level(&r.get::<_, Option<String>>(1)?.unwrap_or_default())
        } else {
            lamp(r.get::<_, Option<i64>>(1)?.unwrap_or_default())
        };
        Ok((r.get::<_, String>(0)?, level))
    })? {
        let (sha, l) = row?;
        if ordinal(l) > ordinal(lamps.get(&sha).copied().unwrap_or("")) {
            lamps.insert(sha, l);
        }
    }
    let mut courses: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    if !bmz {
        if let Ok(files) = fs::read_dir(root.join("table")) {
            for file in files.flatten() {
                let path = file.path();
                if path.extension().is_none_or(|x| x != "bmt") {
                    continue;
                }
                let Ok(table) = read_gzip(&path) else {
                    continue;
                };
                if !table["name"]
                    .as_str()
                    .unwrap_or("")
                    .to_uppercase()
                    .contains("NEW GENERATION")
                {
                    continue;
                }
                if let Some(rows) = table["course"].as_array() {
                    for course in rows {
                        let name = course["name"].as_str().unwrap_or("").trim();
                        if !valid_course(name)
                            || !course["constraint"]
                                .as_array()
                                .is_some_and(|c| c.iter().any(|v| v == "GAUGE_LR2"))
                        {
                            continue;
                        }
                        let hashes: Vec<_> = course["hash"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|v| v["md5"].as_str().unwrap_or("").to_lowercase())
                            .collect();
                        if hashes.len() == 4 && hashes.iter().all(|x| x.len() == 32) {
                            courses.insert(hashes.concat(), (name.to_owned(), hashes));
                        }
                    }
                }
            }
        }
    }
    let reverse: BTreeMap<_, _> = mapping
        .iter()
        .flat_map(|(md5, shas)| shas.iter().map(move |sha| (sha.clone(), md5.clone())))
        .collect();
    if bmz {
        courses = bmz_courses(&song, &score, &reverse, &mut lamps)?;
    }
    let mut course_scores: BTreeMap<String, (&str, String)> = BTreeMap::new();
    for (sha, l) in &lamps {
        if sha.len() != 256 || !sha.is_ascii() {
            continue;
        }
        let parts: Option<Vec<_>> = (0..4)
            .map(|i| reverse.get(&sha[i * 64..i * 64 + 64]).cloned())
            .collect();
        if let Some(parts) = parts {
            let key = parts.concat();
            if courses.contains_key(&key)
                && ordinal(l) > ordinal(course_scores.get(&key).map_or("", |v| v.0))
            {
                course_scores.insert(key, (*l, sha.clone()));
            }
        }
    }
    let mut matched: BTreeMap<String, &str> = BTreeMap::new();
    for entry in &mut entries {
        let md5 = str_field(entry, "md5")?.to_lowercase();
        let kind = str_field(entry, "entryType")?.to_owned();
        entry["md5"] = json!(md5);
        let (best, sha) = if kind == "chart" {
            let mut best = "";
            let mut chosen = None;
            if let Some(shas) = mapping.get(&md5) {
                chosen = shas.first().cloned();
                for sha in shas {
                    let l = lamps.get(sha).copied().unwrap_or("");
                    if ordinal(l) > ordinal(best) {
                        best = l;
                        chosen = Some(sha.clone());
                    }
                }
            }
            (best, chosen)
        } else if md5.len() >= 128 && md5.is_ascii() {
            let chain = &md5[md5.len() - 128..];
            let best = course_scores.get(chain).map_or("", |v| v.0);
            let sha = courses.get(chain).and_then(|(name, parts)| {
                let score = course_scores.get(chain).map(|v| v.1.clone()).or_else(|| {
                    parts
                        .iter()
                        .map(|m| mapping.get(m).and_then(|s| s.first()).cloned())
                        .collect::<Option<Vec<_>>>()
                        .map(|v| v.concat())
                })?;
                Some(format!(
                    "{:x}",
                    Sha256::digest(format!("{name}{score}").as_bytes())
                ))
            });
            (best, sha)
        } else {
            ("", None)
        };
        entry["_rianSha256"] = json!(sha);
        if !best.is_empty() {
            matched.insert(md5, best);
        }
    }
    let observations: Vec<_> = entries
        .iter()
        .filter_map(|e| matched.get(e["md5"].as_str()?).map(|l| (e, *l)))
        .collect();
    let (theta, star) = estimate(&observations)?;
    let mut rec = Vec::new();
    let mut reverse_rec = Vec::new();
    for entry in &entries {
        let md5 = str_field(entry, "md5")?;
        let current = matched.get(md5).copied().unwrap_or("");
        let course = entry["entryType"] == "course";
        let mut name = str_field(entry, "name")?.to_owned();
        if course {
            if let Some(rest) = name.strip_prefix("GENOSIDE 2018 段位認定 ") {
                name = format!("GENOCIDE 2018 {rest}");
            }
        }
        let summary = json!({"entryType":entry["entryType"],"name":name,"md5":md5,"sha256":entry["_rianSha256"],"difficultyTableLevels":entry.get("difficultyTableLevels").cloned().unwrap_or(json!({}))});
        for target in LAMPS.into_iter().skip(usize::from(course)) {
            if entry["clearDifficultyStarRatings"][target].is_null() {
                continue;
            }
            let probability = sigmoid(
                number(&entry["chartDiscrimination"])?
                    * (theta - number(&entry["clearDifficulty"][target])?),
            );
            let percent = (probability * 10000.0).round() / 100.0;
            if ordinal(target) > ordinal(current) && probability >= 0.2 {
                rec.push(json!({"chartEntry":summary,"currentClearLamp":if current.is_empty(){None}else{Some(current)},"targetClearLamp":target,"clearDifficultyStarRating":entry["clearDifficultyStarRatings"][target],"recommendationProbabilityPercent":percent}));
            }
            if target == current && probability < 0.5 {
                reverse_rec.push(json!({"chartEntry":summary,"clearLamp":current,"clearDifficultyStarRating":entry["clearDifficultyStarRatings"][target],"chartDiscrimination":entry["chartDiscrimination"],"recommendationProbabilityPercent":percent}));
            }
        }
    }
    rec.sort_by(|a, b| {
        b["recommendationProbabilityPercent"]
            .as_f64()
            .unwrap()
            .total_cmp(&a["recommendationProbabilityPercent"].as_f64().unwrap())
            .then_with(|| {
                a["chartEntry"]["name"]
                    .as_str()
                    .cmp(&b["chartEntry"]["name"].as_str())
            })
    });
    reverse_rec.sort_by(|a, b| {
        a["recommendationProbabilityPercent"]
            .as_f64()
            .unwrap()
            .total_cmp(&b["recommendationProbabilityPercent"].as_f64().unwrap())
            .then_with(|| {
                a["chartEntry"]["name"]
                    .as_str()
                    .cmp(&b["chartEntry"]["name"].as_str())
            })
    });
    Ok(
        json!({"generatedAt":chrono::Utc::now().timestamp(),"playerRating":{"theta":theta,"playerStarRating":star,"observationCount":observations.len()},"recommendation":rec,"reverseRecommendation":reverse_rec,"matchedScoreCount":matched.len(),"matchedCourseCount":observations.iter().filter(|(e,_)|e["entryType"]=="course").count(),"cacheHit":false}),
    )
}

pub fn write_report(dir: &Path, report: &Value) -> Result<()> {
    fs::create_dir_all(dir)?;
    let payload = serde_json::to_string(&report)?.replace("</script", "<\\/script");
    fs::write(
        dir.join("walkure_recommendations_data.js"),
        format!("window.__ORAJA_HELPER_WALKURE__ = {payload};\n"),
    )?;
    fs::write(
        dir.join("walkure_recommendations.html"),
        include_str!("../data/oraja-walkure-report.html"),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;

    #[test]
    fn bmz_active_profile_and_course_updates() {
        use crate::sources::bms;
        let root =
            std::env::temp_dir().join(format!("rhythstats-bmz-walkure-{}", std::process::id()));
        let data = root.join("data");
        fs::create_dir_all(data.join("profiles/test")).unwrap();
        fs::write(data.join("config.toml"), "active_profile = 'test'").unwrap();
        let library = Connection::open(data.join("library.db")).unwrap();
        library.execute_batch("CREATE TABLE charts (id INTEGER, md5 TEXT, sha256 TEXT);
        CREATE TABLE courses (id INTEGER,source TEXT,course_key TEXT,title TEXT,kind TEXT,gauge_constraint TEXT);
        CREATE TABLE course_entries (course_id INTEGER,position INTEGER,md5 TEXT,sha256 TEXT,chart_id INTEGER);
        INSERT INTO courses VALUES (1,'table','dan1','GENOCIDE 2018 発狂初段','dan','lr2');").unwrap();
        let mut reverse = BTreeMap::new();
        for i in 1..=4 {
            let md5 = format!("{i:032x}");
            let sha = format!("{i:064x}");
            library
                .execute(
                    "INSERT INTO charts VALUES (?1,?2,?3)",
                    rusqlite::params![i, md5, sha],
                )
                .unwrap();
            library
                .execute(
                    "INSERT INTO course_entries VALUES (1,?1,?2,'',?1)",
                    rusqlite::params![i, md5],
                )
                .unwrap();
            reverse.insert(sha, md5);
        }
        let score = Connection::open(data.join("profiles/test/score.db")).unwrap();
        assert_eq!(bms::bmz_root(&root), data);
        assert_eq!(bms::active_bmz_profile(&root).as_deref(), Some("test"));
        score.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE course_scores(source TEXT,course_key TEXT,title TEXT,chart_sha256s_json TEXT,clear_type TEXT,replay_only INTEGER);").unwrap();
        let hashes: Vec<_> = reverse.keys().collect();
        let mut lamps = BTreeMap::new();
        for (clear, replay) in [("Hard", 1), ("Normal", 0)] {
            score.execute("INSERT INTO course_scores VALUES ('table','dan1','GENOCIDE 2018 発狂初段',?1,?2,?3)",rusqlite::params![json!(hashes).to_string(),clear,replay]).unwrap();
            let reader = db(&data.join("profiles/test/score.db")).unwrap();
            bmz_courses(&library, &reader, &reverse, &mut lamps).unwrap();
            assert_eq!(lamps.len(), (1 - replay) as usize);
        }
        assert_eq!(lamps.values().next(), Some(&"normal"));
        drop(score);
        drop(library);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn symmetric_observations_match_upstream() {
        let entry = json!({"chartDiscrimination":1.0,"clearDifficulty":{"easy":-1.0,"normal":0.0,"hard":1.0,"fullCombo":2.0}});
        let (theta, _) = estimate(&[(&entry, "failed"), (&entry, "fullCombo")]).unwrap();
        assert!((theta - 0.5).abs() < 1e-5);
    }

    #[test]
    fn real_fixture_matches_upstream_when_available() {
        let root = Path::new("target/walkure-upstream/test/fixtures/beatoraja0.8.8-jre-win64");
        if !root.join("songdata.db").exists() {
            return;
        }
        let report = calculate(
            Path::new("data/oraja/walkure-recommendation-model.json.gz"),
            root,
            "player1",
            crate::model::Source::Beatoraja,
        )
        .unwrap();
        assert_eq!(report["playerRating"]["theta"], json!(0.6551933288574219));
        assert_eq!(report["playerRating"]["playerStarRating"], json!(12.63));
        assert_eq!(report["matchedScoreCount"], json!(14));
        assert_eq!(report["recommendation"].as_array().unwrap().len(), 1939);
        assert_eq!(report["reverseRecommendation"].as_array().unwrap().len(), 1);
        let original = Path::new("target/oraja-upstream/walkure_recommendations_data.js");
        if let Ok(text) = fs::read_to_string(original) {
            let payload = text
                .strip_prefix("window.__ORAJA_HELPER_WALKURE__ = ")
                .unwrap()
                .trim()
                .strip_suffix(';')
                .unwrap();
            let expected: Value = serde_json::from_str(payload).unwrap();
            assert_eq!(report["recommendation"], expected["recommendation"]);
            assert_eq!(
                report["reverseRecommendation"],
                expected["reverseRecommendation"]
            );
        }
    }

    #[test]
    fn course_and_chart_match_upstream_hashes() {
        let dir = std::env::temp_dir().join(format!("rhythstats-walkure-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let root = dir.as_path();
        fs::create_dir_all(root.join("table")).unwrap();
        fs::create_dir_all(root.join("player/player1")).unwrap();
        let md5: Vec<_> = (1..=4).map(|i| format!("{i:032x}")).collect();
        let sha: Vec<_> = (11..=14).map(|i| format!("{i:064x}")).collect();
        let chart = "f".repeat(32);
        let chain = md5.concat();
        let course = format!("{}{}", "00000000002000000000000000005190", chain);
        let entry = |hash: &str, kind: &str| json!({"entryType":kind,"name":if kind=="course"{"test course"}else{"test chart"},"difficultyTableLevels":{},"md5":hash,"chartDiscrimination":1.0,"clearDifficulty":{"easy":-1.0,"normal":0.0,"hard":1.0,"fullCombo":2.0},"clearDifficultyStarRatings":{"easy":1.0,"normal":2.0,"hard":3.0,"fullCombo":4.0}});
        let gzip = |path: &Path, value: Value| {
            let mut z = GzEncoder::new(fs::File::create(path).unwrap(), Compression::default());
            z.write_all(value.to_string().as_bytes()).unwrap();
            z.finish().unwrap();
        };
        let model = root.join("model.gz");
        gzip(
            &model,
            json!([entry(&course, "course"), entry(&chart, "chart")]),
        );
        let name = "GENOCIDE 2018 発狂初段";
        gzip(
            &root.join("table/test.bmt"),
            json!({"name":"NEW GENERATION 発狂難易度表","course":[{"name":name,"constraint":["MIRROR","GAUGE_LR2"],"hash":md5.iter().map(|m|json!({"md5":m})).collect::<Vec<_>>()}]}),
        );
        let song = Connection::open(root.join("songdata.db")).unwrap();
        song.execute("CREATE TABLE song (md5 TEXT, sha256 TEXT)", [])
            .unwrap();
        for (m, s) in md5.iter().zip(&sha) {
            song.execute("INSERT INTO song VALUES (?1,?2)", [m, s])
                .unwrap();
        }
        let chart_sha = "a".repeat(64);
        song.execute("INSERT INTO song VALUES (?1,?2)", [&chart, &chart_sha])
            .unwrap();
        let score = Connection::open(root.join("player/player1/score.db")).unwrap();
        score
            .execute("CREATE TABLE score (sha256 TEXT, clear INTEGER)", [])
            .unwrap();
        score
            .execute("INSERT INTO score VALUES (?1,6)", [sha.concat()])
            .unwrap();
        score
            .execute("INSERT INTO score VALUES (?1,1)", [&chart_sha])
            .unwrap();
        let report = calculate(&model, root, "player1", crate::model::Source::Beatoraja).unwrap();
        assert_eq!(report["matchedCourseCount"], 1);
        assert_eq!(report["matchedScoreCount"], 2);
        let course_row = report["recommendation"]
            .as_array()
            .unwrap()
            .iter()
            .chain(report["reverseRecommendation"].as_array().unwrap().iter())
            .find(|r| r["chartEntry"]["md5"] == course)
            .unwrap();
        let expected = format!(
            "{:x}",
            Sha256::digest(format!("{}{}", name, sha.concat()).as_bytes())
        );
        assert_eq!(course_row["chartEntry"]["sha256"], expected);
        drop(song);
        drop(score);
        fs::remove_dir_all(dir).unwrap();
    }
}
