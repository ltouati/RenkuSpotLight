# RenkuSpotLight

A fast, borderless, Spotlight-class unified launcher for **RenkuOS**, built in Rust with **GPUI (`gpui.rs`)** via [`ltouati/renku-gpui`](https://github.com/ltouati/renku-gpui) and Blade/Vulkan.

![RenkuSpotLight — Live PDF Search with Embedded Quick Look Preview](docs/screenshots/spotlight-preview-pdf.png)

## Screenshots

| Embedded Markdown Preview | Dark Mode & Recent Launches |
| :---: | :---: |
| ![Embedded Markdown Preview](docs/screenshots/spotlight-preview-markdown.png) | ![Dark Mode & Recent Launches](docs/screenshots/spotlight-dark-recents.png) |

| Developer Tools & Color Swatch | Spotlight Preferences (Light) |
| :---: | :---: |
| ![Color Swatch & Converter](docs/screenshots/spotlight-devtools.png) | ![Spotlight Preferences — General](docs/screenshots/spotlight-prefs-general.png) |

| Spotlight Preferences — Privacy & Plugins (Dark) |
| :---: |
| ![Spotlight Preferences — Privacy & Plugins](docs/screenshots/spotlight-prefs-privacy-dark.png) |

---

## Features

- **Borderless RenkuOS-Authentic UI (`920×580`, centered at 19% from top):**
  - Classic RenkuOS beveled chrome (`#D8D8D8`/`#E6E6E6`, `1px #7A7A7A` outer border + `1px #FFFFFF` inner bevel, `#336698` steel-blue selection) with automatic Light and Dark mode adaptation.
  - **Moveable & Resizable:** Grab the top `12px` drag handle (or `Alt+Drag` anywhere) to move; grab the bottom-right resize grip to resize dynamically (min `560×360`).
  - **Classic RenkuOS Vertical Scrollbars:** Appear automatically on both the results list and the preview canvas, with clickable arrows, mouse-wheel scrolling, and arrow-key auto-scroll.
  - **Full Pointer & Keyboard Ergonomics:** Single-click a row to select, double-click to open, press `Shift+Space` (or `Alt+Y` / **Quick Look**) to pop out a file in full `RenkuQuickLook`, use `Alt+V`/`Ctrl+V` paste, `Home`/`End`, `Ctrl+A`/`E`/`U`/`K`/`W`, `PageUp`/`PageDown`, two-stage `Esc` (cancel confirmation → clear query → close), automatic dismiss-on-focus-loss, inline two-step confirmation for destructive actions (`Empty Trash`, `Restart`, `Shut Down`, `kill`), and **Reveal & Select in Tracker** (`Alt+Enter`).
- **Pluggable `SearchProvider` Engine:**
  - **Applications & Running-App Switcher:** Scans `/boot/system/apps`, `/boot/system/preferences`, and `/boot/home/config/*` (resolving folder-packaged apps such as `Pe`, `Vision`, and `HaikuRemoteDesktop`), detects running GUI apps via `BRoster` with a live **Running** indicator, and focuses active windows via `BRoster::ActivateApp()`.
  - **Local Frecency & Recent Launches:** Learns from your launches locally (`frecency.conf`), boosts frequently/recently used items per query prefix, and surfaces recent launches when the search bar is empty.
  - **Files, Structured Filters & Indexed BFS Attributes + Embedded Quick Look Preview:** Runs non-blocking cancellable background queries across mounted BFS volumes (case-insensitive name globs, `kind:` / `ext:` / `in:` filters, plus indexed People `META:*`, Mail `MAIL:*`, and Media `Audio:*`/`Media:*` attributes) and timeout-guarded capability plugins. Renders rich inline previews via `renku-quicklook` (`renku_quicklook::embed`) — images/RAW/HEIC, animated GIF/WebP, SVG/SVGZ + Source, Font specimens, CSV/TSV tables + Source, multi-page PDFs with `< 1/N >` paging, formatted Markdown + Source, 150+ language syntax-highlighted code, folders, BFS attributes, and non-autoplaying audio/video cover art + metadata. Decodes run asynchronously with a 16 MiB LRU cache, 3-slot GPU atlas reclamation, 90 ms typing debounce, and 0.0% idle CPU. Press `Shift+Space` (or click **Quick Look**) to pop out into full `/boot/system/apps/RenkuQuickLook` (preserving the current PDF page) and close Spotlight.
  - **Developer & Productivity Tools (Pure Rust, zero latency):**
    - **Color Swatch & Converter:** `#336698`, `#f0a`, or `rgb(51, 102, 152)` — live beveled color swatch in the preview pane + copy Hex / CSS / Haiku `rgb_color`.
    - **Base Converter:** `0xff`, `0b101010`, `0o755`, `255 to hex`, `42 to bin`.
    - **UUIDv4 & Timestamp / Epoch:** `uuid`, `now`, `epoch`, `iso`, or paste any Unix timestamp (`1766677200`) to convert to UTC ISO-8601.
    - **Quick Terminal Command:** `> <cmd>` executes in a new Terminal window.
    - **Web / GitHub / Haiku Docs Search:** `web <query>`, `gh <query>`, `haiku <query>` opens directly in WebPositive.
  - **Inline Calculator & Unit Converter:** Pure-Rust recursive-descent arithmetic (`+ - * / ( )`) and unit conversions (`MiB`, `GiB`, `KiB`, `bytes`, `km`/`mi`, `C`/`F`) with comma formatting and native `be_clipboard` copying.
  - **System, Desktop & Settings Actions:** Take Screenshot / Screenshot in 3s, Open Home / Desktop / Trash, Empty Trash, Toggle Light/Dark Mode, Copy Local IP Address, Check System Updates (`pkgman full-sync`), HaikuDepot, Activity Monitor, Open Terminal, Restart Tracker / Deskbar, Start Screen Saver, Direct Settings shortcuts (Network, Display, Sound, Bluetooth, Shortcuts, Appearance, Spotlight), Restart, and Shut Down.
  - **Bundled Runtime SDK Plugins (`/boot/system/add-ons/RenkuSpotLight/`):** Clock/Uptime/Sync (`clock_uptime_plugin.sh`), Process Terminator (`kill <name>` via `kill_process_plugin.sh`), and Recent Files & Tracker Bookmarks (`recent` / `bookmarks` via `recent_files_plugin.sh`).
- **Dedicated Tabbed Preferences App (`/boot/system/preferences/Spotlight`, 0.0% idle CPU):**
  - Open **Deskbar → Preferences → Spotlight** with native Haiku `BTabView` tabs:
    - **General:** Toggle individual search categories, **Dismiss when clicking outside**, **Clear Recent History**, and **Install Alt+Space Shortcut**.
    - **Privacy & Plugins:** Manage excluded directories with a native Haiku `BFilePanel` **Browse…** folder picker or path entry, reset defaults, and open the Plugins folder.
  - Persists to `/boot/home/config/settings/RenkuSpotLight/settings.conf` with sensible RenkuOS defaults:
    - `/boot/home/config/settings`
    - `/boot/home/config/cache`
    - `/boot/home/.cache`
    - `/boot/home/Desktop/Trash`
    - `/boot/system/cache`
    - `/boot/system/develop`
    - `/boot/system/lib`
    - `/boot/system/packages/administrative`
    - `/boot/system/var`
- **Single-Instance `Alt+Space` Toggle:**
  - Pressing `Alt+Space` opens Spotlight if closed and dismisses it cleanly if already open (atomic `0600` PID guard at `/boot/home/config/cache/RenkuSpotLight/spotlight.pid`).
- **Full Localization (`.catkeys`):**
  - Zero hardcoded user-facing strings; loads installed catalogs from `/boot/system/data/locale/catalogs/application/x-vnd.RenkuOS-Spotlight/` or built-in catalogs (`en`, `fr`, `de`, `es`, `ja`) based on `LC_ALL`/`LC_MESSAGES`/`LANG` (or `--locale`).

---

## Installing the `.hpkg` Package on RenkuOS

Copy `dist/renku_spotlight-0.1.0-1-x86_64.hpkg` to your RenkuOS machine and install it into `/boot/system/packages/`:

```bash
cp renku_spotlight-0.1.0-1-x86_64.hpkg /boot/system/packages/
```

This installs:
- `/boot/system/apps/RenkuSpotLight` (and `/boot/system/bin/renku-spotlight`)
- `/boot/system/preferences/Spotlight` (Deskbar → **Preferences → Spotlight**)
- Deskbar Applications menu entry (`RenkuSpotLight`)
- Localization catalogs under `/boot/system/data/locale/catalogs/application/x-vnd.RenkuOS-Spotlight/`

---

## Global `Alt+Space` Shortcut Setup

### Option A — One-Click CLI Flag (Recommended)
Run once after installing the `.hpkg`:

```bash
renku-spotlight --install-shortcut
```

Or click **Install Alt+Space Shortcut** directly inside the **Settings** panel.
This writes a native `ShortcutsSpec` entry into `/boot/home/config/settings/shortcuts_settings`, which `input_server`'s `shortcut_catcher` reloads live (no reboot required).

### Option B — Manual Setup via Shortcuts Preflet
1. Open **Deskbar → Preferences → Shortcuts**.
2. Click **Add**, select **Command (`Alt`) + Space**, and set Action to `/boot/system/apps/RenkuSpotLight`.
3. Click **Save**.

---

## Command-Line Options

```text
Usage: renku-spotlight [options]
  --install-shortcut       Register global Alt+Space shortcut in shortcuts_settings
  --query <text>           Pre-fill the search query on startup
  --locale <locale>        Override locale (e.g. fr_FR.UTF-8, de_DE.UTF-8)
  --no-toggle              Skip single-instance toggle (allow multiple instances)
  --keep-open              Keep window open when it loses focus (ignore dismiss-on-blur)
  --headless-frames <N>    Render N frames headlessly for GPU verification
  -h, --help               Show this help message
```

---

## Building From Source & Packaging

### 1. Run Host Unit Tests
```bash
cargo test --target x86_64-unknown-linux-gnu
```

### 2. Cross-Compile for RenkuOS (`x86_64-unknown-haiku`)
Requires a RenkuOS/Haiku `x86_64` sysroot (see [`ltouati/renku-gpui`](https://github.com/ltouati/renku-gpui) `scripts/setup-sysroot.sh`) and `nightly-2026-11-03` (`rust-src` component):

```bash
cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku --bin renku-spotlight
cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku --no-default-features --bin renku-spotlight-prefs
```

### 3. Build the `.hpkg` Package
```bash
./scripts/build-hpkg.sh
# Output: dist/renku_spotlight-0.1.0-1-x86_64.hpkg
```

---

## CI Pipeline

GitHub Actions (`.github/workflows/ci.yml`) automatically runs on every push and pull request to `main`:
- Full Rust unit test suite (`fuzzy`, `calc`, `devtools`, `i18n`, `quicklook`, `providers`, `bfs_query`, `frecency`, `plugins`, `settings`, `instance`, `shortcut`, `text_edit`)
- Packaging script syntax check (`bash -n scripts/build-hpkg.sh`) and `.catkeys` catalog header validation

---

## License

MIT — see [LICENSE](LICENSE).

---

## Capability Plugin SDK (Runtime Add-Ons)

RenkuSpotLight automatically discovers and loads executable capability plugins at runtime from:
- `/boot/home/config/non-packaged/add-ons/RenkuSpotLight/`
- `/boot/home/config/add-ons/RenkuSpotLight/`
- `/boot/system/add-ons/RenkuSpotLight/`

### Writing a Plugin in Rust (`sdk/renku-spotlight-sdk`)
Add `renku-spotlight-sdk` (zero external dependencies) to your crate:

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

### Writing a Script Plugin (Shell / Python / Any Language)
Any executable accepting `--query <text>` (printing newline-delimited JSON objects with `open_path`, `copy_value`, or `execute_action`) and optionally `--execute <action_id>` works out of the box (see [`sdk/examples/clock_uptime_plugin.sh`](sdk/examples/clock_uptime_plugin.sh)):

```bash
mkdir -p /boot/home/config/non-packaged/add-ons/RenkuSpotLight
cp sdk/examples/clock_uptime_plugin.sh /boot/home/config/non-packaged/add-ons/RenkuSpotLight/
chmod +x /boot/home/config/non-packaged/add-ons/RenkuSpotLight/clock_uptime_plugin.sh
```
