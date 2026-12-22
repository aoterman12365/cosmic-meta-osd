#!/usr/bin/env bash
set -euo pipefail
LAB_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PORT="${CAPSULE_LAB_PORT:-8766}"
URL="http://127.0.0.1:${PORT}/"

if [[ ! -f "$LAB_DIR/background.png" ]] && command -v grim >/dev/null 2>&1; then
  TMP="$(mktemp --suffix=.png)"
  trap 'rm -f "$TMP"' EXIT
  grim "$TMP"
  if command -v convert >/dev/null 2>&1; then
    convert "$TMP" -crop 1920x260+0+70 +repage -resize 1536x208! "$LAB_DIR/background.png" 2>/dev/null || true
  else
    cp "$TMP" "$LAB_DIR/background.png"
  fi
fi

if ! curl -fsS "http://127.0.0.1:${PORT}/" >/dev/null 2>&1; then
  setsid python3 "$LAB_DIR/server.py" >/tmp/cosmic-meta-osd-capsule-lab.log 2>&1 </dev/null &
  sleep 0.4
fi

if command -v brave >/dev/null 2>&1; then
  setsid brave --new-window "$URL" >/tmp/cosmic-meta-osd-capsule-lab-browser.log 2>&1 </dev/null &
elif command -v xdg-open >/dev/null 2>&1; then
  setsid xdg-open "$URL" >/dev/null 2>&1 </dev/null &
fi
echo "Capsule Lab: $URL"
