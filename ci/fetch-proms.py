#!/usr/bin/env python3
"""usage: fetch-proms.py CACHE: download every PROM in resources/proms.toml to where ORIGAMI_CACHE_DIR=CACHE looks."""
import hashlib
import sys
import tomllib
import urllib.request
from pathlib import Path

manifest = tomllib.loads(Path("resources/proms.toml").read_text())
for prom in manifest["proms"]:
    with urllib.request.urlopen(manifest["base_url"] + prom["path"], timeout=60) as response:
        body = response.read()
    if hashlib.sha256(body).hexdigest() != prom["sha256"]:
        sys.exit(f"{prom['path']}: wrong checksum")
    path = Path(sys.argv[1], "proms", prom["sha256"], Path(prom["path"]).name)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(body)
