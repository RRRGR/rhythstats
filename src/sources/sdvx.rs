use super::open_sqlite;
use crate::model::{Import, Kind, Lamp, Play, Source};
use anyhow::Result;
use std::path::{Path, PathBuf};

pub fn bundled_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_owned))
        .unwrap_or_default()
        .join("sdvx_helper")
}

pub fn launch(path: &Path) -> Result<()> {
    let selected = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(Path::new(""))
    };
    let dir = if selected.join("sdvx_helper.exe").is_file() {
        selected.to_owned()
    } else {
        bundled_dir()
    };
    let exe = dir.join("sdvx_helper.exe");
    anyhow::ensure!(exe.is_file(), "sdvx_helper.exe: {}", exe.display());
    #[cfg(windows)]
    std::process::Command::new(exe).current_dir(dir).spawn()?;
    #[cfg(unix)]
    std::process::Command::new("wine")
        .arg(exe)
        .current_dir(dir)
        .spawn()?;
    Ok(())
}

// Values follow sdvx_helper's src/classes.py. Its fourth difficulty slot
// combines MXM and the various APPEND difficulties.
fn difficulty(value: i64) -> String {
    match value {
        0 => "NOV".into(),
        1 => "ADV".into(),
        2 => "EXH".into(),
        3 => "APPEND".into(),
        _ => format!("Difficulty {value}"),
    }
}

fn lamp(value: i64) -> Option<Lamp> {
    let name = match value {
        0 => "NO PLAY",
        1 => "PLAYED",
        2 => "COMP",
        3 => "EXC-COMP",
        4 => "MAXXIVE",
        5 => "UC",
        6 => "PUC",
        _ => return None,
    };
    Some(Lamp {
        rank: value as i32,
        name: name.into(),
    })
}

pub fn read(root: &Path) -> Result<Import> {
    if root.as_os_str().is_empty() {
        return Ok(Import::default());
    }
    let path = if root.is_dir() {
        root.join("sdvx_helper.db")
    } else {
        root.to_path_buf()
    };
    if !path.exists() && root.join("sdvx_helper.exe").is_file() {
        return Ok(Import::default());
    }
    let db = open_sqlite(&path)?;
    let mut query = db.prepare(
        "SELECT id, title, difficulty, lamp, score, level, timestamp, detect_mode, exscore
         FROM personal_results ORDER BY timestamp, id",
    )?;
    let mut out = Import::default();
    for row in query.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, Option<i64>>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, Option<i64>>(7)?,
            r.get::<_, Option<i64>>(8)?,
        ))
    })? {
        let (id, title, diff, clear, score, level, at, detect, exscore) = row?;
        // Selection-screen entries record observed bests, not additional plays.
        let kind = if matches!(detect, Some(4 | 5)) {
            Kind::Attempt
        } else {
            Kind::Update
        };
        let chart = format!("{}:{title}:{diff}", title.len());
        out.plays.push(Play {
            previous_best: None,
            source: Source::Sdvx,
            id: format!("result:{id}"),
            chart,
            title,
            artist: String::new(),
            mode: difficulty(diff),
            level: level
                .filter(|v| *v > 0)
                .map_or_else(String::new, |v| v.to_string()),
            variant: String::new(),
            options: String::new(),
            at: (at > 0).then_some(at),
            score: (0..=10_000_000).contains(&score).then_some(score),
            max_score: Some(10_000_000),
            chart_score: None,
            accuracy: None,
            exscore,
            lamp: lamp(clear),
            kind,
            misses: None,
            estimated_presses: None,
            estimated_seconds: None,
            total_notes: None,
            bmz_rule: None,
            bmz_input: None,
        });
    }
    out.notices.push(
        "sdvx_helper のプレー履歴を読み込みます。選曲画面の記録はプレー回数に含めません。".into(),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_result_and_selection_records() {
        // Use a temporary on-disk database because read opens SQLite read-only.
        let path = std::env::temp_dir().join(format!("rhythstats-sdvx-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let target = rusqlite::Connection::open(&path).unwrap();
        target.execute_batch("CREATE TABLE personal_results (id INTEGER PRIMARY KEY, title TEXT, difficulty INTEGER, lamp INTEGER, score INTEGER, level INTEGER, timestamp INTEGER, detect_mode INTEGER, exscore INTEGER);
            INSERT INTO personal_results VALUES (1,'Song',3,5,9900000,18,1700000000,4,1234), (2,'Song',3,6,10000000,18,1700000001,1,NULL);").unwrap();
        drop(target);
        let imported = read(&path).unwrap();
        assert_eq!(imported.plays.len(), 2);
        assert_eq!(imported.plays[0].kind, Kind::Attempt);
        assert_eq!(imported.plays[1].kind, Kind::Update);
        assert_eq!(imported.plays[0].chart, imported.plays[1].chart);
        assert_eq!(imported.plays[0].lamp.as_ref().unwrap().name, "UC");
        assert_eq!(imported.plays[1].score, Some(10_000_000));
        assert_eq!(imported.plays[0].exscore, Some(1234));
        std::fs::remove_file(path).unwrap();
    }
}
