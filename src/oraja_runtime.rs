use crate::{
    model::{today, Config, OrajaMode, Play, Source},
    oraja::{self, Snapshot},
    oraja_live::{Live, Pipe},
    oraja_obs::OrajaObs,
    oraja_overlay,
    worker::Data,
};
use anyhow::{Context, Result};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub fn selected(config: &Config) -> Option<(Source, &Path, &str)> {
    match config.oraja_mode {
        OrajaMode::Beatoraja => Some((
            Source::Beatoraja,
            &config.beatoraja,
            &config.beatoraja_profile,
        )),
        OrajaMode::Bmz => Some((Source::Bmz, &config.bmz, &config.bmz_profile)),
        _ => None,
    }
}

// Check the active score files between the normal full-catalog scans, including WAL commits.
#[derive(Default)]
pub struct Watch(Vec<(PathBuf, Option<(SystemTime, u64)>)>);
impl Watch {
    pub fn change(&mut self, config: &Config) -> Option<Source> {
        let (source, root, profile) = selected(config)?;
        if root.as_os_str().is_empty() {
            return None;
        }
        let (dir, names): (_, &[_]) = if source == Source::Bmz {
            (
                crate::sources::bms::bmz_root(root)
                    .join("profiles")
                    .join(if profile.is_empty() {
                        "default"
                    } else {
                        profile
                    }),
                &["score.db"],
            )
        } else {
            (
                root.join("player").join(if profile.is_empty() {
                    "player1"
                } else {
                    profile
                }),
                &["scoredatalog.db", "scorelog.db", "score.db"],
            )
        };
        let mut databases: Vec<_> = names.iter().map(|name| dir.join(name)).collect();
        if source == Source::Bmz {
            databases.push(crate::sources::bms::bmz_root(root).join("library.db"));
        }
        let stamps = databases
            .iter()
            .flat_map(|database| {
                ["", "-wal", "-journal"].map(|ext| {
                    let mut file = database.as_os_str().to_owned();
                    file.push(ext);
                    let path = PathBuf::from(file);
                    let stamp = fs::metadata(&path)
                        .ok()
                        .and_then(|m| Some((m.modified().ok()?, m.len())));
                    (path, stamp)
                })
            })
            .collect::<Vec<_>>();
        if stamps == self.0 {
            return None;
        }
        self.0 = stamps;
        Some(source)
    }
}

#[derive(Default)]
pub struct Runtime {
    selection: Option<(Source, PathBuf, String)>,
    pipe: Option<Pipe>,
    live: Live,
    obs: OrajaObs,
    report: Option<(Snapshot, Vec<Play>)>,
    day: Option<chrono::NaiveDate>,
    tables: BTreeSet<String>,
    rendered: bool,
    initialized: bool,
    walkure_job: Option<std::sync::mpsc::Receiver<anyhow::Result<serde_json::Value>>>,
    walkure_dirty: bool,
}

impl Runtime {
    pub fn finish(&mut self, dir: &Path) -> Result<()> {
        self.obs.shutdown();
        let (Some(day), Some((stats, _))) = (self.day, &self.report) else {
            return Ok(());
        };
        if day != today() || stats.today.plays == 0 {
            return Ok(());
        }
        let path = dir.join("oraja-stream.json");
        if path.is_file() {
            let settings: serde_json::Value = serde_json::from_slice(&fs::read(path)?)?;
            if settings["enable_autotweet"].as_bool() == Some(true) {
                let text = oraja_overlay::daily_summary(day, stats);
                #[cfg(windows)]
                let mut browser = {
                    let mut command = std::process::Command::new("rundll32.exe");
                    command.arg("url.dll,FileProtocolHandler");
                    command
                };
                #[cfg(target_os = "macos")]
                let mut browser = std::process::Command::new("open");
                #[cfg(target_os = "linux")]
                let mut browser = std::process::Command::new("xdg-open");
                browser.arg(oraja_overlay::intent(&text)).spawn()?;
            }
        }
        Ok(())
    }
    pub fn update(
        &mut self,
        dir: &Path,
        config: &Config,
        data: &Data,
        reload: bool,
        exited: bool,
    ) -> Result<()> {
        let selection = selected(config).map(|(s, p, n)| (s, p.to_owned(), n.to_owned()));
        let out = dir.join("oraja");
        if !self.initialized || self.selection != selection {
            *self = Self::default();
            if out.join("walkure_recommendations_data.js").exists() {
                crate::oraja_walkure::write_report(&out, &serde_json::json!({"message":"—"}))?;
            }
            if out.is_dir() {
                oraja_overlay::clear_overlay(&out)?;
            }
            self.initialized = true;
            self.selection = selection;
        }
        let Some((source, root, profile)) = &self.selection else {
            return Ok(());
        };
        anyhow::ensure!(
            !root.as_os_str().is_empty(),
            "{} のフォルダーを選択してください",
            source.label()
        );
        let mut pipe_error = None;
        if self.pipe.as_ref().is_some_and(Pipe::is_finished) {
            self.pipe = None;
        }
        if self.pipe.is_none() {
            match Pipe::open(*source) {
                Ok(pipe) => self.pipe = Some(pipe),
                Err(e) => pipe_error = Some(e),
            }
        }
        let mut records_changed = reload;
        if let Some(pipe) = &self.pipe {
            pipe.selection
                .configure(config.oraja_selection_overlay, *source, root, &out, exited);
            for event in pipe.events.try_iter() {
                if matches!(
                    event["event"].as_str(),
                    Some("song_result" | "song_play_end")
                ) {
                    self.report = None;
                    oraja::record_event(&out, *source, root, profile, &event)?;
                    records_changed = true;
                }
                if let Some(live) = Live::from_event(&event) {
                    if self.live != live {
                        self.obs.update(dir, &live.scene);
                        self.live = live;
                        self.rendered = false;
                    }
                }
            }
        }
        if exited {
            self.live = Live::default();
            self.rendered = false;
        }
        self.obs.update(dir, &self.live.scene);
        let day = today();
        if self.report.is_none() || self.day != Some(day) || records_changed {
            self.walkure_dirty |= reload || self.day.is_none();
            self.report = None;
            self.report = Some(oraja::report(
                &out,
                &data.plays,
                *source,
                day,
                root,
                profile,
            )?);
            self.day = Some(day);
            self.rendered = false;
        }
        let mut tables: BTreeSet<_> = config.history_tables.iter().cloned().collect();
        if tables.is_empty() && !config.history_table.is_empty() {
            tables.insert(config.history_table.clone());
        }
        if !self.rendered || tables != self.tables {
            let (snapshot, plays) = self.report.as_ref().expect("report loaded");
            oraja_overlay::write_overlay(
                &out,
                *source,
                plays,
                &data.charts,
                &tables,
                snapshot,
                &self.live,
            )?;
            self.tables = tables;
            self.rendered = true;
        }
        if let Some(job) = &self.walkure_job {
            match job.try_recv() {
                Ok(result) => {
                    let report =
                        result.unwrap_or_else(|e| serde_json::json!({"message":format!("{e:#}")}));
                    crate::oraja_walkure::write_report(&out, &report)?;
                    self.walkure_job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.walkure_job = None;
                    anyhow::bail!("Walkure の集計が中断されました");
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.walkure_dirty && self.walkure_job.is_none() {
            let (sender, receiver) = std::sync::mpsc::channel();
            let (root, profile, game) = (root.clone(), profile.clone(), *source);
            let model = out.join("walkure-recommendation-model.json.gz");
            std::thread::spawn(move || {
                let _ = sender.send(crate::oraja_walkure::calculate(
                    &model, &root, &profile, game,
                ));
            });
            self.walkure_job = Some(receiver);
            self.walkure_dirty = false;
        }
        if let Some(e) = self.obs.error() {
            anyhow::bail!("{e}");
        }
        if let Some(e) = pipe_error {
            return Err(e).context("oraja_helper パイプ");
        }
        Ok(())
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.obs.shutdown();
    }
}
