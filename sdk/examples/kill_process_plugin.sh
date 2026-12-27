#!/bin/sh
# Copyright 2026, RenkuOS Contributors.
# SPDX-License-Identifier: MIT
#
# RenkuSpotLight SDK plugin: search and terminate running RenkuOS teams.
# Usage: type "kill <name>" in Spotlight, then press Enter to send SIGTERM.

if [ "$1" = "--execute" ]; then
  ACTION="$2"
  case "$ACTION" in
    kill:*)
      TID="${ACTION#kill:}"
      case "$TID" in
        ''|*[!0-9]*)
          printf 'Invalid team id: %s\n' "$TID" >&2
          exit 1
          ;;
      esac
      if [ "$TID" -le 10 ]; then
        printf 'Refusing to terminate protected kernel team %s\n' "$TID" >&2
        exit 1
      fi
      if kill -TERM "$TID" 2>/dev/null; then
        printf 'Sent SIGTERM to team %s.\n' "$TID"
        exit 0
      else
        printf 'Failed to terminate team %s.\n' "$TID" >&2
        exit 1
      fi
      ;;
    *)
      printf 'Unknown action: %s\n' "$ACTION" >&2
      exit 1
      ;;
  esac
fi

if [ "$1" != "--query" ]; then
  exit 0
fi

QUERY="$2"
FILTER=""
case "$QUERY" in
  kill\ *|KILL\ *)
    FILTER="$(printf '%s' "$QUERY" | sed 's/^[Kk][Ii][Ll][Ll][[:space:]]*//')"
    ;;
  kill|KILL)
    FILTER=""
    ;;
  *)
    exit 0
    ;;
esac

PS_BIN="/boot/system/bin/ps"
[ -x "$PS_BIN" ] || PS_BIN="ps"

"$PS_BIN" 2>/dev/null | awk -v filt="$FILTER" '
NR == 1 { next }
NF >= 5 {
  tid = $(NF - 3)
  if (tid !~ /^[0-9]+$/ || tid + 0 <= 10) next
  name = ""
  for (i = 1; i <= NF - 4; i++) {
    name = (i == 1 ? $i : name " " $i)
  }
  low = tolower(name)
  if (low ~ /(kernel_team|launch_daemon|registrar|app_server|input_server|package_daemon|mount_server|net_server|syslog_daemon|power_daemon|deskbar|tracker|renkuspotlight|kill_process_plugin)/) next
  if (filt != "" && index(low, tolower(filt)) == 0) next
  gsub(/\\/, "\\\\", name)
  gsub(/"/, "\\\"", name)
  gsub(/[\001-\037]/, " ", name)
  printf "{\"title\":\"Kill %s (PID %s)\",\"subtitle\":\"Send SIGTERM to team %s\",\"score\":9200,\"badges\":[\"Plugin\",\"Process\"],\"detail_lines\":[\"Team: %s\",\"PID: %s\"],\"execute_action\":\"kill:%s\"}\n", name, tid, tid, name, tid, tid
  count++
  if (count >= 10) exit
}
'
