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

#[cfg(unix)]
mod platform {
    use anyhow::{Context, Result};
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    fn entry() -> Result<PathBuf> {
        #[cfg(target_os = "linux")]
        return Ok(dirs::config_dir()
            .context("user config directory")?
            .join("autostart/rhythstats.desktop"));
        #[cfg(target_os = "macos")]
        return Ok(dirs::home_dir()
            .context("home directory")?
            .join("Library/LaunchAgents/io.github.rhythstats.plist"));
    }

    #[cfg(target_os = "linux")]
    fn contents(exe: &str) -> String {
        // Desktop Entry applies string escaping before Exec argument quoting.
        let path = exe
            .replace('\\', r"\\\\")
            .replace('"', r#"\\""#)
            .replace('$', r"\\$")
            .replace('\x60', "\\\\\x60")
            .replace('%', "%%");
        format!(
            "[Desktop Entry]\nType=Application\nName=RhythStats\nExec=\"{path}\"\nTerminal=false\n"
        )
    }

    #[cfg(target_os = "macos")]
    fn contents(exe: &str) -> String {
        let path = exe
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>io.github.rhythstats</string>
<key>ProgramArguments</key><array><string>{path}</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#
        )
    }

    pub fn enabled() -> Result<bool> {
        Ok(entry()?.try_exists()?)
    }

    pub fn set_enabled(enable: bool) -> Result<()> {
        update(&entry()?, enable, &std::env::current_exe()?)
    }

    fn update(file: &Path, enable: bool, exe: &Path) -> Result<()> {
        if !enable {
            return match fs::remove_file(file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                result => Ok(result?),
            };
        }
        let path = exe.to_str().context("UTF-8 executable path required")?;
        anyhow::ensure!(!path.contains(['\n', '\r']), "invalid executable path");
        fs::create_dir_all(file.parent().context("startup directory")?)?;
        let tmp = file.with_extension(format!("tmp-{}", std::process::id()));
        use std::io::Write;
        let mut output = fs::File::create_new(&tmp)?;
        let result = output
            .write_all(contents(path).as_bytes())
            .and_then(|_| fs::rename(&tmp, file));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        Ok(result?)
    }

    #[test]
    fn registers_and_removes_login_entry() {
        let dir = std::env::temp_dir().join(format!("rhythstats-login-{}", std::process::id()));
        let file = dir.join("entry");
        let exe = Path::new("/Games & Music/100%/$app");
        update(&file, true, exe).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        #[cfg(target_os = "linux")]
        assert!(text.contains(r#"Exec="/Games & Music/100%%/\\$app""#));
        #[cfg(target_os = "macos")]
        assert!(text.contains("/Games &amp; Music/100%/$app"));
        update(&file, false, exe).unwrap();
        update(&file, false, exe).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

pub use platform::{enabled, set_enabled};
