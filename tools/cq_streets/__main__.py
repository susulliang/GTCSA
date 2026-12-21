#!/usr/bin/env python3
"""Command line for the v0.2.12 street document.

    python3 -m tools.cq_streets bake --offline --manifest <manifest> [--check]
    python3 -m tools.cq_streets bake --offline --check
    python3 -m tools.cq_streets verify
    python3 -m tools.cq_streets fetch --online --layer streets

``bake`` is offline by default and in fact always: the flag is accepted so the
documented command is explicit about it.  ``fetch`` is the only networked entry
point and refuses to run without ``--online``.
"""

from __future__ import annotations

import argparse
import json
import sys

from . import fetch, manifest, pipeline


def _print(data) -> None:
    print(json.dumps(data, indent=2, sort_keys=True, ensure_ascii=False))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python3 -m tools.cq_streets", description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    bake = sub.add_parser("bake", help="rebuild the street document from committed inputs")
    bake.add_argument("--manifest", default=str(manifest.MANIFEST_PATH))
    bake.add_argument("--offline", action="store_true", help="explicit: never touch the network")
    bake.add_argument("--check", action="store_true", help="compare with the committed outputs instead of writing")

    verify = sub.add_parser("verify", help="alias for bake --offline --check")
    verify.add_argument("--manifest", default=str(manifest.MANIFEST_PATH))

    live = sub.add_parser("fetch", help="opt-in live Overpass fetch (never part of a bake)")
    live.add_argument("--online", action="store_true", help="required: acknowledge network access")
    live.add_argument("--layer", default="streets", choices=["streets", "signals", "shops", "restrictions"])
    live.add_argument("--halo", type=float, default=50.0)
    live.add_argument("--timeout", type=float, default=45.0)
    live.add_argument("--url", default=fetch.DEFAULT_URL)

    args = parser.parse_args(argv)

    if args.command in {"bake", "verify"}:
        check = args.command == "verify" or getattr(args, "check", False)
        if not check and not args.offline:
            print("bake is offline-only; pass --offline to acknowledge", file=sys.stderr)
            return 2
        try:
            info = pipeline.run(check=check)
        except pipeline.CheckFailure as error:
            print(str(error), file=sys.stderr)
            return 1
        _print(
            {
                key: info[key]
                for key in ("artifact", "sha256", "bytes", "sections", "junctions", "names", "name_runs", "envelopes", "checked")
                if key in info
            }
            | {"counts": info["counts"], "controls": info.get("controls")}
        )
        return 0

    if not args.online:
        print("refusing to fetch without --online: the bake never uses the network", file=sys.stderr)
        return 2
    bbox = fetch.aoi_bbox(args.halo)
    client = fetch.Client(
        url=args.url,
        policy=fetch.Policy(timeout_s=args.timeout),
    )
    try:
        payload = client.fetch(args.layer, bbox, online=True)
    except fetch.FetchError as error:
        print(f"fetch failed: {error}", file=sys.stderr)
        return 1
    _print(
        {
            "layer": args.layer,
            "bbox": bbox,
            "elements": len(payload.get("elements") or []),
            "timestamp_osm_base": (payload.get("osm3s") or {}).get("timestamp_osm_base"),
            "cache": str(client.cache_path(client.query_text(args.layer, bbox)).relative_to(manifest.ROOT)),
        }
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
