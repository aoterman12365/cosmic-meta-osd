#!/usr/bin/env python3
import json, os, sys, tempfile
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent
CONFIG = Path(os.environ.get("COSMIC_META_OSD_CONFIG", Path.home() / ".config/cosmic-meta-osd/config.json"))

class Handler(SimpleHTTPRequestHandler):
    def __init__(self, *a, **kw):
        super().__init__(*a, directory=str(ROOT), **kw)

    def log_message(self, fmt, *args):
        pass

    def send_json(self, obj, status=200):
        data = json.dumps(obj, ensure_ascii=False).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path.split("?")[0] == "/api/config":
            try:
                cfg = json.loads(CONFIG.read_text())
                curves = cfg.get("bar", {}).get("capsule_curves", {})
                self.send_json({"ok": True, "config_path": str(CONFIG), "capsule_curves": curves})
            except Exception as e:
                self.send_json({"ok": False, "error": str(e)}, 500)
            return
        super().do_GET()

    def do_POST(self):
        if self.path.split("?")[0] != "/api/config":
            self.send_json({"ok": False, "error": "not found"}, 404)
            return
        try:
            n = int(self.headers.get("Content-Length", "0"))
            patch = json.loads(self.rfile.read(n) or b"{}")
            cfg = json.loads(CONFIG.read_text())
            bar = cfg.setdefault("bar", {})
            curves = patch.get("capsule_curves", patch)
            bar["capsule_curves"] = curves
            fd, tmp = tempfile.mkstemp(prefix=CONFIG.name + ".", dir=str(CONFIG.parent))
            with os.fdopen(fd, "w") as f:
                json.dump(cfg, f, ensure_ascii=False, indent=2)
                f.write("\n")
            os.replace(tmp, CONFIG)
            self.send_json({"ok": True, "capsule_curves": curves})
        except Exception as e:
            self.send_json({"ok": False, "error": str(e)}, 500)

if __name__ == "__main__":
    port = int(os.environ.get("CAPSULE_LAB_PORT", "8766"))
    print(f"capsule-lab: http://127.0.0.1:{port}/")
    ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
