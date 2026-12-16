use crate::model::{Config, SdvxMode, Source};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use walkdir::WalkDir;

// Bump when import semantics change, so cached results from older versions are refreshed.
const VERSION: &str = "import-inputs-v2";

struct Stamp(Sha256);

impl Stamp {
    fn new() -> Self {
        let mut hash = Sha256::new();
        hash.update(VERSION.as_bytes());
        Self(hash)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.0.update((bytes.len() as u64).to_le_bytes());
        self.0.update(bytes);
    }

    fn path(&mut self, path: &Path) -> Option<()> {
        self.bytes(path.as_os_str().as_encoded_bytes());
        let meta = match fs::metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.bytes(b"missing");
                return Some(());
            }
            Err(_) => return None,
        };
        self.bytes(if meta.is_dir() {
            b"dir"
        } else if meta.is_file() {
            b"file"
        } else {
            return None;
        });
        self.bytes(&meta.len().to_le_bytes());
        let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        self.bytes(&modified.as_secs().to_le_bytes());
        self.bytes(&modified.subsec_nanos().to_le_bytes());
        Some(())
    }

    fn sqlite(&mut self, path: &Path) -> Option<()> {
        self.path(path)?;
        // SQLite updates the database header change counter on a rollback-mode commit.
        if path.is_file() {
            let mut header = [0; 100];
            let n = fs::File::open(path).ok()?.read(&mut header).ok()?;
            self.bytes(&header[..n]);
        }
        for suffix in ["-wal", "-journal"] {
            let mut name = path.as_os_str().to_os_string();
            name.push(suffix);
            let sidecar = PathBuf::from(name);
            self.path(&sidecar)?;
            if sidecar.is_file() {
                let mut file = fs::File::open(&sidecar).ok()?;
                let mut head = [0; 64];
                let n = file.read(&mut head).ok()?;
                self.bytes(&head[..n]);
                let len = file.metadata().ok()?.len();
                file.seek(SeekFrom::Start(len.saturating_sub(64))).ok()?;
                let n = file.read(&mut head).ok()?;
                self.bytes(&head[..n]);
            }
        }
        Some(())
    }

    fn files(
        &mut self,
        root: &Path,
        mut include: impl FnMut(&Path) -> bool,
        mut add: impl FnMut(&mut Self, &Path) -> Option<()>,
    ) -> Option<()> {
        self.bytes(root.as_os_str().as_encoded_bytes());
        if !root.try_exists().ok()? {
            self.bytes(b"missing");
            return Some(());
        }
        for entry in WalkDir::new(root).sort_by_file_name().min_depth(1) {
            let entry = entry.ok()?;
            if entry.file_type().is_symlink() {
                return None;
            }
            if entry.file_type().is_file() && include(entry.path()) {
                self.path(entry.path())?;
                add(self, entry.path())?;
            }
        }
        Some(())
    }

    fn finish(self) -> String {
        format!("{:x}", self.0.finalize())
    }
}

fn extension(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
}

fn catalog_inputs(stamp: &mut Stamp, source: Source, root: &Path) -> Option<()> {
    match source {
        Source::Bmz => stamp.sqlite(&root.join("library.db")),
        Source::Beatoraja => {
            stamp.sqlite(&root.join("songdata.db"))?;
            stamp.files(
                &root.join("table"),
                |p| extension(p, "bmt") || extension(p, "json"),
                |_, _| Some(()),
            )?;
            stamp.files(
                &root.join("course"),
                |p| extension(p, "json"),
                |_, _| Some(()),
            )
        }
        _ => None,
    }
}

pub fn catalog(source: Source, root: &Path) -> Option<String> {
    let mut stamp = Stamp::new();
    catalog_inputs(&mut stamp, source, root)?;
    Some(stamp.finish())
}

pub fn source(config: &Config, source: Source) -> Option<String> {
    let mut stamp = Stamp::new();
    stamp.bytes(format!("{source:?}").as_bytes());
    match source {
        Source::Bmz => {
            let root = super::bms::bmz_root(&config.bmz);
            catalog_inputs(&mut stamp, source, &root)?;
            let profile = root
                .join("profiles")
                .join(super::bms::profile_or(&config.bmz_profile, "default"));
            stamp.files(
                &profile,
                |p| {
                    ![
                        "score.db",
                        "score.db-shm",
                        "score.db-wal",
                        "score.db-journal",
                    ]
                    .iter()
                    .any(|file| p == profile.join(file))
                },
                |_, _| Some(()),
            )?;
            stamp.sqlite(&profile.join("score.db"))?;
        }
        Source::Beatoraja => {
            let root = &config.beatoraja;
            catalog_inputs(&mut stamp, source, root)?;
            let profile = root
                .join("player")
                .join(super::bms::profile_or(&config.beatoraja_profile, "player1"));
            for name in ["score.db", "scoredatalog.db", "scorelog.db"] {
                stamp.sqlite(&profile.join(name))?;
            }
        }
        Source::Ksm => {
            if !super::ksm::valid_profile(&config.ksm_profile) {
                return None;
            }
            let scores = config.ksm.join("score").join(&config.ksm_profile);
            stamp.files(
                &scores,
                |p| extension(p, "ksc"),
                |stamp, p| {
                    let chart = config
                        .ksm
                        .join("songs")
                        .join(p.strip_prefix(&scores).ok()?)
                        .with_extension("ksh");
                    stamp.path(&chart)?;
                    if let Some(base) = super::ksm::auxiliary_base(&chart) {
                        stamp.path(&base)?;
                    }
                    Some(())
                },
            )?;
        }
        Source::Osu => {
            stamp.bytes(b"mania-score-v2-accuracy");
            let root = if config
                .osu
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("Screenshots"))
            {
                config.osu.parent()?
            } else {
                &config.osu
            };
            stamp.path(&root.join("osu!.db"))?;
            stamp.path(&root.join("scores.db"))?;
            stamp.files(
                &root.join("Data").join("r"),
                |p| extension(p, "osr"),
                |_, _| Some(()),
            )?;
        }
        Source::Rizu => {
            stamp.bytes(b"converted-mode-v1");
            stamp.bytes(b"chart-score-v1");
            let path = if config.rizu.is_file() {
                config.rizu.clone()
            } else {
                config.rizu.join("userdata").join("data.db")
            };
            stamp.sqlite(&path)?;
            stamp.files(&path.parent()?.join("replays"), |_| true, |_, _| Some(()))?;
        }
        Source::Etterna => {
            stamp.bytes(&[u8::from(config.etterna_local_time)]);
            if !config.etterna.as_os_str().is_empty() {
                let profile =
                    super::etterna::profile_dir(&config.etterna, &config.etterna_profile)?;
                stamp.path(&profile.join("Etterna.xml"))?;
                stamp.path(&profile.join("Etterna.xml.gz"))?;
                stamp.sqlite(&super::etterna::cache_path(&config.etterna))?;
            }
        }
        Source::Sdvx if config.sdvx_mode == SdvxMode::Helper => {
            let path = if config.sdvx_path.is_dir() {
                config.sdvx_path.join("sdvx_helper.db")
            } else {
                config.sdvx_path.clone()
            };
            stamp.sqlite(&path)?;
        }
        // Capture and live recognition depend on process and screen state.
        Source::Djmax | Source::Sdvx => return None,
    }
    Some(stamp.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temporary_dir() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "rhythstats-fingerprint-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn detects_catalog_and_sqlite_sidecar_changes() {
        let root = temporary_dir();
        fs::write(root.join("songdata.db"), b"db").unwrap();
        let before = catalog(Source::Beatoraja, &root).unwrap();
        assert_eq!(before, catalog(Source::Beatoraja, &root).unwrap());
        fs::write(root.join("songdata.db-wal"), b"wal").unwrap();
        let with_wal = catalog(Source::Beatoraja, &root).unwrap();
        assert_ne!(before, with_wal);
        fs::create_dir(root.join("table")).unwrap();
        fs::write(root.join("table").join("test.bmt"), b"table").unwrap();
        assert_ne!(with_wal, catalog(Source::Beatoraja, &root).unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ksm_checks_only_charts_referenced_by_the_score_profile() {
        let root = temporary_dir();
        let config = Config {
            ksm: root.clone(),
            ksm_profile: "test".into(),
            ..Config::default()
        };
        let scores = root.join("score/test");
        let songs = root.join("songs");
        fs::create_dir_all(&scores).unwrap();
        fs::create_dir_all(&songs).unwrap();
        fs::write(scores.join("chart_additional.ksc"), "score").unwrap();
        let before = source(&config, Source::Ksm).unwrap();
        fs::write(songs.join("other.ksh"), "unplayed").unwrap();
        assert_eq!(before, source(&config, Source::Ksm).unwrap());
        fs::write(songs.join("chart.ksh"), "fallback metadata").unwrap();
        assert_ne!(before, source(&config, Source::Ksm).unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn detects_replay_additions_and_keeps_live_sources_dynamic() {
        let root = temporary_dir();
        let mut config = Config::default();
        config.osu = root.clone();
        let before = source(&config, Source::Osu).unwrap();
        fs::create_dir_all(root.join("Data").join("r")).unwrap();
        fs::write(root.join("Data").join("r").join("a.osr"), b"replay").unwrap();
        assert_ne!(before, source(&config, Source::Osu).unwrap());
        assert!(source(&config, Source::Djmax).is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
