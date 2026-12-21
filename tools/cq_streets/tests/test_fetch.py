#!/usr/bin/env python3
"""The live fetch is opt-in, cached, rate-limited and safe to fail.

None of these tests touch the network: a fake transport stands in for the
endpoint, which is exactly how the client is meant to be exercised.
"""

from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

from tools.cq_streets import fetch

PAYLOAD = {
    "version": 0.6,
    "generator": "Overpass API",
    "osm3s": {"timestamp_osm_base": "2026-12-20T12:57:06Z", "copyright": "ODbL"},
    "elements": [{"type": "way", "id": 1, "nodes": [1, 2], "tags": {"highway": "tertiary"}}],
}
BBOX = {"south": 29.55, "west": 106.56, "north": 29.58, "east": 106.60}


class FakeTransport:
    def __init__(self, answers):
        self.answers = list(answers)
        self.calls = []

    def __call__(self, query):
        self.calls.append(query)
        status, headers, body = self.answers.pop(0)
        return status, headers, body


class ClientCase(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.cache = Path(self.directory.name) / "cache"
        self.sleeps = []

    def tearDown(self):
        self.directory.cleanup()

    def client(self, answers):
        return fetch.Client(
            cache_dir=self.cache,
            transport=FakeTransport(answers),
            sleep=self.sleeps.append,
            clock=lambda: 0.0,
        )


class OptIn(ClientCase):
    def test_offline_refuses_and_never_calls_transport(self):
        client = self.client([])
        with self.assertRaises(fetch.FetchDenied):
            client.fetch("streets", BBOX)
        self.assertEqual(client.transport.calls, [])
        self.assertFalse(self.cache.exists())

    def test_query_is_bounded_and_substituted(self):
        client = fetch.Client(cache_dir=self.cache)
        query = client.query_text("streets", BBOX)
        self.assertNotIn("{{bbox}}", query)
        self.assertIn("29.55,106.56,29.58,106.6", query)
        self.assertIn("[timeout:45]", query)

    def test_aoi_bbox_is_ordered(self):
        bbox = fetch.aoi_bbox()
        self.assertLess(bbox["south"], bbox["north"])
        self.assertLess(bbox["west"], bbox["east"])
        self.assertAlmostEqual(bbox["south"], 29.550918, places=4)
        self.assertAlmostEqual(bbox["west"], 106.559955, places=4)
        self.assertAlmostEqual(bbox["north"], 29.570296, places=4)
        self.assertAlmostEqual(bbox["east"], 106.586084, places=4)


class Cache(ClientCase):
    def test_second_read_is_served_from_cache(self):
        client = self.client([(200, {}, json.dumps(PAYLOAD).encode())])
        first = client.fetch("streets", BBOX, online=True)
        self.assertEqual(first["elements"][0]["id"], 1)
        self.assertEqual(len(client.transport.calls), 1)
        path = client.cache_path(client.query_text("streets", BBOX))
        self.assertTrue(path.exists())
        second = client.fetch("streets", BBOX, online=False)
        self.assertEqual(second["elements"][0]["id"], 1)
        self.assertEqual(len(client.transport.calls), 1)

    def test_cache_key_is_the_query_hash(self):
        client = self.client([])
        a = client.cache_path(client.query_text("streets", BBOX))
        other = dict(BBOX, north=29.59)
        b = client.cache_path(client.query_text("streets", other))
        self.assertNotEqual(a, b)
        self.assertEqual(len(a.stem), 64)

    def test_atomic_write_leaves_no_temporary_file(self):
        client = self.client([(200, {}, json.dumps(PAYLOAD).encode())])
        client.fetch("streets", BBOX, online=True)
        self.assertEqual(list(self.cache.glob("*.tmp")), [])


class Failure(ClientCase):
    def test_remark_is_rejected_and_not_cached(self):
        bad = dict(PAYLOAD, remark="runtime error: query timed out")
        client = self.client([(200, {}, json.dumps(bad).encode())])
        with self.assertRaises(fetch.FetchError):
            client.fetch("streets", BBOX, online=True)
        self.assertFalse(self.cache.exists())

    def test_missing_timestamp_is_rejected(self):
        bad = {"elements": PAYLOAD["elements"]}
        client = self.client([(200, {}, json.dumps(bad).encode())])
        with self.assertRaises(fetch.FetchError):
            client.fetch("streets", BBOX, online=True)

    def test_denial_is_not_retried(self):
        client = self.client([(403, {}, b"forbidden")])
        with self.assertRaises(fetch.FetchDenied):
            client.fetch("streets", BBOX, online=True)
        self.assertEqual(len(client.transport.calls), 1)

    def test_retry_after_is_honoured(self):
        client = self.client(
            [
                (429, {"Retry-After": "3"}, b""),
                (200, {}, json.dumps(PAYLOAD).encode()),
            ]
        )
        payload = client.fetch("streets", BBOX, online=True)
        self.assertEqual(payload["elements"][0]["id"], 1)
        self.assertIn(3.0, self.sleeps)
        self.assertEqual(len(client.transport.calls), 2)

    def test_rate_limit_spaces_requests(self):
        client = self.client(
            [
                (200, {}, json.dumps(PAYLOAD).encode()),
                (200, {}, json.dumps(PAYLOAD).encode()),
            ]
        )
        client.fetch("streets", BBOX, online=True)
        client.fetch("signals", BBOX, online=True)
        self.assertTrue(any(wait >= 2.0 for wait in self.sleeps), self.sleeps)


class Merge(ClientCase):
    def test_identical_duplicates_merge(self):
        second = json.loads(json.dumps(PAYLOAD))
        second["elements"].append({"type": "way", "id": 2, "nodes": [2, 3], "tags": {}})
        merged = fetch.merge_payloads([PAYLOAD, second])
        self.assertEqual([element["id"] for element in merged["elements"]], [1, 2])

    def test_conflicting_duplicates_are_an_error(self):
        second = json.loads(json.dumps(PAYLOAD))
        second["elements"][0]["nodes"] = [9, 9]
        with self.assertRaises(fetch.FetchError):
            fetch.merge_payloads([PAYLOAD, second])


if __name__ == "__main__":
    unittest.main()
