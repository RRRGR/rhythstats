# Repository instructions

## Project

- RhythStats is a Windows desktop application written in Rust with GPUI.
- Keep user-facing text consistent with the existing Japanese and multilingual UI.
- Preserve the existing data formats and backwards compatibility unless the task explicitly calls for a change.

## Changes

- Make focused changes that directly address the task.
- Use sub-agents with the `gpt-6.1-terra` model with `high` reasoning effort.
- Follow the surrounding code style and existing module boundaries.
- Do not overwrite or revert unrelated user changes in the working tree.
- Update documentation when behavior or user-facing configuration changes.

## Verification

- On Windows, if `.toolchain/stable-x86_64-pc-windows-msvc/bin/cargo.exe` exists, run Cargo commands from the repository root as `.\cargo-local.cmd <arguments>`. This works even when `cargo` is missing from PATH.
- After changing the application, run `cargo build --locked --release` and verify that `target/release/rhythstats.exe` is up to date before handing off the change.
- Run the checks relevant to the change, such as `cargo fmt --check`, `cargo test --locked`, or `cargo build --locked`.
- Report checks that could not be run and why.

## Commits

- Commit changes regularly in small, logical units as work progresses.
- Before committing, review the staged diff and include only files related to that unit of work.
- Do not stage or commit unrelated existing changes; prefer explicit file paths over `git add -A`.
- Use a concise commit message that describes the change.
