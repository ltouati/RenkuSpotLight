#!/bin/sh
# Copyright 2026, RenkuOS Contributors.
# SPDX-License-Identifier: MIT
#
# RenkuSpotLight SDK plugin: surface Tracker bookmarks and recently modified
# user files in $HOME when typing "recent" or "bookmarks".

if [ "$1" != "--query" ]; then
  exit 0
fi

QUERY_LOW="$(printf '%s' "$2" | tr 'A-Z' 'a-z')"
case "$QUERY_LOW" in
  recent|recent\ *|bookmarks|bookmark|bookmarks\ *) ;;
  *) exit 0 ;;
esac

FILTER=""
case "$QUERY_LOW" in
  *\ *) FILTER="${QUERY_LOW#* }" ;;
esac

HOME_DIR="${HOME:-/boot/home}"

emit_path() {
  P="$1"
  BADGE="$2"
  SCORE="$3"
  [ -e "$P" ] || return
  BASE="$(basename -- "$P")"
  if [ -n "$FILTER" ]; then
    LOW_B="$(printf '%s' "$BASE" | tr 'A-Z' 'a-z')"
    case "$LOW_B" in
      *"$FILTER"*) ;;
      *) return ;;
    esac
  fi
  ESC_B="$(printf '%s' "$BASE" | tr -d '\000-\037' | sed 's/\\/\\\\/g; s/"/\\"/g')"
  ESC_P="$(printf '%s' "$P" | tr -d '\000-\037' | sed 's/\\/\\\\/g; s/"/\\"/g')"
  printf '{"title":"%s","subtitle":"%s","score":%s,"badges":["Plugin","%s"],"open_path":"%s"}\n' \
    "$ESC_B" "$ESC_P" "$SCORE" "$BADGE" "$ESC_P"
}

{
  # 1. Tracker Go bookmarks (if present)
  GO_DIR="$HOME_DIR/config/settings/Tracker/Go"
  if [ -d "$GO_DIR" ]; then
    for item in "$GO_DIR"/*; do
      [ -e "$item" ] || continue
      emit_path "$item" "Bookmark" 9300
    done
  fi

  # 2. Recently modified files in common user folders (line-safe, zero word-splitting/globbing)
  for dir in "$HOME_DIR/Desktop" "$HOME_DIR/Documents" "$HOME_DIR/Downloads" "$HOME_DIR"; do
    [ -d "$dir" ] || continue
    ls -1t -- "$dir" 2>/dev/null | head -n 8 | while IFS= read -r name; do
      case "$name" in
        ''|.*|Trash|config|mail) continue ;;
      esac
      full="$dir/$name"
      [ -f "$full" ] || continue
      emit_path "$full" "Recent" 8800
    done
  done
} | head -n 10
