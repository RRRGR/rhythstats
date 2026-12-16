#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod activity;
mod game_overlay;
mod i18n;
mod image_export;
mod input_overlay;
mod live_input;
mod model;
mod oraja;
mod oraja_chart;
mod oraja_legacy;
mod oraja_live;
mod oraja_lookup;
mod oraja_obs;
mod oraja_overlay;
mod oraja_recognition;
mod oraja_runtime;
mod oraja_selection;
mod oraja_walkure;
mod oraja_window;
mod process;
mod sdvx_discord;
mod sdvx_mobile;
mod sdvx_reports;
mod sdvx_stream;
mod sources;
mod startup;
mod stats;
mod store;
mod theme;
mod ui;
mod worker;

fn main() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let _instance = live_input::acquire_storage(&worker::data_dir().join("instance.lock"))
        .context("RhythStats data directory is unavailable or already in use")?;
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--check-imports")
    {
        return worker::check_imports();
    }
    // Finder launches apps without the user's shell PATH (including Homebrew).
    #[cfg(target_os = "macos")]
    {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let extra = ["/opt/homebrew/bin", "/usr/local/bin"].map(std::path::PathBuf::from);
        std::env::set_var(
            "PATH",
            std::env::join_paths(std::env::split_paths(&path).chain(extra))?,
        );
    }
    ui::run();
    Ok(())
}
