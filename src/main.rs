#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod model;
mod sources;
mod stats;
mod store;
mod ui;
mod worker;

fn main() -> anyhow::Result<()> {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--check-imports")
    {
        return worker::check_imports();
    }
    ui::run();
    Ok(())
}
