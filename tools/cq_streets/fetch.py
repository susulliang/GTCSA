#!/usr/bin/env python3
"""Opt-in Overpass client for the street snapshot.

The bake never calls this module: the live fetch is a separate command behind an
explicit ``--online`` flag, because a street document that changes when someone
happens to have a network is not reproducible.  When it does run it:

* identifies the client (project, version, source URL) in ``User-Agent``;
* bounds the request to the AOI in WGS84, with a timeout and a byte cap;
* caches by SHA-256 of the exact query text, so a repeated ask costs nothing;
* spaces requests and honours ``Retry-After`` on 429/503;
* stops on a denial (400/403/406) instead of retrying a wall;
* writes the raw answer atomically, and only after the JSON has an
  ``elements`` array, an ``osm3s.timestamp_osm_base`` and no ``remark`` error.

A larger refresh should use a regional PBF extract filtered offline instead;
this client exists to prove provenance, not to poll a public endpoint.
"""

from __future__ import annotations

import hashlib
import json
import os
import time
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path

from . import frame, manifest

DEFAULT_URL = "https://overpass-api.de/api/interpreter"
DEFAULT_CLIENT = "gtcsa-cq-streets/0.2.12 (+https://github.com/susulliang/GTCSA)"
MAX_BYTES = 16 * 1024 * 1024


class FetchError(RuntimeError):
    """The answer was unusable (bad JSON, missing timestamp, Overpass remark)."""


class FetchDenied(FetchError):
    """The endpoint refused the request; retrying would be abusive."""


@dataclass
class Policy:
    timeout_s: float = 45.0
    min_interval_s: float = 2.0
    max_bytes: int = MAX_BYTES
    max_retries: int = 2


@dataclass
class Client:
    """Stateful client: one rate limiter, one cache directory, one transport."""

    url: str = DEFAULT_URL
    agent: str = DEFAULT_CLIENT
    policy: Policy = field(default_factory=Policy)
    cache_dir: Path = manifest.SOURCE_DIR / "cache"
    transport: object | None = None
    sleep: object = time.sleep
    clock: object = time.monotonic
    last_request_at: float | None = None

    # -- query ---------------------------------------------------------
    def query_text(self, layer: str, bbox: dict[str, float]) -> str:
        path = manifest.QUERY_DIR / f"cbd_{layer}.overpassql"
        if not path.exists():
            raise FetchError(f"no query template {path}")
        text = path.read_text(encoding="utf-8")
        literal = f"{bbox['south']},{bbox['west']},{bbox['north']},{bbox['east']}"
        return text.replace("{{bbox}}", literal)

    def cache_path(self, query: str) -> Path:
        digest = hashlib.sha256(query.encode("utf-8")).hexdigest()
        return Path(self.cache_dir) / f"{digest}.json"

    # -- transport -----------------------------------------------------
    def _post(self, query: str) -> tuple[int, dict, bytes]:
        if self.transport is not None:
            return self.transport(query)
        data = query.encode("utf-8")
        request = urllib.request.Request(
            self.url,
            data=data,
            headers={
                "User-Agent": self.agent,
                "Accept": "application/json",
                "Content-Type": "application/x-www-form-urlencoded",
            },
            method="POST",
        )
        try:
            with urllib.request.urlopen(request, timeout=self.policy.timeout_s) as response:
                body = response.read(self.policy.max_bytes + 1)
                return response.status, dict(response.headers), body
        except urllib.error.HTTPError as error:
            body = error.read(self.policy.max_bytes) if error.fp else b""
            return error.code, dict(error.headers or {}), body
        except urllib.error.URLError as error:
            raise FetchError(f"transport failed: {error}") from error

    def _respect_rate_limit(self) -> None:
        if self.last_request_at is None:
            return
        elapsed = self.clock() - self.last_request_at
        wait = self.policy.min_interval_s - elapsed
        if wait > 0:
            self.sleep(wait)

    # -- public --------------------------------------------------------
    def fetch(self, layer: str, bbox: dict[str, float], online: bool = False) -> dict:
        """Return a validated payload for one layer, from cache unless ``online``."""
        query = self.query_text(layer, bbox)
        cached = self.cache_path(query)
        if cached.exists():
            payload = json.loads(cached.read_text(encoding="utf-8"))
            validate_payload(payload.get("payload") or {})
            return payload["payload"]
        if not online:
            raise FetchDenied(
                "no cached answer for this query and networking is off; "
                "pass --online (the bake never does) or use the committed snapshot"
            )
        payload = self._download(query, cached)
        return payload

    def _download(self, query: str, cached: Path) -> dict:
        attempt = 0
        while True:
            self._respect_rate_limit()
            self.last_request_at = self.clock()
            status, headers, body = self._post(query)
            if len(body) > self.policy.max_bytes:
                raise FetchError(f"answer exceeds {self.policy.max_bytes} bytes; narrow the box")
            if status in (429, 503):
                retry_after = _retry_after(headers)
                if attempt >= self.policy.max_retries:
                    raise FetchError(f"{status} after {attempt + 1} attempts")
                self.sleep(retry_after)
                attempt += 1
                continue
            if status in (400, 403, 406):
                raise FetchDenied(f"{status}: the endpoint refused this query; not retrying")
            if status != 200:
                raise FetchError(f"unexpected status {status}")
            try:
                payload = json.loads(body.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError) as error:
                raise FetchError(f"answer is not JSON: {error}") from error
            validate_payload(payload)
            _write_atomically(cached, {"query": query, "url": self.url, "payload": payload})
            return payload


def _retry_after(headers: dict) -> float:
    for key, value in headers.items():
        if key.lower() == "retry-after":
            try:
                return max(0.0, float(value))
            except (TypeError, ValueError):
                break
    return 5.0


def _write_atomically(path: Path, data: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_suffix(path.suffix + ".tmp")
    temporary.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")
    os.replace(temporary, path)


def validate_payload(payload: dict) -> None:
    """Reject an answer that is an error page dressed as JSON."""
    if not isinstance(payload, dict):
        raise FetchError("answer is not a JSON object")
    remark = payload.get("remark")
    if remark:
        raise FetchError(f"Overpass remark: {remark}")
    elements = payload.get("elements")
    if not isinstance(elements, list):
        raise FetchError("answer has no `elements` array")
    timestamp = (payload.get("osm3s") or {}).get("timestamp_osm_base")
    if not timestamp:
        raise FetchError("answer has no osm3s.timestamp_osm_base; completeness cannot be proven")
    if not elements:
        raise FetchError("answer is empty")


def merge_payloads(payloads: list[dict]) -> dict:
    """Deduplicate overlapping tile answers by ``(type, id)``.

    A duplicate that disagrees about geometry is a conflict, not a merge order
    problem: the caller must not silently pick one snapshot over another.
    """
    merged: dict[tuple[str, int], dict] = {}
    for payload in payloads:
        validate_payload(payload)
        for element in payload["elements"]:
            key = (str(element.get("type")), int(element.get("id")))
            existing = merged.get(key)
            if existing is None:
                merged[key] = element
            elif json.dumps(existing, sort_keys=True) != json.dumps(element, sort_keys=True):
                raise FetchError(f"conflicting copies of {key[0]} {key[1]} across tiles")
    first = payloads[0]
    return {
        "version": first.get("version", 0.6),
        "generator": first.get("generator", ""),
        "osm3s": first.get("osm3s", {}),
        "elements": [merged[key] for key in sorted(merged)],
    }


def aoi_bbox(halo_m: float = frame.DEFAULT_HALO_M) -> dict[str, float]:
    """WGS84 bounding box of the baked AOI, for a bounded query."""
    aoi = frame.aoi_polygon(halo_m)
    return frame.bbox_wgs84(aoi["polygon_xz"])
