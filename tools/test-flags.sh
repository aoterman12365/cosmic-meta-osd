#!/usr/bin/env bash
set -euo pipefail

RUNTIME="${META_SHELL_RUNTIME_DIR:-${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/meta-shell}"
ITEMS_FILE="$RUNTIME/bar-items.json"

show_flags() {
  python3 - "$ITEMS_FILE" <<'PY'
import json, sys
p = sys.argv[1]
try:
    d = json.load(open(p))
except Exception as e:
    print(f'cannot read {p}: {e}')
    sys.exit(1)
flags = next((i for i in d.get('items', []) if i.get('id') == 'flags'), None)
if flags is None:
    print('flags item not present in bar-items.json')
    sys.exit(1)
text = flags.get('text', '')
mask = (ord(text[0]) - 0x2800) if text and 0x2800 <= ord(text[0]) <= 0x28FF else -1
print(f"flags text={text!r} mask=0x{mask:x} color={flags.get('color')} font_size={flags.get('font_size')}")
if mask >= 0:
    labels = []
    # Braille rows 2/3/4 mapping: mic=dot2(0x02), notification=dot3(0x04), volume=dot7(0x40)
    if mask & 0x02: labels.append('microphone')
    if mask & 0x04: labels.append('notification')
    if mask & 0x40: labels.append('volume')
    print('active:', ', '.join(labels) if labels else 'none')
PY
}

cmd="${1:-status}"
case "$cmd" in
  status)
    show_flags
    ;;
  notify)
    msg="${2:-flags test notification}"
    notify-send -a "Flags Test" "Notification test" "$msg"
    sleep 1.3
    show_flags
    ;;
  notify-clear)
    makoctl dismiss --all 2>/dev/null || true
    sleep 1.3
    show_flags
    ;;
  mic)
    secs="${2:-3}"
    src="$(pactl get-default-source 2>/dev/null || true)"
    if [ -z "$src" ]; then
      echo "no default audio source" >&2
      exit 1
    fi
    echo "recording from $src for ${secs}s"
    timeout "$secs" parec --device="$src" --format=s16le --rate=48000 --channels=1 >/dev/null &
    pid=$!
    sleep 1.2
    show_flags
    wait "$pid" 2>/dev/null || true
    sleep 1.2
    echo "after recording stopped:"
    show_flags
    ;;
  mute)
    wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle
    sleep 1.3
    show_flags
    ;;
  *)
    echo "usage: $0 {status|notify [message]|notify-clear|mic [seconds]|mute}" >&2
    exit 2
    ;;
esac
