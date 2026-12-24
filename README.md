# RenkuSpotLight

Spotlight-class unified launcher for **RenkuOS**, built in Rust with **GPUI (`gpui.rs`)** via [`ltouati/renku-gpui`](https://github.com/ltouati/renku-gpui) and Blade/Vulkan over Reverse Venus.

## Features

- **Borderless RenkuOS-Authentic UI (`780×480`):** Beveled `#D8D8D8`/`#E6E6E6` panel (no title tab), inset `#FFFFFF` search bar with `Alt+Space` keycap badge, 45/55 split results list (`#336698` steel-blue selection) and live preview pane, and bottom keyboard shortcut bar.
- **Pluggable `SearchProvider` Architecture:**
  - `ApplicationProvider` — scans `/boot/system/apps`, `/boot/system/preferences`, and `/boot/home/config/apps` with case-insensitive exact/prefix/word-boundary/subsequence fuzzy ranking.
  - `BfsQueryProvider` — runs bounded RenkuOS BFS live queries (`/bin/query`) with safe token sanitization and bounded 8 KiB file previews.
  - `CalculatorProvider` — pure-Rust recursive-descent arithmetic evaluator (`+ - * / ( )`) and binary/SI unit converter (`MiB`, `GiB`, `KiB`, `bytes`, `km`/`mi`, `C`/`F`).
  - `ActionProvider` — quick RenkuOS system actions (Light/Dark Mode, System Settings, Lock Screen, Sleep, Restart).
- **Full Localization (i18n):** Zero hardcoded UI strings; loads RenkuOS `.catkeys` catalogs from `/boot/system/data/locale/catalogs/application/x-vnd.RenkuOS-Spotlight/` or built-in catalogs (`en`, `fr`, `de`, `es`, `ja`) based on `LC_ALL`/`LC_MESSAGES`/`LANG` (or `--locale <lang>`).
- **Keyboard-First Navigation:** Type to search, `Up`/`Down` to select, `Enter` to open, `Alt+Enter` to reveal in Tracker, `Esc` to dismiss.

## Building & Testing

```bash
# Run host unit tests (fuzzy scorer, calculator, i18n .catkeys, bounded preview, providers)
cargo test --target x86_64-unknown-linux-gnu

# Cross-compile for RenkuOS x86_64
cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku
```

## Running on RenkuOS

```bash
# Interactive borderless overlay
./renku-spotlight

# Headless GPU verification with prefilled query and locale
./renku-spotlight --headless-frames 15 --query "128 MiB"
./renku-spotlight --headless-frames 10 --query "Media" --locale fr_FR.UTF-8
```

## License

MIT — see [LICENSE](LICENSE).
