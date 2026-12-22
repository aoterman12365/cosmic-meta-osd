#!/usr/bin/env bash
set -euo pipefail

LAB_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PORT="${RIPPLE_LAB_PORT:-8765}"
URL="http://127.0.0.1:${PORT}/index.html"
BG="${1:-}"

if [[ "$BG" == "--help" || "$BG" == "-h" ]]; then
  cat <<'USAGE'
Ripple Lab — fast visual iteration for cosmic-meta-osd bar / ripples

Usage:
  ./tools/ripple-lab/run.sh [background.png]

- No argument: captures a fresh screenshot crop into tools/ripple-lab/background.png
  and starts a tiny local HTTP server, then opens the Lab in Brave.
- Or pass any screenshot to use as the backdrop.

The Lab controls all visual parameters live:
  water wave wavelength / frequency / decay, spectral range, blue->violet neon,
  source offset relative to content anchor, edge feather, shadow, opacity.
The running cosmic-meta-osd service is NOT touched.
USAGE
  exit 0
fi

if [[ -n "$BG" ]]; then
  cp "$BG" "$LAB_DIR/background.png"
elif [[ ! -f "$LAB_DIR/background.png" ]]; then
  if command -v grim >/dev/null 2>&1; then
    TMP_FULL="$(mktemp --suffix=.png)"
    trap 'rm -f "$TMP_FULL"' EXIT
    grim "$TMP_FULL"
    if command -v convert >/dev/null 2>&1; then
      convert "$TMP_FULL" -crop 1920x260+0+110 +repage -resize 1920x260 "$LAB_DIR/background.png" 2>/dev/null
    else
      cp "$TMP_FULL" "$LAB_DIR/background.png"
    fi
  else
    echo "No background image and grim is unavailable; pass a PNG path." >&2
    exit 2
  fi
fi

# Start the local static server if needed.
if ! curl -fsS "http://127.0.0.1:${PORT}/index.html" >/dev/null 2>&1; then
  setsid python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$LAB_DIR" \
    >/tmp/cosmic-meta-osd-ripple-lab-server.log 2>&1 </dev/null &
  sleep 0.4
fi

if command -v brave >/dev/null 2>&1; then
  setsid brave --new-window "$URL" >/tmp/cosmic-meta-osd-ripple-lab-browser.log 2>&1 </dev/null &
elif command -v xdg-open >/dev/null 2>&1; then
  setsid xdg-open "$URL" >/tmp/cosmic-meta-osd-ripple-lab-browser.log 2>&1 </dev/null &
else
  echo "No browser found; open $URL manually."
fi
echo "Ripple Lab: $URL"
