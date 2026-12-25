# RenkuSpotLight

A fast, borderless, Spotlight-class unified launcher for **RenkuOS**, built in Rust with **GPUI (`gpui.rs`)** via [`ltouati/renku-gpui`](https://github.com/ltouati/renku-gpui) and Blade/Vulkan.

---

## Features

- **Borderless RenkuOS-Authentic UI (`860×520`, centered at 21% from top):**
  - Classic RenkuOS beveled chrome (`#D8D8D8`/`#E6E6E6`, `1px #7A7A7A` outer border + `1px #FFFFFF` inner bevel, `#336698` steel-blue selection).
  - **Moveable & Resizable:** Grab the top `12px` drag handle (or `Alt+Drag` anywhere) to move; grab the bottom-right resize grip to resize dynamically (min `560×360`).
  - **Classic RenkuOS Vertical Scrollbar:** Appears automatically when results exceed the visible height, with clickable `^`/`v` arrows, mouse-wheel scrolling, and arrow-key auto-scroll.
  - **Full Pointer & Keyboard Ergonomics:** Single-click a row to select, double-click to open, or click the primary **Open / Copy / Run** and **Reveal in Tracker** buttons, **Clear**, or **Esc Close**.
- **Pluggable `SearchProvider` Engine:**
  - **Applications:** Scans `/boot/system/apps`, `/boot/system/preferences`, and `/boot/home/config/apps` with case-insensitive exact > prefix > word-boundary > substring > subsequence ranking.
  - **Files (Native Live BFS `BQuery`):** Queries mounted BFS volumes directly through a stack-allocated RAII `BQuery` + `BVolumeRoster` C-ABI bridge (zero leaked query handles, bounded hit cap, and cancellation support) with bounded 8 KiB file previews.
  - **Developer & Productivity Tools (Pure Rust, zero latency):**
    - **Color Swatch & Converter:** `#336698`, `#f0a`, or `rgb(51, 102, 152)` — live beveled color swatch in the preview pane + copy Hex / CSS / Haiku `rgb_color`.
    - **Base Converter:** `0xff`, `0b101010`, `0o755`, `255 to hex`, `42 to bin`.
    - **UUIDv4 & Timestamp / Epoch:** `uuid`, `now`, `epoch`, `iso`, or paste any Unix timestamp (`1766677200`) to convert to UTC ISO-8601.
    - **Quick Terminal Command:** `> <cmd>` executes in a new Terminal window.
    - **Web / GitHub / Haiku Docs Search:** `web <query>`, `gh <query>`, `haiku <query>` opens directly in WebPositive.
  - **Inline Calculator & Unit Converter:** Pure-Rust recursive-descent arithmetic (`+ - * / ( )`) and unit conversions (`MiB`, `GiB`, `KiB`, `bytes`, `km`/`mi`, `C`/`F`) with comma formatting and native `be_clipboard` copying.
  - **System, Desktop & Settings Actions:** Take Screenshot / Screenshot in 3s, Open Home / Desktop / Trash, Empty Trash, Toggle Light/Dark Mode, Copy Local IP Address, Check System Updates (`pkgman full-sync`), HaikuDepot, Activity Monitor, Open Terminal, Restart Tracker / Deskbar, Start Screen Saver, Direct Settings shortcuts (Network, Display, Sound, Bluetooth, Shortcuts, Appearance, Spotlight), Restart, and Shut Down.
  - **Bundled Runtime SDK Plugins (`/boot/system/add-ons/RenkuSpotLight/`):** Clock/Uptime/Sync (`clock_uptime_plugin.sh`), Process Terminator (`kill <name>` via `kill_process_plugin.sh`), and Recent Files & Tracker Bookmarks (`recent` / `bookmarks` via `recent_files_plugin.sh`).
- **Dedicated Preferences App (`/boot/system/preferences/Spotlight`):**
  - Open **Deskbar → Preferences → Spotlight** (or click **Settings** in the launcher top bar) to add, remove, or reset excluded directories, open the Plugins folder, or register the `Alt+Space` global shortcut.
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
  - Pressing `Alt+Space` opens Spotlight if closed and dismisses it cleanly if already open (PID guard at `/tmp/renku-spotlight.pid`).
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
  --settings               Open directly to the Excluded Directories settings panel
  --query <text>           Pre-fill the search query on startup
  --locale <locale>        Override locale (e.g. fr_FR.UTF-8, de_DE.UTF-8)
  --no-toggle              Skip single-instance toggle (allow multiple instances)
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
cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku
```

### 3. Build the `.hpkg` Package
```bash
./scripts/build-hpkg.sh
# Output: dist/renku_spotlight-0.1.0-1-x86_64.hpkg
```

---

## CI Pipeline

GitHub Actions (`.github/workflows/ci.yml`) automatically runs on every push and pull request to `main`:
- Full Rust unit test suite (`fuzzy`, `calc`, `i18n`, `preview`, `providers`, `settings`, `instance`, `shortcut`)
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
