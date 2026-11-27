#!/usr/bin/env python3
"""Decrypt captured 校圈 (dolacc) responses into dlxy-importable JSONL.

The mini program encrypts post bodies with AES-128-CBC before returning them
from `Postlist/index` and `wxPostv2/visitPostCdnpw`.  Comment bodies and most
other fields are plaintext.  This script reads the envelopes produced by
`scripts/inspect_traffic.py`, decrypts `name` fields, merges post lists,
post details and paginated comments, and writes one JSON object per post in
the shape expected by `dlxy import`.

Usage:
    python scripts/decode_capture.py                      # capture_logs/json -> stdout
    python scripts/decode_capture.py --out posts.jsonl
    python scripts/decode_capture.py --capture-dir capture_logs/json --out posts.jsonl

Requires `cryptography` (already present in the project venv).
"""

from __future__ import annotations

import argparse
import base64
import json
from datetime import datetime, timezone
from pathlib import Path

AES_KEY = b"IVIVIV_LUYILAFEI"
AES_IV = b"XDXDXU_LUYILAFEI"


def decrypt_name(value: object) -> tuple[str, bool]:
    """Decrypt a post body. Returns (text, ok)."""
    if not isinstance(value, str) or not value:
        return ("" if value is None else str(value)), True

    from cryptography.hazmat.primitives import padding
    from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

    try:
        ciphertext = base64.b64decode(value, validate=True)
        if not ciphertext or len(ciphertext) % 16:
            raise ValueError("not block aligned")
        decryptor = Cipher(algorithms.AES(AES_KEY), modes.CBC(AES_IV)).decryptor()
        padded = decryptor.update(ciphertext) + decryptor.finalize()
        unpadder = padding.PKCS7(128).unpadder()
        plain = unpadder.update(padded) + unpadder.finalize()
        return plain.decode("utf-8"), True
    except Exception:
        return value, False


def epoch(value: object) -> str:
    try:
        ts = int(value)  # type: ignore[arg-type]
    except (TypeError, ValueError):
        ts = 0
    return datetime.fromtimestamp(ts, tz=timezone.utc).isoformat().replace("+00:00", "Z")


def image_list(value: object) -> list[str]:
    if isinstance(value, list):
        return [str(v) for v in value if v]
    if isinstance(value, str):
        return [part for part in value.split(",") if part]
    return []


def comment_obj(raw: dict, post_id: str) -> dict:
    author = raw.get("username") or (raw.get("user") or {}).get("nickname") or "匿名"
    return {
        "id": str(raw.get("id", "")),
        "post_id": post_id,
        "author": str(author),
        "content": str(raw.get("name", "")),
        "created_at": epoch(raw.get("createtime")),
    }


def add_comment_tree(target: dict[str, dict], raw: dict, post_id: str) -> None:
    cid = str(raw.get("id", ""))
    if cid and cid not in target:
        target[cid] = comment_obj(raw, post_id)
    for child in raw.get("comments") or []:
        if isinstance(child, dict):
            add_comment_tree(target, child, post_id)


def merge_post(posts: dict[str, dict], raw: dict, *, detail: bool) -> None:
    pid = str(raw.get("id", ""))
    if not pid:
        return

    text, ok = decrypt_name(raw.get("name"))
    post = posts.setdefault(pid, {"comments": {}})
    post["id"] = pid
    if text:
        post["content"] = text
    if not ok:
        post.setdefault("_decrypt_failed", []).append(pid)

    user = raw.get("user") or {}
    if user.get("nickname"):
        post["author"] = str(user["nickname"])
    elif raw.get("username"):
        post["author"] = str(raw["username"])

    topic = raw.get("topic") or {}
    if topic.get("name"):
        post["title"] = str(topic["name"])
        post["tags"] = [str(topic["name"])]

    images = image_list(raw.get("myimages"))
    if images:
        post["images"] = images

    if raw.get("createtime"):
        post["created_at"] = epoch(raw["createtime"])

    if detail:
        post["commentsum"] = raw.get("commentsum", 0)
        for c in raw.get("comments") or []:
            if isinstance(c, dict):
                add_comment_tree(post["comments"], c, pid)


def load_capture(capture_dir: Path) -> tuple[dict[str, dict], int]:
    posts: dict[str, dict] = {}
    comments_by_post: dict[str, dict[str, dict]] = {}
    files = 0

    for path in sorted(capture_dir.glob("*.json")):
        try:
            envelope = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        body = envelope.get("body")
        if not isinstance(body, dict) or body.get("code") != 1:
            continue
        data = body.get("data")
        if not isinstance(data, dict):
            continue
        route = str(envelope.get("path", ""))
        files += 1

        if route.endswith("/Postlist/index"):
            for raw in data.get("posts") or []:
                if isinstance(raw, dict):
                    merge_post(posts, raw, detail=False)
        elif route.endswith("/wxPostv2/visitPostCdnpw"):
            detail = data.get("postDtl") or {}
            if isinstance(detail, dict):
                merge_post(posts, detail, detail=False)
                pid = str(detail.get("id", ""))
                if pid:
                    bucket = comments_by_post.setdefault(pid, {})
                    for c in detail.get("comments") or []:
                        if isinstance(c, dict):
                            add_comment_tree(bucket, c, pid)
            # Older captures put comments next to postDtl.
            pid = str(detail.get("id", ""))
            if pid:
                bucket = comments_by_post.setdefault(pid, {})
                for c in data.get("comments") or []:
                    if isinstance(c, dict):
                        add_comment_tree(bucket, c, pid)
        elif route.endswith("/Wxpostv2/getCommentByPagev2"):
            for c in data.get("comments") or []:
                if not isinstance(c, dict):
                    continue
                pid = str(c.get("post_id", ""))
                if pid:
                    bucket = comments_by_post.setdefault(pid, {})
                    add_comment_tree(bucket, c, pid)

    for pid, comments in comments_by_post.items():
        if pid in posts:
            posts[pid].setdefault("comments", {}).update(comments)

    return posts, files


def to_output(post: dict) -> dict:
    comments = sorted(post.pop("comments", {}).values(), key=lambda c: c["created_at"])
    post.pop("commentsum", None)
    post.pop("_decrypt_failed", None)
    post.setdefault("content", "")
    post.setdefault("author", "匿名")
    post.setdefault("created_at", epoch(0))
    post["comments"] = comments
    return post


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--capture-dir", type=Path, default=Path("capture_logs/json"))
    parser.add_argument("--out", type=Path, help="output JSONL (default: stdout)")
    args = parser.parse_args()

    posts, files = load_capture(args.capture_dir)
    failed = sum(1 for p in posts.values() if p.get("_decrypt_failed"))
    rows = [to_output(p) for p in posts.values()]
    rows.sort(key=lambda p: (p["created_at"], p.get("id", "")))
    text = "\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + ("\n" if rows else "")

    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(text, encoding="utf-8")
        print(f"{len(rows)} posts from {files} responses -> {args.out}")
    else:
        print(text, end="")

    if failed:
        print(f"warning: {failed} posts could not be decrypted", flush=True)


if __name__ == "__main__":
    main()
