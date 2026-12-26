# RenkuSpotLight

**Press `Alt+Space` anywhere in RenkuOS to launch apps, find files, preview documents, run calculations, and trigger system actions — instantly.**

![RenkuSpotLight — Live PDF Search with Embedded Quick Look Preview](docs/screenshots/spotlight-preview-pdf.png)

## Quick Start

1. **Install the package** on RenkuOS:
   ```bash
   cp renku_spotlight-0.1.0-1-x86_64.hpkg /boot/system/packages/
   ```
2. **Enable the global `Alt+Space` shortcut** (live, no reboot needed):
   ```bash
   renku-spotlight --install-shortcut
   ```
3. **Press `Alt+Space`** to open Spotlight — press `Alt+Space` again (or `Esc`) to dismiss.

> Configure categories, excluded folders, and plugins anytime from **Deskbar → Preferences → Spotlight**.

---

## What You Can Type

| Goal | Example | What Happens |
| :--- | :--- | :--- |
| **Launch or switch apps** | `Terminal`, `Pe`, `MediaPlayer` | Opens the app, or focuses it immediately if already **Running** |
| **Find & preview files** | `40_readme.md`, `report` | Searches live across BFS volumes with inline Quick Look preview |
| **Filter by type or folder** | `kind:pdf in:Desktop`, `ext:rs` | Narrows to PDFs, images, code, audio, video, contacts, or mail |
| **Find contacts, mail & media** | `kind:contact alice` | Searches People contacts, emails, and audio/media metadata |
| **Calculate & convert units** | `(256 * 1024) + 12`, `16 GiB to MiB` | Computes inline; press `Enter` to copy the answer |
| **Inspect colors & bases** | `#336698`, `0xff`, `uuid`, `now` | Shows a live color swatch, converts hex/bin/oct, timestamps & UUIDs |
| **Run commands or search web** | `> uptime`, `web haiku os`, `gh renku` | Runs in Terminal or opens results in WebPositive |
| **Trigger system actions** | `dark mode`, `screenshot`, `empty trash` | Runs 24 built-in actions (with 2-step confirmation for destructive ones) |

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Alt+Space` | Toggle Spotlight open / closed |
| `↑` / `↓` / `PageUp` / `PageDown` | Navigate results |
| `Enter` | Open, switch to running app, copy value, or run action |
| `Shift+Space` or `Alt+Y` | Pop out selected file in full [RenkuQuickLook](https://github.com/ltouati/RenkuQuickLook) |
| `Alt+Enter` | Reveal and select file in Tracker |
| `Ctrl+C` / `Alt+C` | Copy selected result, path, or value |
| `Esc` | Cancel confirmation → Clear query → Close |

---

## Screenshots

| Embedded Markdown Preview | Dark Mode & Recent Launches |
| :---: | :---: |
| ![Embedded Markdown Preview](docs/screenshots/spotlight-preview-markdown.png) | ![Dark Mode & Recent Launches](docs/screenshots/spotlight-dark-recents.png) |

| Color Swatch & Developer Tools | Spotlight Preferences — General |
| :---: | :---: |
| ![Color Swatch & Converter](docs/screenshots/spotlight-devtools.png) | ![Spotlight Preferences — General](docs/screenshots/spotlight-prefs-general.png) |

![Spotlight Preferences — Privacy & Plugins (Dark Mode)](docs/screenshots/spotlight-prefs-privacy-dark.png)
*Spotlight Preferences — Privacy & Plugins (Dark Mode) with native folder picker and flush scrollable exclusions list.*

---

## Highlights

- **Preview before you open:** Inline Quick Look previews for images, RAW/HEIC, animated GIF/WebP, SVG, fonts, CSV tables, multi-page PDFs (with `< 1/N >` paging), formatted Markdown, 150+ syntax-highlighted languages, contacts, and non-autoplaying media cards.
- **Instant & lightweight:** Non-blocking background search, local frecency ranking for your recent launches, **0.0% idle CPU**, and automatic Light/Dark mode support across 5 languages (`en`, `fr`, `de`, `es`, `ja`).
- **Safe by default:** Destructive commands (`Empty Trash`, `Restart`, `Shut Down`, `kill`) always require a second `Enter` to confirm, and noisy system/cache directories are excluded out of the box.

---

## Developer

Built in Rust with **GPUI (`gpui.rs`)** via [`ltouati/renku-gpui`](https://github.com/ltouati/renku-gpui) (`renku-kit` + Blade/Vulkan) and native C++ shims for BFS queries and Haiku desktop integration.

### Architecture & Key Paths

| Path | Responsibility |
| :--- | :--- |
| `src/providers.rs`, `src/bfs_query.rs`, `src/query_filter.rs` | Pluggable `SearchProvider` engine, structured filters, indexed BFS & metadata queries |
| `src/search_worker.rs`, `src/frecency.rs`, `src/settings.rs` | Cancellable background search worker and atomic `0600` settings/frecency persistence |
| `src/ui.rs`, `src/inline_preview.rs`, `src/commands.rs`, `src/text_edit.rs` | Borderless GPUI launcher view, embedded Quick Look LRU bridge, system actions, shared text editor |
| `src/bin/renku-spotlight-prefs.rs` | Standalone tabbed Preferences app (`/boot/system/preferences/Spotlight`) |
| `cpp/bfs_query_shim.cpp`, `cpp/haiku_desktop_bridge.cpp` | Stack-RAII `BQuery` + `BRoster` app switcher + Tracker reveal/select bridges |
| `sdk/renku-spotlight-sdk/` & `sdk/examples/` | Zero-dependency Rust Plugin SDK and bundled shell add-ons |
| `data/catalogs/*.catkeys` | Localization catalogs (`en`, `fr`, `de`, `es`, `ja`) |

### Build, Test & Package

```bash
# 1. Host unit tests, SDK tests & Clippy
cargo test --target x86_64-unknown-linux-gnu
(cd sdk/renku-spotlight-sdk && cargo test --target x86_64-unknown-linux-gnu)
cargo clippy --target x86_64-unknown-linux-gnu --all-targets -- -D warnings
cargo clippy --target x86_64-unknown-linux-gnu --no-default-features --bin renku-spotlight-prefs -- -D warnings

# 2. Cross-compile both binaries for RenkuOS (x86_64-unknown-haiku)
#    Requires RenkuOS x86_64 sysroot + nightly-2026-11-03 (rust-src)
cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku --bin renku-spotlight
cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku --no-default-features --bin renku-spotlight-prefs

# 3. Package into dist/renku_spotlight-0.1.0-1-x86_64.hpkg
./scripts/build-hpkg.sh
```

Runtime files on RenkuOS:
- Settings: `/boot/home/config/settings/RenkuSpotLight/settings.conf`
- Launch history: `/boot/home/config/settings/RenkuSpotLight/frecency.conf`
- Single-instance PID lock (`0600`): `/boot/home/config/cache/RenkuSpotLight/spotlight.pid`

<details>
<summary><strong>Capability Plugin SDK (Rust & Shell Add-Ons)</strong></summary>

Spotlight discovers executable plugins automatically from:
- `/boot/home/config/non-packaged/add-ons/RenkuSpotLight/`
- `/boot/home/config/add-ons/RenkuSpotLight/`
- `/boot/system/add-ons/RenkuSpotLight/`

Three plugins ship pre-installed: **Clock & Uptime**, **Process Terminator** (`kill <name>`), and **Recent Files & Bookmarks** (`recent` / `bookmarks`).

**Rust SDK (`sdk/renku-spotlight-sdk`, zero dependencies):**
```rust
use renku_spotlight_sdk::{CapabilityItem, CapabilityPlugin, run_plugin};

struct HelloPlugin;

impl CapabilityPlugin for HelloPlugin {
    fn search(&self, query: &str) -> Vec<CapabilityItem> {
        if query.eq_ignore_ascii_case("hello") {
            vec![CapabilityItem::copy("Hello RenkuOS!", "Copy greeting", "Hello RenkuOS!")]
        } else if query.eq_ignore_ascii_case("sync") {
            vec![CapabilityItem::execute("Sync Disks", "Run custom action", "sync-disks")]
        } else {
            Vec::new()
        }
    }

    fn execute(&self, action_id: &str) -> Result<String, String> {
        match action_id {
            "sync-disks" => Ok("Synced!".to_string()),
            other => Err(format!("unknown action: {other}")),
        }
    }
}

fn main() {
    run_plugin(HelloPlugin);
}
```

**Script plugins (Shell, Python, etc.):** Any executable accepting `--query <text>` (printing newline-delimited JSON with `title`, `subtitle`, and `open_path`, `copy_value`, or `execute_action`) and optional `--execute <action_id>` works directly. Each query is process-group isolated (`setpgid`) with a 400 ms search timeout, 3 s async execute timeout, and 64 KiB output cap. See [`sdk/examples/clock_uptime_plugin.sh`](sdk/examples/clock_uptime_plugin.sh).

</details>

<details>
<summary><strong>Command-Line Options & Manual Shortcut Setup</strong></summary>

```text
Usage: renku-spotlight [options]
  --install-shortcut       Register global Alt+Space shortcut
  --query <text>           Pre-fill the search query on startup
  --locale <locale>        Override locale (e.g. fr_FR.UTF-8, de_DE.UTF-8)
  --no-toggle              Skip single-instance toggle (allow multiple windows)
  --keep-open              Keep window open when it loses focus
  --headless-frames <N>    Render N frames headlessly for GPU verification
  -h, --help               Show this help message
```

To bind a custom key instead of `Alt+Space`, open **Deskbar → Preferences → Shortcuts**, add your shortcut, and set the action to `/boot/system/apps/RenkuSpotLight`.

</details>

---

## License

MIT — see [LICENSE](LICENSE).
