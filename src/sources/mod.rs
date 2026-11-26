pub mod bms;
pub mod djmax;
pub mod etterna;
pub mod fingerprint;
pub mod ksm;
pub mod ksm_capture;
mod ksm_result;
pub mod osu;
mod replay_cache;
pub mod rizu;
pub mod sdvx;
pub mod sdvx_capture;
pub mod sdvx_frame;
pub mod sdvx_hotkey;
mod table_download;

use anyhow::Context;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

pub fn open_sqlite(path: &Path) -> anyhow::Result<Connection> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("読み込み: {}", path.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(2))?;
    Ok(conn)
}
