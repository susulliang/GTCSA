#!/usr/bin/env python3
"""Catalogue Sketchfab CC0 building candidates (no download; token-gated).

Sketchfab's public search API is anonymous, but the download endpoint is not:
`/v3/models/{uid}/download` requires an OAuth2 bearer token. That makes a
credential-free, CI-reproducible fetch impossible, which is why this source was
*evaluated* and not adopted for bulk geometry (see ../SOURCE_CATALOG.md).

This script records the candidates (uid, name, author, licence label, vertex and
face counts, viewer URL) so the decision is reproducible and can be re-checked
later. With `SKETCHFAB_TOKEN` set and `--download DIR`, it additionally uses the
token to fetch the glTF archive for one explicitly chosen model.

Usage
-----
    python3 map_sources/chongqing/tools/sketchfab_catalog.py
    python3 map_sources/chongqing/tools/sketchfab_catalog.py --queries skyscraper facade
    SKETCHFAB_TOKEN=... python3 map_sources/chongqing/tools/sketchfab_catalog.py \
        --download /tmp/cq_sketchfab --uid 29cddbb258fc4f25bff0250a2f13f8a7
"""

from __future__ import annotations

import argparse
import json
import os
import urllib.parse
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
OUT = os.path.join(ROOT, "map_sources/chongqing/data/sketchfab_cc0_candidates.json")
SEARCH = "https://api.sketchfab.com/v3/search"
DOWNLOAD = "https://api.sketchfab.com/v3/models/{uid}/download"


def get(url: str, token: str | None = None, attempts: int = 4) -> dict:
    import time

    headers = {"User-Agent": "GTCSA-art-toolchain/1.0 (Chongqing source evaluation)",
               "Connection": "close"}
    if token:
        headers["Authorization"] = f"Token {token}"
    last_error: Exception | None = None
    for attempt in range(attempts):
        try:
            request = urllib.request.Request(url, headers=headers)
            with urllib.request.urlopen(request, timeout=90) as response:
                return json.loads(response.read().decode("utf-8"))
        except Exception as exc:  # noqa: BLE001 - retry transport errors
            last_error = exc
            time.sleep(1.5 * (attempt + 1))
    raise SystemExit(f"request failed after {attempts} attempts: {url}: {last_error}")


def search(query: str, limit: int = 24) -> list[dict]:
    params = urllib.parse.urlencode({
        "type": "models",
        "q": query,
        "downloadable": "true",
        "license": "cc0",
        "count": limit,
        "sort_by": "-likeCount",
    })
    payload = get(f"{SEARCH}?{params}")
    rows = []
    for result in payload.get("results", []):
        license_info = result.get("license") or {}
        if license_info.get("label") != "CC0 Public Domain":
            continue
        rows.append({
            "uid": result.get("uid"),
            "name": result.get("name"),
            "author": (result.get("user") or {}).get("username"),
            "license": license_info.get("label"),
            "vertices": result.get("vertexCount"),
            "faces": result.get("faceCount"),
            "viewer_url": result.get("viewerUrl"),
            "downloadable": result.get("isDownloadable"),
        })
    return rows


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--queries", nargs="+",
                        default=["skyscraper", "office tower", "city building",
                                 "facade modular", "chinese building"])
    parser.add_argument("--download", default=None, help="directory for a token-gated download")
    parser.add_argument("--uid", default=None, help="model uid to download (needs SKETCHFAB_TOKEN)")
    args = parser.parse_args()

    catalogue = {}
    for query in args.queries:
        rows = search(query)
        catalogue[query] = rows
        print(f"{query}: {len(rows)} CC0 downloadable results")
        for row in rows[:5]:
            print(f"  {row['uid']} {row['vertices']:>8} v {row['faces']:>8} f  {row['name']}")

    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "w", encoding="utf-8") as handle:
        json.dump({
            "schema_version": 1,
            "generated_by": "map_sources/chongqing/tools/sketchfab_catalog.py",
            "note": (
                "Evaluation only. Downloads need an OAuth token, so no Sketchfab "
                "asset is committed. Vertex/face counts are the reason bulk use "
                "was rejected."
            ),
            "search": catalogue,
        }, handle, indent=2)
    print(f"wrote {OUT}")

    if args.download or args.uid:
        token = os.environ.get("SKETCHFAB_TOKEN")
        if not token:
            print("SKETCHFAB_TOKEN is not set; download skipped")
            return 0
        if not args.uid:
            print("--uid is required for a download")
            return 2
        payload = get(DOWNLOAD.format(uid=args.uid), token)
        glb = (payload.get("glb") or {}).get("url")
        if not glb:
            print("no glTF archive offered for this model")
            return 1
        target_dir = args.download or "/tmp/cq_sketchfab"
        os.makedirs(target_dir, exist_ok=True)
        target = os.path.join(target_dir, f"{args.uid}.zip")
        request = urllib.request.Request(glb, headers={"User-Agent": "GTCSA-art-toolchain/1.0"})
        with urllib.request.urlopen(request, timeout=300) as response, open(target, "wb") as handle:
            handle.write(response.read())
        print(f"downloaded {target}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
