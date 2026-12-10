use crate::model::Source;
use anyhow::{bail, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::path::{Path, PathBuf};

/// Look up the selected chart without modifying the game's database.
/// The returned path is only available for 7-key charts with a stored path.
pub fn lookup(
    source: Source,
    root: &Path,
    sha256: &str,
    md5: &str,
) -> Result<(String, Option<PathBuf>)> {
    if sha256.is_empty() && md5.is_empty() {
        return Ok((String::new(), None));
    }
    let (db_root, table) = match source {
        Source::Beatoraja => (root.to_owned(), "song"),
        Source::Bmz => (crate::sources::bms::bmz_root(root), "charts"),
        _ => bail!("unsupported chart source"),
    };
    let db_path = db_root.join(if source == Source::Bmz {
        "library.db"
    } else {
        "songdata.db"
    });
    let db = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let mut columns = db.prepare(&format!("PRAGMA table_info({table})"))?;
    let names: Vec<String> = columns
        .query_map([], |row| row.get(1))?
        .collect::<rusqlite::Result<_>>()?;
    // BMZ versions may omit the chart path; do not fail the hash lookup in that case.
    let path_column = ["path", "file_path", "chart_path"]
        .into_iter()
        .find(|name| names.iter().any(|column| column.eq_ignore_ascii_case(name)))
        .unwrap_or("NULL");
    let path_column = if source == Source::Bmz
        && path_column == "NULL"
        && db.query_row("SELECT count(*) = 2 FROM sqlite_master WHERE type='table' AND name IN ('chart_file_links','chart_files')", [], |r| r.get::<_, bool>(0))?
    {
        "(SELECT f.path FROM chart_file_links l JOIN chart_files f ON f.id=l.chart_file_id WHERE l.chart_id=charts.id LIMIT 1)"
    } else {
        path_column
    };
    // Keep the hash indexes usable on large libraries.
    let sql = format!("SELECT COALESCE(md5,''), CAST(mode AS TEXT), {path_column} FROM {table} WHERE {{}} IN (lower(?1), upper(?1)) LIMIT 1");
    let query = |column: &str,
                 value: &str|
     -> rusqlite::Result<Option<(String, Option<String>, Option<String>)>> {
        if value.is_empty() {
            return Ok(None);
        }
        db.query_row(&sql.replace("{}", column), [value], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()
    };
    let row = match query("sha256", sha256)? {
        Some(row) => Some(row),
        None => query("md5", md5)?,
    };
    let Some((hash, mode, path)) = row else {
        return Ok((String::new(), None));
    };
    let seven_keys = mode.as_deref().is_some_and(|mode| {
        mode == "7" || mode.eq_ignore_ascii_case("7k") || mode.eq_ignore_ascii_case("7keys")
    });
    let path = path.filter(|p| seven_keys && !p.is_empty()).map(|p| {
        let p = PathBuf::from(p);
        if p.is_absolute() {
            p
        } else {
            root.join(p)
        }
    });
    Ok((hash.to_ascii_lowercase(), path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn resolves_hash_and_limits_paths_to_seven_keys() {
        let dir = std::env::temp_dir().join(format!(
            "rhythstats-lookup-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Connection::open(dir.join("songdata.db")).unwrap();
        db.execute_batch("CREATE TABLE song (sha256 TEXT, md5 TEXT, mode INTEGER, path TEXT); INSERT INTO song VALUES ('SHA','MD5',7,'songs/a.bms'),('OTHER','SECOND',14,'songs/b.bms');").unwrap();
        drop(db);
        assert_eq!(
            lookup(Source::Beatoraja, &dir, "sha", "").unwrap(),
            ("md5".into(), Some(dir.join("songs/a.bms")))
        );
        assert_eq!(
            lookup(Source::Beatoraja, &dir, "", "second").unwrap(),
            ("second".into(), None)
        );
        assert_eq!(
            lookup(Source::Beatoraja, &dir, "missing", "").unwrap(),
            (String::new(), None)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bmz_without_path_still_resolves_md5() {
        let dir = std::env::temp_dir().join(format!(
            "rhythstats-bmz-lookup-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("data")).unwrap();
        let db = Connection::open(dir.join("data/library.db")).unwrap();
        db.execute_batch("CREATE TABLE charts (id INTEGER PRIMARY KEY, sha256 TEXT, md5 TEXT, mode TEXT); INSERT INTO charts VALUES (1,'sha','MD5','7K');").unwrap();
        assert_eq!(
            lookup(Source::Bmz, &dir, "sha", "").unwrap(),
            ("md5".into(), None)
        );
        db.execute_batch(
            "CREATE TABLE chart_file_links (chart_id INTEGER, chart_file_id INTEGER);
            CREATE TABLE chart_files (id INTEGER PRIMARY KEY, path TEXT);
            INSERT INTO chart_file_links VALUES (1,42);
            INSERT INTO chart_files VALUES (42,'songs/a.bme');",
        )
        .unwrap();
        drop(db);
        assert_eq!(
            lookup(Source::Bmz, &dir, "sha", "").unwrap().1,
            Some(dir.join("songs/a.bme"))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
