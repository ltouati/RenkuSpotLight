#!/bin/bash
# Copyright 2026, RenkuOS Contributors.
# SPDX-License-Identifier: MIT
#
# Live QEMU E2E suite for RenkuSpotLight:
#   1. Verifies Spotlight app + preferences installation & --help.
#   2. Launches Spotlight overlay with calculator query ("2+2") and captures screenshot.
#   3. Launches Spotlight overlay in French with application search query ("Term").

set -euo pipefail

echo "=== [RenkuSpotLight E2E] Starting ==="
test -x /boot/system/apps/Spotlight
test -x /boot/system/preferences/Spotlight
/boot/system/apps/Spotlight --help >/dev/null

# 1. Calculator query ("2+2")
/boot/system/apps/Spotlight --no-toggle --keep-open --query "2+2" </dev/null >/tmp/sl_calc.log 2>&1 &
sleep 3
e2e_wait_proc "/boot/system/apps/Spotlight" 10
e2e_screenshot spotlight_calc
e2e_kill_app "/boot/system/apps/Spotlight"
sleep 1

# 2. Application search query in French
/boot/system/apps/Spotlight --no-toggle --keep-open --locale fr --query "Term" </dev/null >/tmp/sl_fr.log 2>&1 &
sleep 3
e2e_wait_proc "/boot/system/apps/Spotlight" 10
e2e_screenshot spotlight_search_fr
e2e_kill_app "/boot/system/apps/Spotlight"

echo "=== [RenkuSpotLight E2E] PASS ==="
