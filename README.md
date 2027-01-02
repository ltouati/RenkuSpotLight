# RenkuSpotLight

[![CI](https://github.com/ltouati/RenkuSpotLight/actions/workflows/ci.yml/badge.svg)](https://github.com/ltouati/RenkuSpotLight/actions/workflows/ci.yml)

Press `Alt+Space` anywhere in RenkuOS to launch apps, find and preview files, calculate, convert, and run system actions.

![RenkuSpotLight color swatch and developer converter](docs/screenshots/spotlight-devtools.png)

| Live File Search & Embedded Preview | Inline Calculator |
| :---: | :---: |
| ![File search with structured filters and embedded QuickLook pane](docs/screenshots/spotlight-preview.png) | ![Inline calculator showing instant result and Copy button](docs/screenshots/spotlight-calc.png) |

| Spotlight Preferences — General | Preferences — Privacy & Plugins (French) |
| :---: | :---: |
| ![Spotlight Preferences General tab](docs/screenshots/spotlight-prefs-general.png) | ![Spotlight Preferences Privacy and Plugins tab in French](docs/screenshots/spotlight-prefs-privacy-fr.png) |

## What it does

- **Apps, files & metadata in one search bar:** Launch or switch to running apps, search files across BFS volumes, and filter by type or location (`kind:pdf`, `ext:rs`, `in:Desktop`, contacts, mail, and media tags).
- **Embedded Quick Look preview:** Inspect images, multi-page PDFs, Markdown, syntax-highlighted code, CSV tables, SVG, fonts, and media right beside your search results — or press `Shift+Space` to pop out [RenkuQuickLook](https://github.com/ltouati/RenkuQuickLook).
- **Calculator, units & developer tools:** Evaluate math expressions (`(256 * 1024) + 12`), convert units (`16 GiB to MiB`), preview hex colors (`#336698`), convert bases (`0xff`), or generate `uuid` and `now` timestamps and copy with `Enter`.
- **Safe system actions & plugins:** Run built-in actions (`dark mode`, `screenshot`, `empty trash` with 2-step confirmation) or extend search with Rust/shell plugins (Clock & Uptime, Process Terminator, and Recent Files ship pre-installed).
- **Tabbed Preferences window:** Enable or disable categories, exclude folders with a native folder picker, manage plugins, and install the global shortcut from **Deskbar → Preferences → Spotlight**.
- **Crisp carets, HiDPI & 5 locales:** Features native blinking carets in both launcher and Preferences inputs, scales cleanly up to 18 pt HiDPI fonts, rests at 0 Hz idle, and supports English, French, German, Spanish, and Japanese.

## Quick Start

1. **Install** the latest `.hpkg` from [GitHub Releases](https://github.com/ltouati/RenkuSpotLight/releases):
   ```bash
   pkgman install -y renku_spotlight-<version>-1-x86_64.hpkg
   ```
2. **Enable the global `Alt+Space` shortcut** (takes effect immediately):
   ```bash
   renku-spotlight --install-shortcut
   ```
3. **Press `Alt+Space`** anywhere to search — press `Enter` to open/copy, or `Esc` to clear and close.

### Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Alt+Space` | Toggle Spotlight open / closed |
| `↑` / `↓` / `PageUp` / `PageDown` | Move through results |
| `Enter` | Open file, switch to running app, copy value, or run action |
| `Shift+Space` or `Alt+Y` | Pop out selected file in [RenkuQuickLook](https://github.com/ltouati/RenkuQuickLook) |
| `Alt+Enter` | Reveal and select file in Tracker |
| `Alt+C` / `Ctrl+C` | Copy selected result, path, or value |
| `Esc` | Cancel confirmation → Clear query → Close |

<details>
<summary><strong>Command-Line Options</strong></summary>

The package installs `/boot/system/apps/Spotlight` (CLI symlink `/boot/system/bin/renku-spotlight`) and `/boot/system/preferences/Spotlight`.

```bash
renku-spotlight [options]
```

| Option | Description |
| :--- | :--- |
| `--install-shortcut` | Register the global `Alt+Space` shortcut in `shortcuts_settings` |
| `--query <text>` | Pre-fill the search query on startup |
| `--locale <locale>` | Override UI locale (e.g. `fr_FR.UTF-8`, `de_DE.UTF-8`) |
| `--no-toggle` | Skip single-instance toggle (allow multiple windows) |
| `--keep-open` | Keep window open when it loses focus |
| `--headless-frames <N>` | Render `N` frames headlessly for GPU verification |
| `-h`, `--help` | Show help message |

`Spotlight` Preferences (`/boot/system/preferences/Spotlight`) also accepts `--tab <0|1>`, `--locale <locale>`, `--headless-frames <N>`, and `-h` / `--help`.

</details>

<details>
<summary><strong>Building from Source</strong></summary>

```bash
# Host unit tests, SDK tests & Clippy
cargo test --target x86_64-unknown-linux-gnu
(cd sdk/renku-spotlight-sdk && cargo test --target x86_64-unknown-linux-gnu)
cargo clippy --target x86_64-unknown-linux-gnu --all-targets -- -D warnings
cargo clippy --target x86_64-unknown-linux-gnu --no-default-features --bin renku-spotlight-prefs -- -D warnings

# Cross-compile both binaries for RenkuOS x86_64
cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku --bin renku-spotlight
cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku --no-default-features --bin renku-spotlight-prefs

# Package dist/renku_spotlight-<version>-1-x86_64.hpkg
./scripts/build-hpkg.sh
```

</details>

<details>
<summary><strong>Architecture, Plugin SDK & Privacy/Security</strong></summary>

- **Non-blocking search & embedded Quick Look:** Built in Rust on GPUI (`renku-gpui` / `renku-kit`) with cancellable background search workers, stack-RAII `BQuery` + `BRoster` C++ shims (`cpp/bfs_query_shim.cpp`, `cpp/haiku_desktop_bridge.cpp`), and embedded `renku-quicklook` previews with evicted GPU image flushing.
- **Local-only data & safety guards:** Settings (`settings.conf`), frecency rankings (`frecency.conf`), and the single-instance PID lock (`spotlight.pid`) are stored locally with atomic `0600` writes. Destructive actions (`Empty Trash`, `Restart`, `Shut Down`, `kill`) always require a second `Enter` confirmation, and noisy system/cache directories are excluded by default.
- **Plugin SDK:** Executable plugins in `/boot/home/config/non-packaged/add-ons/RenkuSpotLight/`, `/boot/home/config/add-ons/RenkuSpotLight/`, or `/boot/system/add-ons/RenkuSpotLight/` run in isolated process groups (`setpgid`) with 400 ms search / 3 s execute timeouts and 64 KiB output caps. See `sdk/renku-spotlight-sdk/` and [`sdk/examples/clock_uptime_plugin.sh`](sdk/examples/clock_uptime_plugin.sh).

</details>

## License

MIT — see [LICENSE](LICENSE).
