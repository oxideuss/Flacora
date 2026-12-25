# Building Flacora

Build with the Rust toolchain pinned in [`rust-toolchain.toml`](../rust-toolchain.toml).

## Local build

```sh
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo xtask
```

Packages are written to `dist/<platform>/`:

- **Windows x64**: `.exe` (requires MSVC build tools)
- **Linux x64 / ARM64**: `.AppImage` (Ubuntu 22.04 / glibc 2.35; see [`.github/workflows/build.yml`](../.github/workflows/build.yml) for dependencies and `appimagetool`)
- **macOS x64 / ARM64**: `.dmg` containing `Flacora.app` (requires Xcode command line tools; ad-hoc signed, not notarized)

Optional flags: `--platform <name>`, `--out <folder>`, `--skip-build`.

## GitHub Actions

Run [`.github/workflows/build.yml`](../.github/workflows/build.yml) manually from **Actions → Run workflow** to build all five targets (`windows-x64`, `linux-x64`, `linux-arm64`, `macos-x64`, `macos-arm64`) and create a draft GitHub Release (`v<version>`) with all five assets attached.

## Interface

The interface is built with [CPUI](https://github.com/DEEIX-AI/cpui) (Apache-2.0), drawn on
the CPU, with the Figtree font and Lucide icons embedded. Its layout follows the
[Winc](https://github.com/DEEIX-AI/Winc) editor: a frame with a top bar, a sidebar island, a
page island and a status bar. No Winc code is linked; the colours and sizes are reproduced in
`src/ui/theme.rs`. Audio playback uses `rodio`.

Render a scene without a window to check a change:

```sh
cargo build
target/debug/flacora --list-scenes
target/debug/flacora --snap target/qa/library.png --scene library
target/debug/flacora --snap target/qa/small.png --scene library --theme light --size 1024x600
```

Drive the app from a script of timed events and save what it shows (see `src/script.rs` and
the testing notes in the checkout's `AGENTS.md`):

```sh
target/debug/flacora --list-keys --scene home
target/debug/flacora --script script.json --marks target/qa/run
target/debug/flacora --script script.json --snap target/qa/end.png --at mark:end
```

Script time runs `--speed` times faster than real time (4 by default). Set
`FLACORA_HEADLESS_LIVE=1` and `FLACORA_HOME` to an empty folder to run real extensions.

Windows resources embed the CPUI, Figtree and Lucide notices from `assets/licenses/`. Keep those
notices when changing assets or packaging.
