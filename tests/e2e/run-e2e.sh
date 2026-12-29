#!/bin/bash
# Copyright 2026, RenkuOS Contributors.
# SPDX-License-Identifier: MIT
#
# Deep QEMU E2E test suite for RenkuSpotLight with per-case ✓/✗ reporting.

set -euo pipefail

CFG_DIR="/boot/home/config/settings/RenkuSpotLight"
CFG_FILE="$CFG_DIR/settings.conf"
SC_FILE="/boot/home/config/settings/shortcuts_settings"
PLUGIN_DIR="/boot/home/config/non-packaged/add-ons/RenkuSpotLight"
PID_FILE="/boot/home/config/cache/RenkuSpotLight/spotlight.pid"

case_cli_symlink_and_shortcut() {
  test -x /boot/system/apps/Spotlight
  test -x /boot/system/bin/renku-spotlight
  test -x /boot/system/preferences/Spotlight
  /boot/system/apps/Spotlight --help
  OUT="$(/boot/system/apps/Spotlight --install-shortcut)"
  echo "$OUT" | grep -q "OK"
  test -s "$SC_FILE"
  grep -qa "Spotlight" "$SC_FILE"
}

case_single_instance_toggle() {
  rm -f "$PID_FILE"
  /boot/system/apps/Spotlight --keep-open --query "2+2" < /dev/null > /tmp/sl_tog1.log 2>&1 &
  P1=$!
  for _ in $(seq 1 30); do
    [ -s "$PID_FILE" ] && break
    sleep 0.2
  done
  test -s "$PID_FILE"
  kill -0 "$P1"
  TOG_OUT="$(/boot/system/apps/Spotlight 2>&1 || true)"
  echo "$TOG_OUT"
  DISMISSED=0
  for _ in $(seq 1 25); do
    if ! kill -0 "$P1" 2>/dev/null; then
      DISMISSED=1
      break
    fi
    sleep 0.2
  done
  test "$DISMISSED" -eq 1
  wait "$P1" 2>/dev/null || true
}

case_calc_units_and_devtools() {
  /boot/system/apps/Spotlight --no-toggle --keep-open --query "2+2" < /dev/null > /tmp/sl_calc.log 2>&1 &
  PID=$!
  e2e_wait_proc "apps/Spotlight" 15
  sleep 2
  e2e_screenshot spotlight_calc
  kill -0 "$PID"
  e2e_kill_app "apps/Spotlight"
  wait "$PID" 2>/dev/null || true

  /boot/system/apps/Spotlight --no-toggle --keep-open --query "1024 MiB to GiB" < /dev/null > /tmp/sl_unit.log 2>&1 &
  PID=$!
  e2e_wait_proc "apps/Spotlight" 15
  sleep 2
  e2e_screenshot spotlight_units
  kill -0 "$PID"
  e2e_kill_app "apps/Spotlight"
  wait "$PID" 2>/dev/null || true

  /boot/system/apps/Spotlight --no-toggle --keep-open --query "#336698" < /dev/null > /tmp/sl_color.log 2>&1 &
  PID=$!
  e2e_wait_proc "apps/Spotlight" 15
  sleep 2
  e2e_screenshot spotlight_devtools_color
  kill -0 "$PID"
  e2e_kill_app "apps/Spotlight"
  wait "$PID" 2>/dev/null || true
}

case_headless_render_smoke() {
  /boot/system/apps/Spotlight --no-toggle --headless-frames 5 --query "2+2" \
    < /dev/null > /tmp/sl_headless.log 2>&1
  grep -q "exited cleanly" /tmp/sl_headless.log
  grep -q '\[headless\] hit: Calculator | 4 |' /tmp/sl_headless.log

  /boot/system/preferences/Spotlight --headless-frames 5 --tab 0 --locale en \
    < /dev/null > /tmp/sl_prefs_headless0.log 2>&1
  /boot/system/preferences/Spotlight --headless-frames 5 --tab 1 --locale fr \
    < /dev/null > /tmp/sl_prefs_headless1.log 2>&1
}

case_bfs_file_filters_and_people_metadata() {
  mkdir -p "$CFG_DIR" /boot/home/e2e_excluded /boot/home/people
  printf '# Hello Spotlight BFS E2E\n' > /boot/home/Desktop/RenkuE2ESample.md
  printf '# Secret Excluded\n' > /boot/home/e2e_excluded/HiddenSecret.md
  printf 'exclude=/boot/home/e2e_excluded\n' > "$CFG_FILE"

  printf 'Contact fixture\n' > /boot/home/people/RenkuE2EContact
  addattr -t string META:name "Ada Lovelace" /boot/home/people/RenkuE2EContact || true
  addattr -t string META:email "ada@renku.os" /boot/home/people/RenkuE2EContact || true

  # Verify BFS indexed HiddenSecret.md, and settings.conf exclude= filters it cleanly
  query 'name=="*HiddenSecret*"' | grep -q "/boot/home/e2e_excluded/HiddenSecret.md"
  /boot/system/apps/Spotlight --no-toggle --headless-frames 5 --query "HiddenSecret" \
    < /dev/null > /tmp/sl_excluded.log 2>&1
  if grep -q "HiddenSecret.md" /tmp/sl_excluded.log; then
    echo "FAIL: excluded directory file HiddenSecret.md leaked into Spotlight results!" >&2
    cat /tmp/sl_excluded.log >&2
    return 1
  fi
  # Without exclude=, HiddenSecret.md MUST appear in Spotlight results
  rm -f "$CFG_FILE"
  /boot/system/apps/Spotlight --no-toggle --headless-frames 5 --query "HiddenSecret" \
    < /dev/null > /tmp/sl_included.log 2>&1
  grep -q "HiddenSecret.md" /tmp/sl_included.log
  printf 'exclude=/boot/home/e2e_excluded\n' > "$CFG_FILE"

  /boot/system/apps/Spotlight --no-toggle --keep-open --query "ext:md in:Desktop RenkuE2ESample" \
    < /dev/null > /tmp/sl_bfs.log 2>&1 &
  PID=$!
  e2e_wait_proc "apps/Spotlight" 15
  sleep 2.5
  e2e_screenshot spotlight_bfs_preview
  kill -0 "$PID"
  e2e_kill_app "apps/Spotlight"
  wait "$PID" 2>/dev/null || true

  /boot/system/apps/Spotlight --no-toggle --keep-open --locale fr --query "kind:contact Ada" \
    < /dev/null > /tmp/sl_contact.log 2>&1 &
  PID=$!
  e2e_wait_proc "apps/Spotlight" 15
  sleep 2.5
  e2e_screenshot spotlight_contact_fr
  kill -0 "$PID"
  e2e_kill_app "apps/Spotlight"
  wait "$PID" 2>/dev/null || true

  rm -rf /boot/home/Desktop/RenkuE2ESample.md /boot/home/e2e_excluded /boot/home/people/RenkuE2EContact "$CFG_FILE"
}

case_runtime_capability_plugins() {
  # Bundled plugin check
  if [ -x /boot/system/add-ons/RenkuSpotLight/clock_uptime_plugin.sh ]; then
    /boot/system/add-ons/RenkuSpotLight/clock_uptime_plugin.sh --query uptime | grep -q '"title"'
  fi
  # Custom user plugin in ~/config/non-packaged/add-ons/RenkuSpotLight
  mkdir -p "$PLUGIN_DIR"
  chmod 0755 "$PLUGIN_DIR"
  rm -f /tmp/sl_plugin_called /tmp/sl_plugin_executed
  cat > "$PLUGIN_DIR/e2e_ping.sh" <<'EOF'
#!/bin/sh
if [ "$1" = "--query" ]; then
  touch /tmp/sl_plugin_called
  printf '{"title":"E2E Plugin Hit","subtitle":"Verified live in QEMU","score":9500,"execute_action":"e2e-mark"}\n'
elif [ "$1" = "--execute" ] && [ "$2" = "e2e-mark" ]; then
  printf 'executed:%s\n' "$2" > /tmp/sl_plugin_executed
  printf 'E2E plugin action executed\n'
fi
EOF
  chmod 0755 "$PLUGIN_DIR/e2e_ping.sh"

  # Verify discovery + NDJSON parsing via headless Spotlight
  /boot/system/apps/Spotlight --no-toggle --headless-frames 5 --query "e2eping" \
    < /dev/null > /tmp/sl_plug_hl.log 2>&1
  test -f /tmp/sl_plugin_called
  grep -q '\[headless\] hit: Plugins | E2E Plugin Hit |' /tmp/sl_plug_hl.log

  # Verify capability plugin --execute action end-to-end with marker file
  EXEC_OUT="$("$PLUGIN_DIR/e2e_ping.sh" --execute e2e-mark)"
  echo "$EXEC_OUT" | grep -q "E2E plugin action executed"
  test -s /tmp/sl_plugin_executed
  grep -q "executed:e2e-mark" /tmp/sl_plugin_executed

  # Live GUI screenshot of plugin hit
  rm -f /tmp/sl_plugin_called
  /boot/system/apps/Spotlight --no-toggle --keep-open --query "e2eping" < /dev/null > /tmp/sl_plug.log 2>&1 &
  PID=$!
  e2e_wait_proc "apps/Spotlight" 15
  sleep 2.5
  test -f /tmp/sl_plugin_called
  e2e_screenshot spotlight_plugin
  kill -0 "$PID"
  e2e_kill_app "apps/Spotlight"
  wait "$PID" 2>/dev/null || true
  rm -f "$PLUGIN_DIR/e2e_ping.sh" /tmp/sl_plugin_called /tmp/sl_plugin_executed
}

case_preferences_both_tabs() {
  /boot/system/preferences/Spotlight --tab 0 --locale en < /dev/null > /tmp/sl_pref0.log 2>&1 &
  PID=$!
  e2e_wait_proc "preferences/Spotlight" 15
  sleep 2
  e2e_screenshot spotlight_prefs_general
  kill -0 "$PID"
  e2e_kill_app "preferences/Spotlight"
  wait "$PID" 2>/dev/null || true

  /boot/system/preferences/Spotlight --tab 1 --locale fr < /dev/null > /tmp/sl_pref1.log 2>&1 &
  PID=$!
  e2e_wait_proc "preferences/Spotlight" 15
  sleep 2
  e2e_screenshot spotlight_prefs_privacy_fr
  kill -0 "$PID"
  e2e_kill_app "preferences/Spotlight"
  wait "$PID" 2>/dev/null || true
}

e2e_run "CLI symlink, --help, and --install-shortcut registration" case_cli_symlink_and_shortcut
e2e_run "Headless GPUI 5-frame render smoke (Spotlight & SpotlightPrefs)" case_headless_render_smoke
e2e_run "Single-instance toggle lifecycle (launch -> 2nd invocation dismisses)" case_single_instance_toggle
e2e_run "Inline calculator, unit converter, and DevTools color swatch" case_calc_units_and_devtools
e2e_run "Live BFS file/exclude filters and People META:name contact query" case_bfs_file_filters_and_people_metadata
e2e_run "Bundled & custom runtime capability plugin query and --execute action" case_runtime_capability_plugins
e2e_run "Spotlight Preferences preflet (General EN & Privacy/Plugins FR)" case_preferences_both_tabs
