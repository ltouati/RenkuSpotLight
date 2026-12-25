#!/bin/sh
# Copyright 2026, RenkuOS Contributors.
# SPDX-License-Identifier: MIT
#
# Sample RenkuSpotLight runtime capability plugin.
# Copy to /boot/home/config/non-packaged/add-ons/RenkuSpotLight/ and chmod +x.
# Triggered when typing "uptime" or "date" in RenkuSpotLight.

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
esac
