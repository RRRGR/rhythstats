@echo off
setlocal
set "RUST_BIN=%~dp0.toolchain\stable-x86_64-pc-windows-msvc\bin"
if not exist "%RUST_BIN%\cargo.exe" (
    echo Local Rust toolchain missing. See the build section in README.md. 1>&2
    exit /b 1
)
set "PATH=%RUST_BIN%;%PATH%"
set "CARGO_HOME=%~dp0.toolchain\cargo"
"%RUST_BIN%\cargo.exe" %*
exit /b %ERRORLEVEL%
