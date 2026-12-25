#!/bin/sh
# Copyright 2026, RenkuOS Contributors.
# SPDX-License-Identifier: MIT
#
# RenkuSpotLight SDK plugin: surface Tracker bookmarks and recently modified
# user files in /boot/home when typing "recent" or "bookmarks".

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

emit_path() {
  P="$1"
  BADGE="$2"
  SCORE="$3"
  [ -e "$P" ] || return
  BASE="$(basename "$P")"
  if [ -n "$FILTER" ]; then
    LOW_B="$(printf '%s' "$BASE" | tr 'A-Z' 'a-z')"
    case "$LOW_B" in
      *"$FILTER"*) ;;
      *) return ;;
    esac
  fi
  ESC_B="$(printf '%s' "$BASE" | sed 's/\\/\\\\/g; s/"/\\"/g')"
  ESC_P="$(printf '%s' "$P" | sed 's/\\/\\\\/g; s/"/\\"/g')"
  printf '{"title":"%s","subtitle":"%s","score":%s,"badges":["Plugin","%s"],"open_path":"%s"}\n' \
    "$ESC_B" "$ESC_P" "$SCORE" "$BADGE" "$ESC_P"
}

COUNT=0

# 1. Tracker Go bookmarks (if present)
GO_DIR="/boot/home/config/settings/Tracker/Go"
if [ -d "$GO_DIR" ]; then
  for item in "$GO_DIR"/*; do
    [ -e "$item" ] || continue
    emit_path "$item" "Bookmark" 9300
    COUNT=$((COUNT + 1))
    [ "$COUNT" -ge 10 ] && exit 0
  done
fi

# 2. Recently modified files in common user folders
for dir in /boot/home/Desktop /boot/home/Documents /boot/home/Downloads /boot/home; do
  [ -d "$dir" ] || continue
  for name in $(ls -1t "$dir" 2>/dev/null | head -n 8); do
    case "$name" in
      .*|Trash|config|mail) continue ;;
    esac
    full="$dir/$name"
    [ -f "$full" ] || continue
    emit_path "$full" "Recent" 8800
    COUNT=$((COUNT + 1))
    [ "$COUNT" -ge 10 ] && exit 0
  done
done
