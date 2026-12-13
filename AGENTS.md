# Repository instructions

## Project

- RhythStats is a Rust desktop application built with GPUI for Windows x64, macOS (Apple Silicon and Intel), and Linux x86_64 (X11 and Wayland).
- Keep user-facing text consistent with the existing Japanese and multilingual UI.
- Preserve the existing data formats and backwards compatibility unless the task explicitly calls for a change.

## Changes

- Make focused changes that directly address the task.
- Use sub-agents with the `gpt-6.1-terra` model with `high` reasoning effort.
- Follow the surrounding code style and existing module boundaries.
- Keep shared logic portable. Isolate OS-specific APIs with `#[cfg(...)]` and declare platform-specific dependencies in the matching target section of `Cargo.toml`.
- Do not overwrite or revert unrelated user changes in the working tree.
- Update documentation when behavior or user-facing configuration changes.

## Local development

- Use stable Rust and run Cargo commands from the repository root.
- Windows requires MSVC and the Windows SDK. If `.toolchain/stable-x86_64-pc-windows-msvc/bin/cargo.exe` exists, replace `cargo` with `.\cargo-local.cmd` in every command, even when Cargo is on PATH.
- On macOS, install Xcode and its command-line tools. Use `cargo` directly on both Apple Silicon and Intel.
- On Linux, use `cargo` directly. See `.github/workflows/release.yml` for build dependencies and `README.md` for runtime requirements.
- Start the app with `cargo run --locked`. For isolated testing, set `RHYTHSTATS_DATA_DIR` to a temporary directory containing a `config.json` with `{}` to skip game auto-detection.

## Verification

- After changing the application, run `cargo build --locked --release` on the development host. Verify that `target/release/rhythstats.exe` on Windows or `target/release/rhythstats` on macOS and Linux is up to date before handing off the change.
- Run the checks relevant to the change, such as `cargo fmt --check`, `cargo test --locked`, or `cargo build --locked`.
- For platform-specific changes, verify the affected behavior on the relevant OS when available. Distinguish build and test results from interactive checks. Report unverified platforms or checks and why.
- For cross-platform verification, the Release workflow supports manual runs that build, test, and package all four targets without publishing a release.

## Commits

- Commit changes regularly in small, logical units as work progresses.
- Before committing, review the staged diff and include only files related to that unit of work.
- Do not stage or commit unrelated existing changes; prefer explicit file paths over `git add -A`.
- Use a concise commit message that describes the change.
