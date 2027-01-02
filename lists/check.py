#!/usr/bin/env python3
"""Checks servers.json and islands.json the way Overgrove reads them. Run: python lists/check.py"""
import hashlib, json, re, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
LABEL = r"[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?"
ODD = re.compile("[\x00-\x1f\x7f-\x9f\u200b-\u200f\u2028-\u202e\u2060-\u2069\ufeff]")
MOST_ISLAND, MOST_PREVIEW = 2 << 20, 512 << 10
problems = []


def text(entry, key, most, where):
    v = entry.get(key)
    if not isinstance(v, str) or not v.strip() or len(v.strip()) > most or ODD.search(v):
        problems.append(f"{where}: '{key}' must be one line of 1 to {most} letters")
        return ""
    return v.strip()


def entries(name, key):
    path = HERE / name
    try:
        if path.stat().st_size > 1 << 20:
            raise ValueError("larger than 1 MB")
        found = json.loads(path.read_text(encoding="utf-8"))[key]
        if not isinstance(found, list) or len(found) > 500:
            raise ValueError(f"'{key}' must be a list of at most 500")
    except (OSError, ValueError, KeyError, TypeError) as e:
        problems.append(f"{name}: {e}")
        return []
    for n, e in enumerate(found):
        if isinstance(e, dict):
            yield f"{name} entry {n + 1}", e
        else:
            problems.append(f"{name} entry {n + 1}: not an object")


def address(a):
    host, colon, port = a.partition(":")
    good_port = not colon or (re.fullmatch(r"[0-9]{1,5}", port) and 0 < int(port) < 65536)
    return len(host) <= 253 and "." in host and all(re.fullmatch(LABEL, p) for p in host.split(".")) and bool(good_port)


def servers():
    seen = set()
    for where, e in entries("servers.json", "servers"):
        text(e, "name", 40, where)
        text(e, "description", 200, where)
        text(e, "versions", 40, where)
        text(e, "language", 30, where)
        a = text(e, "address", 260, where)
        if a and not address(a):
            problems.append(f"{where}: address must be host or host:port")
        if a.lower() in seen:
            problems.append(f"{where}: {a} is listed twice")
        seen.add(a.lower())
        tags = e.get("tags")
        if not isinstance(tags, list) or len(tags) > 6 or any(not isinstance(t, str) or not 0 < len(t.strip()) <= 20 or ODD.search(t) for t in tags):
            problems.append(f"{where}: 'tags' must be at most 6 words of 20 letters")
        w = e.get("website")
        if w and (not isinstance(w, str) or not w.startswith("https://") or len(w) > 200 or any(c.isspace() for c in w)):
            problems.append(f"{where}: website must start with https://")


def islands():
    for where, e in entries("islands.json", "islands"):
        text(e, "name", 40, where)
        text(e, "maker", 32, where)
        for key, ending, most in (("file", "json", MOST_ISLAND), ("preview", "png", MOST_PREVIEW)):
            name = e.get(key)
            if not isinstance(name, str) or len(name) > 80 or not re.fullmatch(rf"[A-Za-z0-9_-]+\.{ending}", name):
                problems.append(f"{where}: '{key}' must be a plain .{ending} file name")
                continue
            path = HERE / "islands" / name
            if not path.is_file() or path.stat().st_size > most:
                problems.append(f"{where}: islands/{name} is missing or larger than {most >> 10} KB")
                continue
            data = path.read_bytes()
            if key == "preview":
                if not data.startswith(b"\x89PNG\r\n\x1a\n"):
                    problems.append(f"{where}: {name} is not a PNG")
                continue
            sha = hashlib.sha256(data).hexdigest()
            if e.get("size") != len(data) or str(e.get("sha256", "")).lower() != sha:
                problems.append(f'{where}: should say "size": {len(data)}, "sha256": "{sha}"')
            try:
                edits = json.loads(data)["edits"]
                ok = len(edits) <= 40000 and len({b["block"] for b in edits}) <= 150 and all(
                    re.fullmatch(r"[a-z0-9_@]{0,64}", b["block"]) and all(abs(b[k]) <= 64 for k in "xyz") for b in edits)
            except (ValueError, KeyError, TypeError):
                ok = False
            if not ok:
                problems.append(f"{where}: {name} is not a valid Overgrove island")


servers()
islands()
print("\n".join(problems) if problems else "Both lists are fine.")
sys.exit(1 if problems else 0)
