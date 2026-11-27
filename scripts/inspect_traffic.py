"""mitmdump discovery addon: logs decrypted mini-program HTTP/JSON responses."""

from __future__ import annotations

import json
import re
from datetime import datetime, timezone
from pathlib import Path
from mitmproxy import http, tls

LOG_DIR = Path("capture_logs")
JSON_DIR = LOG_DIR / "json"
LOG_FILE = LOG_DIR / "requests.log"


def _safe_name(text: str, max_len: int = 48) -> str:
    cleaned = re.sub(r"[^A-Za-z0-9._-]+", "_", text).strip("_")
    return cleaned[:max_len] or "root"


class TrafficInspector:
    def __init__(self) -> None:
        JSON_DIR.mkdir(parents=True, exist_ok=True)
        self.seq = 0

    def _log(self, line: str) -> None:
        print(line, flush=True)
        with LOG_FILE.open("a", encoding="utf-8") as fh:
            fh.write(line + "\n")

    def http_connect(self, flow: http.HTTPFlow) -> None:
        ts = datetime.now(timezone.utc).strftime("%H:%M:%S")
        self._log(f"[{ts}] CONNECT {flow.request.host}:{flow.request.port}")

    def tls_failed_client(self, data: tls.TlsData) -> None:
        ts = datetime.now(timezone.utc).strftime("%H:%M:%S")
        sni = data.context.client.sni or "<unknown>"
        err = data.conn.error or "unknown tls error"
        self._log(f"[{ts}] TLS_FAIL sni={sni} err={err}")

    def response(self, flow: http.HTTPFlow) -> None:
        if flow.response is None:
            return

        self.seq += 1
        req = flow.request
        resp = flow.response
        ctype = resp.headers.get("content-type", "")
        raw = resp.get_content(strict=False) or b""
        ts = datetime.now(timezone.utc).strftime("%H:%M:%S")

        summary = f"[{ts}] #{self.seq:04d} {resp.status_code} {req.method} {req.host}{req.path.split('?')[0]} ({ctype}; {len(raw)}B)"
        saved_note = ""

        is_json = "json" in ctype.lower()
        if not is_json and raw:
            head = raw.lstrip()[:1]
            is_json = head in (b"{", b"[")

        if is_json and raw:
            try:
                parsed = json.loads(raw.decode("utf-8", errors="replace"))
                fname = f"{self.seq:04d}_{_safe_name(req.host)}_{_safe_name(req.path.split('?')[0])}.json"
                out_path = JSON_DIR / fname
                envelope = {
                    "captured_at": datetime.now(timezone.utc).isoformat(),
                    "method": req.method,
                    "host": req.host,
                    "path": req.path.split("?")[0],
                    "query_keys": list(req.query.keys()),
                    "status_code": resp.status_code,
                    "body": parsed,
                }
                out_path.write_text(
                    json.dumps(envelope, ensure_ascii=False, indent=2),
                    encoding="utf-8",
                )
                saved_note = f" -> saved {out_path}"
            except Exception:
                pass

        self._log(summary + saved_note)


addons = [TrafficInspector()]
