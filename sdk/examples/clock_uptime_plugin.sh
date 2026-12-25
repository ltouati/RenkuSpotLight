#!/bin/sh
# Copyright 2026, RenkuOS Contributors.
# SPDX-License-Identifier: MIT
#
# Sample RenkuSpotLight runtime capability plugin demonstrating both
# `--query <text>` search items and `--execute <action_id>` custom actions.
# Copy to /boot/home/config/non-packaged/add-ons/RenkuSpotLight/ and chmod +x.

if [ "$1" = "--execute" ]; then
  case "$2" in
    sync-disks)
      sync
      printf 'Filesystem buffers synced.\n'
      exit 0
      ;;
    *)
      printf 'Unknown action: %s\n' "$2" >&2
      exit 1
      ;;
  esac
fi

QUERY=""
if [ "$1" = "--query" ]; then
  QUERY="$2"
fi

case "$QUERY" in
  date|time|now)
    NOW="$(date '+%Y-%m-%d %H:%M:%S %Z')"
    printf '{"title":"%s","subtitle":"Current system date & time","score":9500,"badges":["Plugin","Clock"],"copy_value":"%s"}\n' "$NOW" "$NOW"
    ;;
  uptime)
    UP="$(uptime | tr '"' "'")"
    printf '{"title":"System Uptime","subtitle":"%s","score":9500,"badges":["Plugin","System"],"detail_lines":["%s"],"copy_value":"%s"}\n' "$UP" "$UP" "$UP"
    ;;
  sync)
    printf '{"title":"Sync Filesystem Buffers","subtitle":"Flush pending writes to disk","score":9000,"badges":["Plugin","Action"],"execute_action":"sync-disks"}\n'
    ;;
esac
