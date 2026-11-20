#[cfg(windows)]
mod platform {
    use anyhow::{ensure, Result};
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::w,
        Win32::{
            Foundation::ERROR_FILE_NOT_FOUND,
            System::Registry::{
                RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
                RRF_RT_REG_SZ,
            },
        },
    };

    const KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const NAME: windows::core::PCWSTR = w!("RhythStats");

    pub fn enabled() -> Result<bool> {
        let mut bytes = 0;
        // Only query the value size. Windows fills the size of the existing string.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                KEY,
                NAME,
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut bytes),
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        status.ok()?;
        Ok(bytes > 2)
    }

    pub fn set_enabled(enable: bool) -> Result<()> {
        if !enable {
            let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME) };
            if status != ERROR_FILE_NOT_FOUND {
                status.ok()?;
            }
            return Ok(());
        }

        let exe = std::env::current_exe()?;
        let quote = u16::from(b'"');
        let command = std::iter::once(quote)
            .chain(exe.as_os_str().encode_wide())
            .chain([quote, 0])
            .collect::<Vec<_>>();
        ensure!(
            command.len() <= 261,
            "The executable path is too long for a Windows startup entry"
        );
        // The UTF-16 command is null terminated and remains valid for the registry call.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                NAME,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                (command.len() * 2) as u32,
            )
            .ok()?;
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn enabled() -> anyhow::Result<bool> {
        Ok(false)
    }

    pub fn set_enabled(_: bool) -> anyhow::Result<()> {
        anyhow::bail!("Windows startup is unavailable")
    }
}

pub use platform::{enabled, set_enabled};
