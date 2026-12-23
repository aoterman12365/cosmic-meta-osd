#!/usr/bin/env bash
set -euo pipefail

RUNTIME="${META_SHELL_RUNTIME_DIR:-${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/meta-shell}"
UI_FILE="$RUNTIME/bar-ui.json"

show_flags() {
  python3 - "$UI_FILE" <<'PY'
import json, sys
p = sys.argv[1]
try:
    d = json.load(open(p))
except Exception as e:
    print(f'cannot read {p}: {e}')
    sys.exit(1)

def walk(node):
    if not isinstance(node, dict):
        return []
    out = []
    kind = node.get('type')
    if kind == 'Dots' and node.get('style') == 'bar.flags':
        out.append(node)
    for child in node.get('children', []):
        out.extend(walk(child))
    return out

center = (d.get('islands') or {}).get('center') or {}
flags = next(iter(walk(center.get('root', {}))), None)
if flags is None:
    print('flags node not present in bar-ui.json center island')
    sys.exit(1)
mask = int(flags.get('mask', 0))
print(f"flags mask=0x{mask:x} color={flags.get('color')} dot_radius={flags.get('dot_radius')}")
labels = []
if mask & 1: labels.append('microphone')
if mask & 2: labels.append('notification')
if mask & 4: labels.append('volume')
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
