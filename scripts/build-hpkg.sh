#!/usr/bin/env bash
# Copyright 2026, RenkuOS Contributors.
# SPDX-License-Identifier: MIT
#
# Build a standalone RenkuOS/Haiku .hpkg package for RenkuSpotLight.
# Uses either the native /boot/system/bin/package tool (on RenkuOS) or the
# cross-host `package` tool from a Haiku/RenkuOS build tree (PACKAGE_TOOL env var).

set -euo pipefail
umask 022

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="${VERSION:-0.1.0}"
if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+(~[A-Za-z0-9.+]+)?$ ]]; then
  echo "Error: invalid VERSION '$VERSION' (expected semver like 0.1.0 or 0.1.0~rc1)" >&2
  exit 1
fi
HAIKU_BUILD="${HAIKU_BUILD:-$ROOT_DIR/../haiku-nvmm/generated.x86_64}"
TOOLS_DIR="$HAIKU_BUILD/objects/linux/x86_64/release/tools"
BINARY="${BINARY:-$ROOT_DIR/target/x86_64-unknown-haiku/release/renku-spotlight}"
PREFS_BINARY="${PREFS_BINARY:-$ROOT_DIR/target/x86_64-unknown-haiku/release/renku-spotlight-prefs}"
OUT_DIR="${OUT_DIR:-$ROOT_DIR/dist}"
PACKAGE_TOOL="${PACKAGE_TOOL:-}"

if [[ -z "$PACKAGE_TOOL" ]]; then
  if [[ -x "$TOOLS_DIR/package/package" ]]; then
    PACKAGE_TOOL="$TOOLS_DIR/package/package"
  elif command -v package >/dev/null 2>&1; then
    PACKAGE_TOOL="$(command -v package)"
  else
    echo "Error: Haiku 'package' tool not found. Set PACKAGE_TOOL=/path/to/package." >&2
    exit 1
  fi
fi

if [[ -d "$HAIKU_BUILD/objects/linux/lib" ]]; then
  export LD_LIBRARY_PATH="$HAIKU_BUILD/objects/linux/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi

for BIN in "$BINARY" "$PREFS_BINARY"; do
  if [[ ! -f "$BIN" ]]; then
    echo "Error: binary not found at $BIN. Build first with:" >&2
    echo "  cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku --bin renku-spotlight" >&2
    echo "  cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku --no-default-features --bin renku-spotlight-prefs" >&2
    exit 1
  fi
  if command -v readelf >/dev/null 2>&1; then
    RELOCS="$(readelf -rW "$BIN")"
    if grep -Fq "R_X86_64_TPOFF" <<<"$RELOCS"; then
      echo "Error: $BIN contains R_X86_64_TPOFF relocations unsupported by Haiku runtime_loader" >&2
      exit 1
    fi
  fi
done

STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT

mkdir -p "$STAGE_DIR/apps"
mkdir -p "$STAGE_DIR/bin"
mkdir -p "$STAGE_DIR/preferences"
mkdir -p "$STAGE_DIR/add-ons/RenkuSpotLight"
mkdir -p "$STAGE_DIR/data/deskbar/menu/Applications"
mkdir -p "$STAGE_DIR/data/deskbar/menu/Preferences"
mkdir -p "$STAGE_DIR/data/licenses"
mkdir -p "$STAGE_DIR/data/locale/catalogs/application/x-vnd.RenkuOS-Spotlight"
mkdir -p "$OUT_DIR"

cp "$BINARY" "$STAGE_DIR/apps/RenkuSpotLight"
chmod 0755 "$STAGE_DIR/apps/RenkuSpotLight"
cp "$PREFS_BINARY" "$STAGE_DIR/preferences/Spotlight"
chmod 0755 "$STAGE_DIR/preferences/Spotlight"

if ! command -v python3 >/dev/null 2>&1; then
  echo "Error: python3 is required to embed/verify Haiku ELF resources." >&2
  exit 1
fi

# Attach native Haiku HVIF vector icons + app signatures (ELF resources + BFS attributes)
if [[ -z "${RC_TOOL:-}" ]]; then
  RC_TOOL="$TOOLS_DIR/rc/rc"
  [[ -x "$RC_TOOL" ]] || RC_TOOL="$(command -v rc 2>/dev/null || true)"
fi
if [[ -z "${XRES_TOOL:-}" ]]; then
  XRES_TOOL="$TOOLS_DIR/xres"
  [[ -x "$XRES_TOOL" ]] || XRES_TOOL="$(command -v xres 2>/dev/null || true)"
fi
if [[ -z "${RESATTR_TOOL:-}" ]]; then
  RESATTR_TOOL="$TOOLS_DIR/resattr/resattr"
  [[ -x "$RESATTR_TOOL" ]] || RESATTR_TOOL="$(command -v resattr 2>/dev/null || true)"
fi
if [[ -z "${SETTYPE_TOOL:-}" ]]; then
  SETTYPE_TOOL="$TOOLS_DIR/settype"
  [[ -x "$SETTYPE_TOOL" ]] || SETTYPE_TOOL="$(command -v settype 2>/dev/null || true)"
fi

embed_rdef() {
  local target_bin="$1"
  local rdef_file="$2"
  local expected_sig="$3"
  local backend=""
  if [[ -x "$RC_TOOL" && -x "$XRES_TOOL" ]]; then
    local rsrc_tmp
    rsrc_tmp="$(mktemp "$STAGE_DIR/.rsrc.XXXXXX")"
    "$RC_TOOL" -o "$rsrc_tmp" "$rdef_file"
    "$XRES_TOOL" -o "$target_bin" "$rsrc_tmp"
    if [[ -x "$RESATTR_TOOL" ]]; then
      "$RESATTR_TOOL" -O -o "$target_bin" "$rsrc_tmp"
    fi
    if [[ -x "$SETTYPE_TOOL" ]]; then
      "$SETTYPE_TOOL" -t application/x-vnd.Be-elfexecutable "$target_bin"
    fi
    rm -f "$rsrc_tmp"
    backend="rc+xres"
  else
    python3 "$ROOT_DIR/scripts/embed-rdef.py" --require-bfs-attrs "$target_bin" "$rdef_file"
    backend="embed-rdef.py"
  fi
  python3 "$ROOT_DIR/scripts/embed-rdef.py" --verify "$target_bin" "$expected_sig" "$rdef_file"
  echo "[OK] Embedded & verified $(basename "$target_bin") resources via ${backend} (${expected_sig})"
}

embed_rdef "$STAGE_DIR/apps/RenkuSpotLight" \
  "$ROOT_DIR/packaging/RenkuSpotLight.rdef" \
  "application/x-vnd.RenkuOS-Spotlight"
embed_rdef "$STAGE_DIR/preferences/Spotlight" \
  "$ROOT_DIR/packaging/SpotlightPrefs.rdef" \
  "application/x-vnd.RenkuOS-SpotlightPrefs"

ln -sf "../apps/RenkuSpotLight" "$STAGE_DIR/bin/renku-spotlight"
ln -sf "../../../../apps/RenkuSpotLight" "$STAGE_DIR/data/deskbar/menu/Applications/Spotlight"
ln -sf "../../../../preferences/Spotlight" "$STAGE_DIR/data/deskbar/menu/Preferences/Spotlight"
cp "$ROOT_DIR/LICENSE" "$STAGE_DIR/data/licenses/MIT"

cp "$ROOT_DIR"/data/catalogs/*.catkeys \
  "$STAGE_DIR/data/locale/catalogs/application/x-vnd.RenkuOS-Spotlight/"

for plugin in "$ROOT_DIR"/sdk/examples/*.sh; do
  if [[ -f "$plugin" ]]; then
    cp "$plugin" "$STAGE_DIR/add-ons/RenkuSpotLight/"
    chmod 0755 "$STAGE_DIR/add-ons/RenkuSpotLight/$(basename "$plugin")"
  fi
done

sed "s/@VERSION@/$VERSION/g" "$ROOT_DIR/packaging/PackageInfo.in" > "$STAGE_DIR/.PackageInfo"

HPKG_PATH="$OUT_DIR/renku_spotlight-${VERSION}-1-x86_64.hpkg"
rm -f "$HPKG_PATH"
"$PACKAGE_TOOL" create -C "$STAGE_DIR" "$HPKG_PATH"
PKG_ATTRS="$("$PACKAGE_TOOL" list -a "$HPKG_PATH")"
for req_attr in "<BEOS:ICON" "<BEOS:APP_SIG" "<BEOS:TYPE"; do
  if ! grep -Fq "$req_attr" <<<"$PKG_ATTRS"; then
    echo "Error: $HPKG_PATH is missing required BFS attribute '$req_attr'!" >&2
    exit 1
  fi
done

PKG_PATHS="$("$PACKAGE_TOOL" list -p "$HPKG_PATH")"
for required in \
  "apps/RenkuSpotLight" \
  "preferences/Spotlight" \
  "bin/renku-spotlight" \
  "data/licenses/MIT" \
  "data/locale/catalogs/application/x-vnd.RenkuOS-Spotlight/en.catkeys"; do
  if ! grep -Fxq "$required" <<<"$PKG_PATHS"; then
    echo "Error: $HPKG_PATH is missing required entry '$required'!" >&2
    exit 1
  fi
done

echo "[OK] Built package: $HPKG_PATH"
"$PACKAGE_TOOL" list "$HPKG_PATH"
