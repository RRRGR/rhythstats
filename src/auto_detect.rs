use super::Config;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

#[cfg(windows)]
fn steam_registry_path() -> Option<PathBuf> {
    use windows::{
        core::w,
        Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ},
    };
    let mut buffer = vec![0u16; 4096];
    let mut bytes = (buffer.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Valve\\Steam"),
            w!("SteamPath"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if result.ok().is_err() || bytes < 2 {
        return None;
    }
    buffer.truncate((bytes as usize / 2).min(buffer.len()));
    if let Some(end) = buffer.iter().position(|c| *c == 0) {
        buffer.truncate(end);
    }
    if buffer.is_empty() {
        return None;
    }
    use std::os::windows::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buffer)))
}

#[cfg(not(windows))]
fn steam_registry_path() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    [
        home.join(".steam/steam"),
        dirs::data_dir()?.join("Steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ]
    .into_iter()
    .find(|p| p.is_dir())
}

fn children(path: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<_> = fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    entries.sort();
    entries
}

fn profile(root: &Path, parent: &str, preferred: &str, marker: &str) -> String {
    let dir = root.join(parent);
    if dir.join(preferred).join(marker).exists() {
        return preferred.into();
    }
    children(&dir)
        .into_iter()
        .find(|path| path.join(marker).exists())
        .and_then(|path| path.file_name()?.to_str().map(str::to_owned))
        .unwrap_or_else(|| preferred.into())
}

fn steam_libraries(steam: &Path) -> Vec<PathBuf> {
    let mut paths = vec![steam.to_path_buf()];
    if let Ok(vdf) = fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")) {
        for line in vdf.lines() {
            let line = line.trim();
            if let Some(value) = line.strip_prefix("\"path\"") {
                let value = value.trim().trim_matches('"').replace("\\\\", "\\");
                let path = PathBuf::from(value);
                if path.is_dir() && !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
    }
    paths
}

pub(super) fn detect(mut config: Config) -> Config {
    if let Some(appdata) = dirs::data_dir() {
        let bmz = appdata.join("BMZ Player");
        if config.bmz.as_os_str().is_empty() && bmz.join("library.db").is_file() {
            config.bmz_profile = crate::sources::bms::active_bmz_profile(&bmz)
                .unwrap_or_else(|| profile(&bmz, "profiles", "default", "score.db"));
            config.bmz = bmz;
        }
    }
    if let Some(steam) = steam_registry_path()
        .filter(|p| p.is_dir())
        .or_else(|| env_path("ProgramFiles(x86)").map(|path| path.join("Steam")))
    {
        for library in steam_libraries(&steam) {
            let djmax = library
                .join("steamapps")
                .join("common")
                .join("DJMAX RESPECT V");
            if config.djmax.as_os_str().is_empty() && djmax.join("DJMAX RESPECT V.exe").is_file() {
                config.djmax = djmax;
                break;
            }
        }
        if config.djmax_screenshots.as_os_str().is_empty() {
            config.djmax_screenshots = children(&steam.join("userdata"))
                .into_iter()
                .map(|path| {
                    path.join("760")
                        .join("remote")
                        .join("960170")
                        .join("screenshots")
                })
                .filter(|path| path.is_dir())
                .max_by_key(|path| path.metadata().and_then(|m| m.modified()).ok())
                .unwrap_or_default();
        }
    }
    if let Some(local) = dirs::data_local_dir() {
        let osu = local.join("osu!");
        if config.osu.as_os_str().is_empty()
            && osu.join("scores.db").is_file()
            && osu.join("osu!.db").is_file()
        {
            config.osu = osu;
        }
    }
    #[cfg(windows)]
    if config.sdvx_exe.as_os_str().is_empty() {
        // Default installation path documented in the official KONAMI FAQ.
        let exe = Path::new(r"C:\Games\SOUND VOLTEX EXCEED GEAR\game\modules\sv6c.exe");
        if exe.is_file() {
            config.sdvx_exe = exe.to_owned();
        }
    }
    // Portable games are often installed in arbitrary folders. A running
    // executable provides a useful candidate without searching entire drives.
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always),
    );
    let mut executables: Vec<_> = system
        .processes()
        .values()
        .filter_map(|p| p.exe().map(Path::to_path_buf))
        .collect();
    executables.sort();
    for exe in executables {
        let Some(root) = exe.parent() else { continue };
        let name = exe
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match crate::worker::game_name(&name).as_str() {
            "beatoraja.exe" | "lr2oraja.exe"
                if config.beatoraja.as_os_str().is_empty()
                    && root.join("songdata.db").is_file() =>
            {
                config.beatoraja_profile = profile(root, "player", "player1", "score.db");
                config.beatoraja = root.to_owned();
            }
            "ksm-enhanced-vertical.exe" | "ksm-enhanced.exe" | "kshootmania.exe"
                if config.ksm.as_os_str().is_empty() =>
            {
                config.ksm_profile = profile(root, "score", "PLAYER", ".");
                config.ksm = root.to_owned();
            }
            "osu!.exe"
                if config.osu.as_os_str().is_empty()
                    && root.join("scores.db").is_file()
                    && root.join("osu!.db").is_file() =>
            {
                config.osu = root.to_owned()
            }
            "rizu.exe" | "soundsphere.exe"
                if config.rizu.as_os_str().is_empty()
                    && root.join("userdata").join("data.db").is_file() =>
            {
                config.rizu = root.to_owned()
            }
            "etterna.exe" if config.etterna.as_os_str().is_empty() => {
                let game = if root
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("Program"))
                {
                    root.parent().unwrap_or(root)
                } else {
                    root
                };
                if game.join("Save").is_dir() {
                    config.etterna_profile = crate::sources::etterna::default_profile(game);
                    config.etterna = game.to_owned();
                }
            }
            "sv6c.exe" if config.sdvx_exe.as_os_str().is_empty() => config.sdvx_exe = exe.clone(),
            _ => {}
        }
    }
    let user = dirs::home_dir();
    if let Some(user) = &user {
        detect_directories(&mut config, &user.join("Games"), 3);
    }
    #[cfg(unix)]
    if let Some(user) = &user {
        detect_directories(&mut config, &user.join("Applications"), 2);
        for root in [
            user.join(".etterna"),
            user.join("Library/Application Support/Etterna"),
        ] {
            if config.etterna.as_os_str().is_empty() && root.join("Save").is_dir() {
                config.etterna_profile = crate::sources::etterna::default_profile(&root);
                config.etterna = root;
            }
        }
        let wine = env_path("WINEPREFIX").unwrap_or_else(|| user.join(".wine"));
        detect_directories(&mut config, &wine.join("drive_c/Games"), 4);
        for profile in children(&wine.join("drive_c/users")) {
            detect_directories(&mut config, &profile.join("AppData/Local/osu!"), 0);
        }
    }
    let downloads = dirs::download_dir().or_else(|| user.map(|user| user.join("Downloads")));
    if let Some(downloads) = downloads {
        detect_directories(&mut config, &downloads, 3);
    }
    for key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(root) = env_path(key) {
            detect_directories(&mut config, &root, 2);
        }
    }
    if config.sdvx_mode == crate::model::SdvxMode::Capture
        && !config.sdvx_exe.as_os_str().is_empty()
        && config.sdvx_screenshots.as_os_str().is_empty()
    {
        config.sdvx_screenshots = crate::worker::data_dir().join("sdvx-screenshots");
    }
    config
}

fn has_program(root: &Path, stem: &str) -> bool {
    root.join(format!("{stem}.exe")).is_file()
        || (cfg!(unix) && (root.join(stem).is_file() || root.join(stem.to_lowercase()).is_file()))
}

// Inspect the root and descend only as far as the caller requested.
fn detect_directories(config: &mut Config, root: &Path, remaining_depth: usize) {
    if config.bmz.as_os_str().is_empty()
        && has_program(root, "bmz-player")
        && (root.join("library.db").is_file() || root.join("data/library.db").is_file())
    {
        config.bmz_profile = crate::sources::bms::active_bmz_profile(root).unwrap_or_else(|| {
            profile(
                &crate::sources::bms::bmz_root(root),
                "profiles",
                "default",
                "score.db",
            )
        });
        config.bmz = root.to_owned();
    }
    if config.osu.as_os_str().is_empty()
        && root.join("scores.db").is_file()
        && root.join("osu!.db").is_file()
    {
        config.osu = root.to_owned();
    }
    if config.ksm.as_os_str().is_empty()
        && ["kshootmania", "ksm-enhanced", "ksm-enhanced-vertical"]
            .iter()
            .any(|exe| has_program(root, exe))
    {
        config.ksm_profile = profile(root, "score", "PLAYER", ".");
        config.ksm = root.to_owned();
    }
    if config.beatoraja.as_os_str().is_empty() && root.join("songdata.db").is_file() {
        config.beatoraja_profile = profile(root, "player", "player1", "score.db");
        config.beatoraja = root.to_owned();
    }
    if config.rizu.as_os_str().is_empty()
        && root.join("userdata").join("data.db").is_file()
        && ["rizu", "soundsphere"]
            .iter()
            .any(|exe| has_program(root, exe))
    {
        config.rizu = root.to_owned();
    }
    if config.etterna.as_os_str().is_empty()
        && root.join("Save").is_dir()
        && (has_program(root, "Etterna") || has_program(&root.join("Program"), "Etterna"))
    {
        config.etterna_profile = crate::sources::etterna::default_profile(root);
        config.etterna = root.to_owned();
    }
    if config.sdvx_exe.as_os_str().is_empty() && root.join("sv6c.exe").is_file() {
        config.sdvx_exe = root.join("sv6c.exe");
    }
    if remaining_depth > 0 {
        for child in bounded_children(root) {
            detect_directories(config, &child, remaining_depth - 1);
        }
    }
}

fn bounded_children(path: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .take(256)
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_type()
                .is_ok_and(|ty| ty.is_dir() && !ty.is_symlink())
        })
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn finds_native_games_without_exe_suffix() {
        let root = std::env::temp_dir().join(format!("rhythstats-native-{}", std::process::id()));
        fs::create_dir_all(root.join("userdata")).unwrap();
        fs::write(root.join("userdata/data.db"), []).unwrap();
        fs::write(root.join("rizu"), []).unwrap();
        let mut config = Config::default();
        detect_directories(&mut config, &root, 0);
        assert_eq!(config.rizu, root);
        assert_eq!(crate::worker::game_name("Rizu"), "rizu.exe");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn respects_directory_depth_limit() {
        let root = std::env::temp_dir().join(format!("rhythstats-depth-{}", std::process::id()));
        let third = root.join("rhythm").join("bms").join("beatoraja");
        let fourth = third.join("ksm");
        fs::create_dir_all(&fourth).unwrap();
        fs::write(third.join("songdata.db"), []).unwrap();
        fs::write(fourth.join("kshootmania.exe"), []).unwrap();

        let mut config = Config::default();
        detect_directories(&mut config, &root, 2);
        assert!(config.beatoraja.as_os_str().is_empty());

        detect_directories(&mut config, &root, 3);
        assert_eq!(config.beatoraja, third);
        assert!(config.ksm.as_os_str().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_steam_library_paths() {
        let root =
            std::env::temp_dir().join(format!("rhythstats-steam-detect-{}", std::process::id()));
        let steam = root.join("steam");
        let other = root.join("other");
        fs::create_dir_all(steam.join("steamapps")).unwrap();
        fs::create_dir_all(&other).unwrap();
        let escaped = other.display().to_string().replace('\\', "\\\\");
        fs::write(
            steam.join("steamapps").join("libraryfolders.vdf"),
            format!("\"libraryfolders\"\n{{\n \"1\" {{ \n  \"path\"  \"{escaped}\"\n }}\n}}\n"),
        )
        .unwrap();
        assert_eq!(steam_libraries(&steam), vec![steam, other]);
        fs::remove_dir_all(root).unwrap();
    }
}
