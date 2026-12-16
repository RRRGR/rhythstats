use crate::{
    model::{Chart, Config, Import, Kind, Play, SdvxMode, Source},
    sources::{bms, djmax, etterna, ksm, ksm_capture, osu, rizu, sdvx, sdvx_capture},
    store::Store,
};
use anyhow::{Context, Result};
use chrono::Utc;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

pub enum Command {
    Refresh,
    Configure(Box<Config>),
    Shutdown,
    ImportSdvx,
    ImportOraja {
        source: Source,
        root: PathBuf,
        profile: String,
        dir: PathBuf,
    },
}

#[derive(Clone, Default)]
pub struct Data {
    pub activity: Arc<crate::activity::ActivityIndex>,
    pub plays: Arc<[Play]>,
    pub charts: Arc<[Chart]>,
    pub status: BTreeMap<Source, Status>,
    pub running: BTreeSet<Source>,
    pub loading: bool,
    pub review: bool,
    pub error: Option<String>,
}

#[derive(Clone, Default)]
pub struct Status {
    pub records: usize,
    pub charts: usize,
    pub notices: Vec<String>,
    pub error: Option<String>,
}

pub fn data_dir() -> PathBuf {
    if let Some(directory) = std::env::var_os("RHYTHSTATS_DATA_DIR") {
        return directory.into();
    }
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("RhythStats")
}

pub fn load_config() -> (Config, bool) {
    match fs::read(data_dir().join("config.json")) {
        Ok(bytes) => (parse_config(&bytes).unwrap_or_default(), false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            (Config::detect_defaults(), true)
        }
        Err(_) => (Config::default(), false),
    }
}

fn parse_config(bytes: &[u8]) -> Option<Config> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let mut config: Config = serde_json::from_value(value.clone()).ok()?;
    if value.get("sdvx_mode").is_none() {
        if let Some(dir) = value.get("sdvx_helper_dir").and_then(|v| v.as_str()) {
            config.sdvx_mode = SdvxMode::Helper;
            if value.get("sdvx_path").is_none() {
                config.sdvx_path = dir.into();
            }
        } else {
            config.sdvx_mode = SdvxMode::Capture;
        }
    }
    Some(config)
}

pub fn save_config(config: &Config) -> Result<()> {
    save_config_in(&data_dir(), config)
}

fn save_config_in(dir: &std::path::Path, config: &Config) -> Result<()> {
    fs::create_dir_all(dir)?;
    let saved = dir.join("config.json");
    if let Some(error) = config_read_error(&saved) {
        anyhow::bail!("{error}");
    }
    let staging = dir.join(format!("config.{}.new.json", std::process::id()));
    fs::write(&staging, serde_json::to_vec_pretty(config)?)?;
    fs::rename(staging, saved)?;
    Ok(())
}

fn config_read_error(path: &std::path::Path) -> Option<String> {
    match fs::read(path) {
        Ok(bytes) if parse_config(&bytes).is_some() => None,
        Ok(_) => Some(format!("設定ファイルを読み込めません: {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => Some(format!("{}: {error}", path.display())),
    }
}

fn scope(config: &Config, source: Source) -> String {
    let (path, detail) = match source {
        Source::Bmz => (&config.bmz, config.bmz_profile.clone()),
        Source::Beatoraja => (&config.beatoraja, config.beatoraja_profile.clone()),
        Source::Ksm => (&config.ksm, config.ksm_profile.clone()),
        Source::Osu => (&config.osu, String::new()),
        Source::Djmax => (&config.djmax, String::new()),
        Source::Rizu => (&config.rizu, String::new()),
        Source::Etterna => (&config.etterna, config.etterna_profile.clone()),
        Source::Sdvx => (&config.sdvx_path, String::new()),
    };
    format!(
        "{source:?}:{}:{detail}",
        path.to_string_lossy()
            .trim_end_matches(['/', '\\'])
            .to_lowercase()
    )
}

fn read_source(
    config: &Config,
    source: Source,
    djmax: &mut djmax::Tracker,
    running: bool,
    force: bool,
) -> Result<Import> {
    match source {
        Source::Bmz if config.bmz.as_os_str().is_empty() => Ok(Import::default()),
        Source::Beatoraja if config.beatoraja.as_os_str().is_empty() => Ok(Import::default()),
        Source::Ksm if config.ksm.as_os_str().is_empty() => Ok(Import::default()),
        Source::Osu if config.osu.as_os_str().is_empty() => Ok(Import::default()),
        Source::Rizu if config.rizu.as_os_str().is_empty() => Ok(Import::default()),
        Source::Etterna if config.etterna.as_os_str().is_empty() => Ok(Import::default()),
        Source::Sdvx if config.sdvx_path.as_os_str().is_empty() => Ok(Import::default()),
        Source::Bmz => bms::bmz_with_refresh(&config.bmz, &config.bmz_profile, force),
        Source::Beatoraja => {
            bms::beatoraja_with_refresh(&config.beatoraja, &config.beatoraja_profile, force)
        }
        Source::Ksm => ksm::read(&config.ksm, &config.ksm_profile),
        Source::Osu => osu::read(&config.osu),
        Source::Djmax => djmax.scan(
            &config.djmax,
            &config.djmax_screenshots,
            running && config.djmax_capture,
        ),
        Source::Rizu => rizu::read(&config.rizu),
        Source::Etterna => etterna::read(
            &config.etterna,
            &config.etterna_profile,
            config.etterna_local_time,
        ),
        Source::Sdvx if config.sdvx_mode == SdvxMode::Helper => sdvx::read(&config.sdvx_path),
        Source::Sdvx => Ok(Import::default()),
    }
}

fn refresh_difficulty_tables(config: &Config) -> Receiver<Vec<String>> {
    let ksm = !config.ksm.as_os_str().is_empty();
    let config = config.clone();
    let (output, result) = mpsc::channel();
    if ksm {
        let output = output.clone();
        std::thread::spawn(move || {
            let errors = ksm::refresh_table()
                .err()
                .map(|error| format!("K-Shoot MANIA OS/US v5: {error:#}"))
                .into_iter()
                .collect();
            let _ = output.send(errors);
        });
    }
    std::thread::spawn(move || {
        let _ = output.send(bms::refresh_tables(&config));
    });
    result
}

// The helper and our capture can observe the same result a few seconds apart.
// Match attempts one-to-one so repeated plays of one chart remain distinct.
fn combine_sdvx(imported: &mut Vec<Play>, captured: Vec<Play>) {
    let mut timestamps = BTreeMap::<_, BTreeSet<_>>::new();
    for (i, play) in imported
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kind == Kind::Attempt)
    {
        if let Some(at) = play.at {
            timestamps
                .entry((play.chart.clone(), play.score))
                .or_default()
                .insert((at, i));
        }
    }
    for play in captured {
        if play.kind != Kind::Attempt {
            imported.push(play);
            continue;
        }
        if let Some((at, choices)) = play
            .at
            .zip(timestamps.get_mut(&(play.chart.clone(), play.score)))
        {
            let nearest = choices
                .range((at.saturating_sub(10), 0)..=(at.saturating_add(10), usize::MAX))
                .min_by_key(|(t, _)| t.abs_diff(at))
                .copied();
            if let Some(entry) = nearest {
                choices.remove(&entry);
                continue;
            }
        }
        imported.push(play);
    }
}

// Compare native launchers and Windows game names against one list.
pub(crate) fn game_name(name: &str) -> String {
    let mut name = name.to_lowercase();
    if cfg!(unix) && !name.ends_with(".exe") {
        name.push_str(".exe");
    }
    name
}

fn process_sources(system: &mut System, config: &Config) -> BTreeSet<Source> {
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_cmd(UpdateKind::OnlyIfNotSet),
    );
    system
        .processes()
        .values()
        .filter_map(|process| {
            let name = game_name(&process.name().to_string_lossy());
            // Linux truncates comm to 15 bytes. Wine can also expose its own
            // loader as the executable and the game as argv[0].
            #[cfg(unix)]
            let name = {
                let native = process.exe().and_then(|exe| exe.file_name());
                let argv = process
                    .cmd()
                    .first()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.rsplit(['/', '\\']).next())
                    .filter(|s| s.to_ascii_lowercase().ends_with(".exe"));
                if let Some(game) = argv {
                    game_name(game)
                } else if process.name().len() >= 15 {
                    native
                        .map(|s| game_name(&s.to_string_lossy()))
                        .unwrap_or(name)
                } else {
                    name
                }
            };
            if !config.sdvx_exe.as_os_str().is_empty()
                && ((cfg!(unix)
                    && process.cmd().iter().take(2).any(|s| {
                        sdvx_capture::same_executable(std::path::Path::new(s), &config.sdvx_exe)
                    }))
                    || process
                        .exe()
                        .is_some_and(|exe| sdvx_capture::same_executable(exe, &config.sdvx_exe)))
            {
                return Some(Source::Sdvx);
            }
            match name.as_str() {
                "bmz-player.exe" => Some(Source::Bmz),
                "beatoraja.exe" | "lr2oraja.exe" => Some(Source::Beatoraja),
                "ksm-enhanced-vertical.exe" | "ksm-enhanced.exe" | "kshootmania.exe" => {
                    Some(Source::Ksm)
                }
                "osu!.exe" => Some(Source::Osu),
                "djmax respect v.exe" => Some(Source::Djmax),
                "rizu.exe" | "soundsphere.exe" => Some(Source::Rizu),
                "etterna.exe" if cfg!(unix) && !config.etterna.as_os_str().is_empty() => {
                    Some(Source::Etterna)
                }
                "etterna.exe" if !config.etterna.as_os_str().is_empty() => process
                    .exe()
                    .is_some_and(|exe| {
                        sdvx_capture::same_executable(
                            exe,
                            &config.etterna.join("Program").join("Etterna.exe"),
                        ) || sdvx_capture::same_executable(exe, &config.etterna.join("Etterna.exe"))
                    })
                    .then_some(Source::Etterna),
                "love.exe" | "lovec.exe" => process
                    .exe()
                    .is_some_and(|exe| {
                        !config.rizu.as_os_str().is_empty() && exe.starts_with(&config.rizu)
                    })
                    .then_some(Source::Rizu),
                "java.exe" | "javaw.exe" => {
                    let beneath = !config.beatoraja.as_os_str().is_empty()
                        && process
                            .exe()
                            .is_some_and(|exe| exe.starts_with(&config.beatoraja));
                    let named = process.cmd().iter().any(|arg| {
                        let arg = arg.to_string_lossy().to_lowercase();
                        arg.contains("beatoraja.jar")
                            || arg.contains("lr2oraja.jar")
                            || arg.contains("bms.player.beatoraja")
                    });
                    (beneath || named).then_some(Source::Beatoraja)
                }
                _ => None,
            }
        })
        .collect()
}

pub fn start(config: Config) -> (Sender<Command>, Receiver<Data>, std::thread::JoinHandle<()>) {
    // Finish initial setup before edits can also write config.json.
    let settings = data_dir().join("config.json");
    let mut config_error = config_read_error(&settings);
    if matches!(settings.try_exists(), Ok(false)) {
        if let Err(error) = save_config(&config) {
            config_error = Some(config.language.format(
                "設定を保存できません: {error}",
                &[("error", &format!("{error:#}"))],
            ));
        }
    }
    let (commands, input) = mpsc::channel();
    let (output, events) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        if let Err(error) = run(config, config_error, &input, &output) {
            let _ = output.send(Data {
                error: Some(format!("{error:#}")),
                ..Data::default()
            });
        }
    });
    (commands, events, thread)
}

// Record an input stamp with the records it describes. If a game writes during the
// import, keep the imported data and retry the source on the next scan.
fn import_source(
    store: &mut Store,
    config: &Config,
    source: Source,
    now: i64,
    watching_ksm: bool,
    force: bool,
    read: impl FnOnce(bool) -> Result<Import>,
) -> Result<(bool, Vec<String>)> {
    let source_scope = scope(config, source);
    let before = crate::sources::fingerprint::source(config, source);
    if !force {
        if let Some(stamp) = &before {
            if let Some(notices) = store.cached_notices(&source_scope, stamp)? {
                return Ok((false, notices));
            }
        }
    }
    let mut import = read(force)?;
    if matches!(source, Source::Djmax | Source::Sdvx)
        && import.plays.is_empty()
        && import.charts.is_empty()
    {
        return Ok((false, import.notices));
    }
    let after = crate::sources::fingerprint::source(config, source);
    if before.is_some() && before != after {
        import.incomplete = true;
    }
    let stable = before.filter(|stamp| !import.incomplete && after.as_ref() == Some(stamp));
    let changed = store.merge_checked(
        &source_scope,
        source,
        &import,
        now,
        watching_ksm,
        stable.as_deref(),
    )?;
    Ok((changed, import.notices))
}

fn capture_scope(config: &Config) -> String {
    format!(
        "SdvxCapture:{}",
        config.sdvx_screenshots.to_string_lossy().to_lowercase()
    )
}

fn changed_record_scopes(current: &Config, updated: &Config) -> BTreeSet<Source> {
    Source::ALL
        .into_iter()
        .filter(|&source| {
            scope(current, source) != scope(updated, source)
                || (source == Source::Sdvx && capture_scope(current) != capture_scope(updated))
                || (source == Source::Etterna
                    && current.etterna_local_time != updated.etterna_local_time)
        })
        .collect()
}

type SavedSources = BTreeMap<Source, (Vec<Play>, Vec<Chart>)>;

// Cache deserialized records per source. Only committed writes invalidate a
// source; configuration changes clear the cache before loading the new scopes.
fn load_saved(
    store: &Store,
    config: &Config,
    data: &mut Data,
    saved: &mut SavedSources,
) -> Result<()> {
    let capture_scope = capture_scope(config);
    let mut all_plays = Vec::new();
    let mut all_charts = Vec::new();
    for source in Source::ALL {
        let state = data.status.entry(source).or_default();
        if let std::collections::btree_map::Entry::Vacant(entry) = saved.entry(source) {
            match store.load(&scope(config, source)) {
                Ok((mut plays, charts)) => {
                    if source == Source::Sdvx && !config.sdvx_screenshots.as_os_str().is_empty() {
                        match store.load(&capture_scope) {
                            Ok((mut captured, _)) => {
                                // Historical selection observations were saved as
                                // Update. Keep their bests without inventing an achievement.
                                for play in &mut captured {
                                    if play.kind == Kind::Update {
                                        play.kind = Kind::Snapshot;
                                    }
                                }
                                combine_sdvx(&mut plays, captured);
                            }
                            Err(e) => {
                                state.error = Some(format!("{e:#}"));
                                // Retry on the next load rather than caching an
                                // incomplete source.
                                state.records = plays.len();
                                state.charts = charts.len();
                                all_plays.extend(plays);
                                all_charts.extend(charts);
                                continue;
                            }
                        }
                    }
                    if source == Source::Djmax {
                        djmax::deduplicate_observations(&mut plays);
                    }
                    entry.insert((plays, charts));
                }
                Err(error) => {
                    state.error = Some(format!("{error:#}"));
                    continue;
                }
            }
        }
        if let Some((plays, charts)) = saved.get(&source) {
            state.records = plays.len();
            state.charts = charts.len();
            all_plays.extend(plays.iter().cloned());
            all_charts.extend(charts.iter().cloned());
        }
    }
    if config.bmz.as_os_str().is_empty() && config.beatoraja.as_os_str().is_empty() {
        all_charts.extend(bms::default_charts());
    }
    all_plays.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
    let bms_activity = store.player_activity(&scope(config, Source::Beatoraja))?;
    data.activity = Arc::new(crate::activity::ActivityIndex::build(
        &all_plays,
        bms_activity,
    ));
    data.plays = all_plays.into();
    data.charts = all_charts.into();
    Ok(())
}

fn run(
    mut config: Config,
    mut config_error: Option<String>,
    commands: &Receiver<Command>,
    output: &Sender<Data>,
) -> Result<()> {
    let dir = data_dir();
    fs::create_dir_all(&dir).with_context(|| format!("保存先: {}", dir.display()))?;
    let mut store = Store::open(&dir.join("records.sqlite3"))?;
    let mut system = System::new();
    let mut hotkey = crate::sources::sdvx_hotkey::Hotkey::default();
    let mut stream = None::<crate::sdvx_stream::Stream>;
    let mut tracker = djmax::Tracker::default();
    let mut ksm_tracker = ksm_capture::Tracker::default();
    let mut ksm_capture_error = None;
    let mut ksm_baselined = false;
    let mut sdvx_tracker = sdvx_capture::Tracker::default();
    let mut data = Data::default();
    let mut saved = SavedSources::new();
    let mut load_scope = true;
    let mut force = false;
    let mut previous = BTreeSet::new();
    let mut pending_review = BTreeMap::<Source, u8>::new();
    let mut last_full_scan = None::<Instant>;
    let mut next_scan = true;
    let mut changed_sources = BTreeSet::new();
    let mut table_refresh_requested = true;
    let mut table_refresh = None::<Receiver<Vec<String>>>;
    let mut table_errors = Vec::new();
    let mut oraja = crate::oraja_runtime::Runtime::default();
    let mut oraja_watch = crate::oraja_runtime::Watch::default();
    let mut oraja_error = None;
    let mut overlay_key = None;
    let mut overlay_error = None;
    let mut pending_command = None;
    let mut config_changed = false;
    loop {
        let mut reload = false;
        if let Some(receiver) = &table_refresh {
            match receiver.try_recv() {
                Ok(errors) => {
                    table_errors.extend(errors);
                    changed_sources.extend([Source::Bmz, Source::Beatoraja, Source::Ksm]);
                    force = true;
                    reload = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => table_refresh = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if table_refresh_requested && table_refresh.is_none() {
            table_refresh_requested = false;
            table_refresh = Some(refresh_difficulty_tables(&config));
            table_errors.clear();
        }
        if load_scope {
            saved.clear();
            load_saved(&store, &config, &mut data, &mut saved)?;
            load_scope = false;
            overlay_key = None;
            data.loading = true;
            if output.send(data.clone()).is_err() {
                break;
            }
        }
        if config.sdvx_mode == SdvxMode::Capture {
            hotkey.configure(&config.sdvx_exe, &config.sdvx_screenshots);
        } else {
            hotkey.configure(std::path::Path::new(""), std::path::Path::new(""));
            stream = None;
        }
        let running = process_sources(&mut system, &config);
        for source in previous.difference(&running) {
            // A successful read may precede the game's final write.
            pending_review.insert(*source, 6);
        }
        let oraja_changed = oraja_watch.change(&config);
        if let Some(source) = oraja_changed {
            changed_sources.insert(source);
        }
        let mut review = false;
        let periodic = last_full_scan.is_none_or(|at| at.elapsed() >= Duration::from_secs(30));
        if next_scan || periodic {
            last_full_scan = Some(Instant::now());
        }
        let now = Utc::now().timestamp();
        let mut changed = next_scan
            || !changed_sources.is_empty()
            || running != previous
            || std::mem::take(&mut config_changed);
        let checking = next_scan
            || !changed_sources.is_empty()
            || !pending_review.is_empty()
            || (periodic && (!running.is_empty() || !config.sdvx_path.as_os_str().is_empty()));
        if checking && !data.loading {
            data.loading = true;
            if output.send(data.clone()).is_err() {
                break;
            }
        }
        for source in Source::ALL {
            if source != Source::Djmax
                && !next_scan
                && !changed_sources.contains(&source)
                && !pending_review.contains_key(&source)
                && !(periodic
                    && (running.contains(&source)
                        || (source == Source::Sdvx && !config.sdvx_path.as_os_str().is_empty())))
            {
                continue;
            }
            // Attribute a saved best to this session only after reading its baseline.
            // KSM may finish writing its score file as the process exits.
            let watching_ksm = source == Source::Ksm
                && ksm_baselined
                && (running.contains(&source) || pending_review.contains_key(&source));
            let result = import_source(
                &mut store,
                &config,
                source,
                now,
                watching_ksm,
                force,
                |force| {
                    read_source(
                        &config,
                        source,
                        &mut tracker,
                        running.contains(&source),
                        force,
                    )
                },
            )
            .map(|(updated, notices)| {
                reload |= updated;
                if updated {
                    saved.remove(&source);
                }
                if source == Source::Ksm {
                    ksm_baselined = true;
                }
                notices
            });
            if let Some(remaining) = pending_review.get_mut(&source) {
                *remaining -= 1;
                if *remaining == 0 {
                    pending_review.remove(&source);
                    review = true;
                }
            }
            let state = data.status.entry(source).or_default();
            match result {
                Ok(notices) => {
                    if source == Source::Djmax {
                        tracker.acknowledge();
                    }
                    changed |= state.error.is_some();
                    state.error = None;
                    if source != Source::Djmax || !notices.is_empty() {
                        changed |= notices != state.notices;
                        state.notices = notices;
                    }
                }
                Err(error) => {
                    let error = format!("{error:#}");
                    changed |= state.error.as_ref() != Some(&error);
                    state.error = Some(error);
                }
            }
        }
        let capture = ksm_tracker
            .scan(
                &config.ksm,
                config.ksm_capture && running.contains(&Source::Ksm),
                &data.charts,
            )
            .and_then(|()| {
                if let Some(play) = &ksm_tracker.pending {
                    if store.record_attempt(&scope(&config, Source::Ksm), play)? {
                        reload = true;
                        saved.remove(&Source::Ksm);
                    }
                    ksm_tracker.pending = None;
                }
                Ok(())
            });
        let error = capture.err().map(|e| format!("K-Shoot MANIA: {e:#}"));
        changed |= error != ksm_capture_error;
        ksm_capture_error = error;
        let capture_scope = capture_scope(&config);
        if config.sdvx_mode == SdvxMode::Capture && !config.sdvx_screenshots.as_os_str().is_empty()
        {
            let capture = sdvx_tracker.scan(
                &config.sdvx_exe,
                &config.sdvx_screenshots,
                running.contains(&Source::Sdvx),
            );
            let result = capture.and_then(|import| {
                if !import.plays.is_empty() {
                    if store.merge(&capture_scope, Source::Sdvx, &import, now, false)? {
                        reload = true;
                        saved.remove(&Source::Sdvx);
                    }
                }
                sdvx_tracker.acknowledge();
                Ok(import.notices)
            });
            let state = data.status.entry(Source::Sdvx).or_default();
            match result {
                Ok(notices) => {
                    for notice in notices {
                        if !state.notices.contains(&notice) {
                            state.notices.push(notice);
                            changed = true;
                        }
                    }
                }
                Err(e) => {
                    state.error = Some(format!("{e:#}"));
                    changed = true;
                }
            }
        }
        if let Some(error) = hotkey.error() {
            data.status.entry(Source::Sdvx).or_default().error = Some(error);
            changed = true;
        }
        if reload {
            load_saved(&store, &config, &mut data, &mut saved)?;
        }
        if config.sdvx_mode == SdvxMode::Capture && !sdvx_tracker.has_pending() {
            stream.get_or_insert_with(Default::default).update(
                sdvx_tracker.stage.as_deref(),
                sdvx_tracker.now_playing.as_deref(),
                sdvx_tracker.last_result.take().as_ref(),
                &data.plays,
                &config.sdvx_screenshots,
                config.light_theme,
            );
        }
        let exited = crate::oraja_runtime::selected(&config)
            .is_some_and(|(s, _, _)| previous.contains(&s) && !running.contains(&s));
        let error = oraja
            .update(
                &dir,
                &config,
                &data,
                reload || force || oraja_changed.is_some(),
                exited,
            )
            .err()
            .map(|e| format!("oraja_helper: {e:#}"));
        changed |= error != oraja_error;
        oraja_error = error;
        // OBS follows fixed filenames even when the selected game changes. Refresh
        // the daily page at midnight JST even if no new result has arrived.
        let key = (config.generic_overlay.clone(), crate::model::today());
        if overlay_key.as_ref() != Some(&key) || (reload && !config.generic_overlay.is_empty()) {
            let result = if config.generic_overlay.is_empty() {
                crate::game_overlay::clear_overlay(&dir)
            } else {
                crate::game_overlay::write_overlay(&dir, &config.generic_overlay, &data.plays)
            };
            let error = result.err().map(|err| format!("OBS HTML: {err:#}"));
            changed |= error != overlay_error;
            overlay_error = error;
            overlay_key = overlay_error.is_none().then_some(key);
        }
        if changed || reload || review || data.loading {
            data.loading = false;
            data.running = running.clone();
            data.error = config_error
                .clone()
                .or_else(|| oraja_error.clone())
                .or_else(|| overlay_error.clone())
                .or_else(|| ksm_capture_error.clone())
                .or_else(|| {
                    (!table_errors.is_empty())
                        .then(|| format!("難易度表を更新できません: {}", table_errors.join(" / ")))
                });
            let message = Data {
                review,
                ..data.clone()
            };
            if output.send(message).is_err() {
                break;
            }
        }
        previous = running;
        next_scan = false;
        changed_sources.clear();
        force = false;
        match pending_command
            .take()
            .map(Ok)
            .unwrap_or_else(|| commands.recv_timeout(Duration::from_secs(2)))
        {
            Ok(Command::Shutdown) => break,
            Ok(Command::Refresh) => {
                next_scan = true;
                force = true;
                table_refresh_requested = true;
            }
            Ok(Command::ImportOraja {
                source,
                root,
                profile,
                dir: helper,
            }) => {
                config_error = crate::oraja_legacy::import(
                    &dir.join("oraja"),
                    &helper,
                    source,
                    &root,
                    &profile,
                )
                .err()
                .map(|e| format!("playlog.orh: {e:#}"));
                force = true;
                config_changed = true;
            }
            Ok(Command::ImportSdvx) => {
                data.loading = true;
                if output.send(data.clone()).is_err() {
                    break;
                }
                let result = (|| -> Result<()> {
                    anyhow::ensure!(
                        !config.sdvx_path.as_os_str().is_empty(),
                        "Select an SDVX history database"
                    );
                    let import = sdvx::read(&config.sdvx_path)?;
                    store.merge(
                        &scope(&config, Source::Sdvx),
                        Source::Sdvx,
                        &import,
                        Utc::now().timestamp(),
                        false,
                    )?;
                    Ok(())
                })();
                match result {
                    Ok(()) => {
                        load_scope = true;
                        config_error = None;
                    }
                    Err(error) => config_error = Some(format!("sdvx_helper: {error:#}")),
                }
                changed_sources.insert(Source::Sdvx);
            }
            Ok(Command::Configure(mut new_config)) => {
                // Apply the latest consecutive selection before doing any import work.
                while let Ok(command) = commands.try_recv() {
                    match command {
                        Command::Configure(latest) => new_config = latest,
                        other => {
                            pending_command = Some(other);
                            break;
                        }
                    }
                }

                table_refresh_requested |= config.bmz != new_config.bmz
                    || config.beatoraja != new_config.beatoraja
                    || config.ksm != new_config.ksm;

                changed_sources = changed_record_scopes(&config, &new_config);
                load_scope = !changed_sources.is_empty();
                for source in &changed_sources {
                    data.status.remove(source);
                    previous.remove(source);
                    pending_review.remove(source);
                }
                if changed_sources.contains(&Source::Ksm) {
                    ksm_tracker = ksm_capture::Tracker::default();
                    ksm_baselined = false;
                    ksm_capture_error = None;
                }
                if changed_sources.contains(&Source::Djmax) {
                    tracker = djmax::Tracker::default();
                }
                if config.sdvx_mode != new_config.sdvx_mode
                    || config.sdvx_exe != new_config.sdvx_exe
                    || config.sdvx_screenshots != new_config.sdvx_screenshots
                {
                    sdvx_tracker = sdvx_capture::Tracker::default();
                    previous.remove(&Source::Sdvx);
                    pending_review.remove(&Source::Sdvx);
                    changed_sources.insert(Source::Sdvx);
                }
                config = *new_config;
                config_error = None;
                config_changed = true;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    oraja.finish(&dir)
}

pub fn check_imports() -> Result<()> {
    let (config, _) = load_config();
    let mut tracker = djmax::Tracker::default();
    let mut failures = 0;
    for source in Source::ALL {
        match read_source(&config, source, &mut tracker, false, true) {
            Ok(import) => {
                let attempts = import
                    .plays
                    .iter()
                    .filter(|play| play.kind == Kind::Attempt)
                    .count();
                let updates = import
                    .plays
                    .iter()
                    .filter(|play| play.kind == Kind::Update)
                    .count();
                let named = import
                    .plays
                    .iter()
                    .filter(|play| !play.artist.is_empty())
                    .count();
                let misses = import
                    .plays
                    .iter()
                    .filter(|play| play.misses.is_some())
                    .count();
                let options = import
                    .plays
                    .iter()
                    .filter(|play| !play.options.is_empty())
                    .count();
                let tables = import
                    .charts
                    .iter()
                    .filter(|chart| !chart.table.is_empty())
                    .map(|chart| chart.table.as_str())
                    .collect::<BTreeSet<_>>();
                println!(
                    "{}: {} records, {} attempts, {} updates, {} named, {} chart entries, {} with misses, {} with options",
                    source.label(),
                    import.plays.len(),
                    attempts,
                    updates,
                    named,
                    import.charts.len(),
                    misses,
                    options
                );
                if !tables.is_empty() {
                    println!("  {}", tables.into_iter().collect::<Vec<_>>().join(", "));
                }
                for notice in import.notices {
                    println!("  {notice}");
                }
            }
            Err(error) => {
                failures += 1;
                eprintln!("{}: {error:#}", source.label());
            }
        }
    }
    anyhow::ensure!(failures == 0, "{failures} import errors");
    Ok(())
}

#[cfg(test)]
mod mode_tests {
    use super::*;

    #[test]
    fn sdvx_selection_does_not_consume_attempt_match() -> Result<()> {
        let attempt: Play = serde_json::from_value(serde_json::json!({
            "source":"Sdvx","id":"helper","chart":"abc","title":"Song","artist":"",
            "mode":"EXH","level":"18","variant":"","at":100,"score":9000000,"kind":"Attempt"
        }))?;
        let selection = Play { id: "selection".into(), kind: Kind::Snapshot, ..attempt.clone() };
        let capture = Play { id: "capture".into(), ..attempt.clone() };
        let mut imported = vec![attempt];
        combine_sdvx(&mut imported, vec![selection, capture]);
        assert_eq!(imported.len(), 2);
        assert!(imported.iter().any(|play| play.kind == Kind::Snapshot));
        assert_eq!(imported.iter().filter(|play| play.kind == Kind::Attempt).count(), 1);
        Ok(())
    }

    #[test]
    fn source_cache_invalidates_only_changed_source() -> Result<()> {
        let mut store = Store::open(std::path::Path::new(":memory:"))?;
        let config = Config::default();
        let mut data = Data::default();
        let mut saved = SavedSources::new();
        load_saved(&store, &config, &mut data, &mut saved)?;
        let play: Play = serde_json::from_value(serde_json::json!({
            "source":"Osu","id":"new","chart":"abc","title":"Song","artist":"",
            "mode":"Mania","level":"Hard","variant":"","at":1,"kind":"Attempt"
        }))?;
        store.record_attempt(&scope(&config, Source::Osu), &play)?;
        load_saved(&store, &config, &mut data, &mut saved)?;
        assert!(data.plays.is_empty());
        saved.remove(&Source::Osu);
        load_saved(&store, &config, &mut data, &mut saved)?;
        assert_eq!(data.plays.len(), 1);
        assert_eq!(data.plays[0].id, "new");
        Ok(())
    }

    #[test]
    fn restart_reuses_committed_scores_and_rechecks_modified_inputs() -> Result<()> {
        let dir =
            std::env::temp_dir().join(format!("rhythstats-startup-test-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let config = Config {
            osu: dir.clone(),
            ..Config::default()
        };
        let scores = dir.join("scores.db");
        fs::write(&scores, "score")?;
        let db = dir.join("records.sqlite3");
        let source = Source::Osu;
        let initial = Import {
            notices: vec!["notice".into()],
            plays: vec![serde_json::from_value(serde_json::json!({
                "source":"Osu","id":"test","chart":"abc","title":"Song","artist":"",
                "mode":"Mania","level":"Hard","variant":"","at":1,"kind":"Attempt"
            }))?],
            ..Import::default()
        };
        {
            let mut store = Store::open(&db)?;
            assert!(
                import_source(&mut store, &config, source, 1, false, false, |_| Ok(
                    initial
                ))?
                .0
            );
        }
        let mut store = Store::open(&db)?;
        let mut data = Data::default();
        load_saved(&store, &config, &mut data, &mut SavedSources::new())?;
        assert_eq!(data.plays.len(), 1);
        let cached = import_source(&mut store, &config, source, 2, false, false, |_| {
            panic!("unexpected rescan")
        })?;
        assert_eq!(cached, (false, vec!["notice".into()]));
        import_source(&mut store, &config, source, 3, false, true, |force| {
            assert!(force);
            fs::write(&scores, "changed during import")?;
            Ok(Import::default())
        })?;
        import_source(&mut store, &config, source, 4, false, false, |_| {
            Ok(Import::default())
        })?;
        fs::write(&scores, "changed afterwards")?;
        assert!(import_source(
            &mut store,
            &config,
            source,
            5,
            false,
            false,
            |_| anyhow::bail!("retry")
        )
        .is_err());
        drop(store);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn overlay_config_accepts_legacy_and_multiple_games() {
        for (json, games) in [
            (r#"{}"#, vec![]),
            (r#"{"generic_overlay":null}"#, vec![]),
            (r#"{"generic_overlay":"Ksm"}"#, vec![Source::Ksm]),
            (
                r#"{"generic_overlay":["Ksm","Osu","Ksm"]}"#,
                vec![Source::Ksm, Source::Osu],
            ),
        ] {
            let config = parse_config(json.as_bytes()).unwrap();
            assert_eq!(config.generic_overlay, games.into_iter().collect());
            assert_eq!(
                parse_config(&serde_json::to_vec(&config).unwrap())
                    .unwrap()
                    .generic_overlay,
                config.generic_overlay
            );
        }
    }

    #[test]
    fn migrates_legacy_modes_and_preserves_scope() {
        let helper = parse_config(br#"{"sdvx_helper_dir":"C:\\helper"}"#).unwrap();
        assert_eq!(helper.sdvx_mode, SdvxMode::Helper);
        assert_eq!(scope(&helper, Source::Sdvx), r"Sdvx:c:\helper:");
        let capture = parse_config(br#"{"sdvx_path":"C:\\history.db"}"#).unwrap();
        assert_eq!(capture.sdvx_mode, SdvxMode::Capture);
        let explicit =
            parse_config(br#"{"sdvx_mode":"Capture","sdvx_path":"C:\\history.db"}"#).unwrap();
        assert_eq!(explicit.sdvx_mode, SdvxMode::Capture);
    }

    #[test]
    fn setting_changes_reload_only_affected_record_scopes() {
        let current = Config::default();
        let mut updated = current.clone();
        updated.light_theme = !current.light_theme;
        updated.ksm_capture = !current.ksm_capture;
        updated.sdvx_exe = "game.exe".into();
        assert!(changed_record_scopes(&current, &updated).is_empty());

        updated.ksm_profile = "other".into();
        updated.sdvx_screenshots = "screenshots".into();
        assert_eq!(
            changed_record_scopes(&current, &updated),
            BTreeSet::from([Source::Ksm, Source::Sdvx])
        );
    }

    #[test]
    fn settings_save_replaces_the_previous_selection() -> Result<()> {
        let dir =
            std::env::temp_dir().join(format!("rhythstats-settings-test-{}", std::process::id()));
        let path = dir.join("config.json");
        let mut config = Config::default();
        save_config_in(&dir, &config)?;

        config.light_theme = !config.light_theme;
        config.ksm_profile = "new-player".into();
        save_config_in(&dir, &config)?;
        assert_eq!(parse_config(&fs::read(&path)?), Some(config.clone()));

        fs::write(&path, b"invalid json")?;
        assert!(save_config_in(&dir, &config).is_err());
        assert_eq!(fs::read(&path)?, b"invalid json");

        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        Ok(())
    }
}
