#!/usr/bin/env bash
# Copyright 2026, RenkuOS Contributors.
# SPDX-License-Identifier: MIT
#
# Build a standalone RenkuOS/Haiku .hpkg package for RenkuSpotLight.
# Uses either the native /boot/system/bin/package tool (on RenkuOS) or the
# cross-host `package` tool from a Haiku/RenkuOS build tree (PACKAGE_TOOL env var).

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="${VERSION:-0.1.0}"
BINARY="${BINARY:-$ROOT_DIR/target/x86_64-unknown-haiku/release/renku-spotlight}"
PREFS_BINARY="${PREFS_BINARY:-$ROOT_DIR/target/x86_64-unknown-haiku/release/renku-spotlight-prefs}"
OUT_DIR="${OUT_DIR:-$ROOT_DIR/dist}"
PACKAGE_TOOL="${PACKAGE_TOOL:-}"

if [[ -z "$PACKAGE_TOOL" ]]; then
  if command -v package >/dev/null 2>&1; then
    PACKAGE_TOOL="$(command -v package)"
  elif [[ -x "/home/ltouati/projects/haiku/haiku-nvmm/generated.x86_64/objects/linux/x86_64/release/tools/package/package" ]]; then
    PACKAGE_TOOL="/home/ltouati/projects/haiku/haiku-nvmm/generated.x86_64/objects/linux/x86_64/release/tools/package/package"
    export LD_LIBRARY_PATH="/home/ltouati/projects/haiku/haiku-nvmm/generated.x86_64/objects/linux/lib:${LD_LIBRARY_PATH:-}"
  else
    echo "Error: Haiku 'package' tool not found. Set PACKAGE_TOOL=/path/to/package." >&2
    exit 1
  fi
fi

if [[ ! -f "$BINARY" || ! -f "$PREFS_BINARY" ]]; then
  echo "Error: binaries not found at $BINARY / $PREFS_BINARY. Build first with:" >&2
  echo "  cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku --bin renku-spotlight" >&2
  echo "  cargo build -Z build-std=std,panic_unwind --release --target x86_64-unknown-haiku --no-default-features --bin renku-spotlight-prefs" >&2
  exit 1
fi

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

# Attach native Haiku HVIF vector icons + app signatures (ELF resources + BFS attributes via resattr)
RC_TOOL="${RC_TOOL:-/home/ltouati/projects/haiku/haiku-nvmm/generated.x86_64/objects/linux/x86_64/release/tools/rc/rc}"
XRES_TOOL="${XRES_TOOL:-/home/ltouati/projects/haiku/haiku-nvmm/generated.x86_64/objects/linux/x86_64/release/tools/xres}"
RESATTR_TOOL="${RESATTR_TOOL:-/home/ltouati/projects/haiku/haiku-nvmm/generated.x86_64/objects/linux/x86_64/release/tools/resattr/resattr}"
if [[ -x "$RC_TOOL" && -x "$XRES_TOOL" && -f "$ROOT_DIR/packaging/RenkuSpotLight.rdef" ]]; then
  "$RC_TOOL" -o "$STAGE_DIR/app.rsrc" "$ROOT_DIR/packaging/RenkuSpotLight.rdef"
  "$XRES_TOOL" -o "$STAGE_DIR/apps/RenkuSpotLight" "$STAGE_DIR/app.rsrc"
  if [[ -x "$RESATTR_TOOL" ]]; then
    "$RESATTR_TOOL" -O -o "$STAGE_DIR/apps/RenkuSpotLight" "$STAGE_DIR/app.rsrc"
  fi
  "$RC_TOOL" -o "$STAGE_DIR/prefs.rsrc" "$ROOT_DIR/packaging/SpotlightPrefs.rdef"
  "$XRES_TOOL" -o "$STAGE_DIR/preferences/Spotlight" "$STAGE_DIR/prefs.rsrc"
  if [[ -x "$RESATTR_TOOL" ]]; then
    "$RESATTR_TOOL" -O -o "$STAGE_DIR/preferences/Spotlight" "$STAGE_DIR/prefs.rsrc"
  fi
  rm -f "$STAGE_DIR/app.rsrc" "$STAGE_DIR/prefs.rsrc"
  echo "[OK] Embedded HVIF icons + BFS attributes into RenkuSpotLight and Spotlight Preferences"
fi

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

echo "[OK] Built package: $HPKG_PATH"
"$PACKAGE_TOOL" list "$HPKG_PATH"
