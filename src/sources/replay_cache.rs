use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::SystemTime,
};

type Entries = HashMap<PathBuf, (u64, SystemTime, (u64, u64))>;
struct Cache {
    entries: Entries,
    dirty: bool,
}
static OSU: OnceLock<Mutex<Cache>> = OnceLock::new();
static RIZU: OnceLock<Mutex<Cache>> = OnceLock::new();

#[derive(Clone, Copy)]
pub enum Game {
    Osu,
    Rizu,
}

impl Game {
    fn filename(self) -> &'static str {
        match self {
            Self::Osu => "osu-replays.json",
            Self::Rizu => "rizu-replays.json",
        }
    }
    fn cache(self) -> &'static Mutex<Cache> {
        let cell = match self {
            Self::Osu => &OSU,
            Self::Rizu => &RIZU,
        };
        cell.get_or_init(|| {
            Mutex::new(Cache {
                entries: fs::read(crate::worker::data_dir().join(self.filename()))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or_default(),
                dirty: false,
            })
        })
    }
    pub fn get(
        self,
        path: &Path,
        decode: impl FnOnce(&[u8]) -> Option<(u64, u64)>,
    ) -> Option<(u64, u64)> {
        let meta = path.metadata().ok()?;
        let modified = meta.modified().ok()?;
        if let Some(stats) = self
            .cache()
            .lock()
            .ok()?
            .entries
            .get(path)
            .filter(|(len, time, _)| *len == meta.len() && *time == modified)
            .map(|(_, _, stats)| *stats)
        {
            return Some(stats);
        }
        let data = fs::read(path).ok()?;
        let stats = decode(&data)?;
        let mut cache = self.cache().lock().ok()?;
        cache
            .entries
            .insert(path.to_owned(), (meta.len(), modified, stats));
        cache.dirty = true;
        Some(stats)
    }
    pub fn save(self) {
        if let Ok(mut cache) = self.cache().lock() {
            if !cache.dirty {
                return;
            }
            let dir = crate::worker::data_dir();
            if let Ok(bytes) = serde_json::to_vec(&cache.entries) {
                let path = dir.join(self.filename());
                let staging = path.with_extension("json.new");
                if fs::create_dir_all(&dir)
                    .and_then(|_| fs::write(&staging, bytes))
                    .and_then(|_| fs::rename(&staging, &path))
                    .is_ok()
                {
                    cache.dirty = false;
                }
            }
        }
    }
}
