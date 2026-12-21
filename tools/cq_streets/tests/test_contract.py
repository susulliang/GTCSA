#!/usr/bin/env python3
"""The contract mirror must agree with the frozen Rust schema.

These tests pin the parts a producer can get wrong quietly: the wire format the
Rust canonical writer would emit, the 1 mm quantization, and the validation
codes that catch a bad bake before it is committed.
"""

from __future__ import annotations

import json
import unittest

from tools.cq_streets import contract


def minimal_document() -> dict:
    return {
        "schema": 1,
        "doc": "test",
        "frame": "cq_slice_xz_m",
        "source_manifest": "x",
        "coverage": {
            "polygon_xz": [[300.0, 400.0], [500.0, 400.0], [500.0, 600.0], [300.0, 600.0]],
            "crossing_ways": ["w1", "w1"],
        },
        "names": [
            {"id": "n:b", "zh": "乙路", "en": None, "source": "osm", "kind": "street"},
            {"id": "n:a", "zh": "甲路", "en": "Jia Rd", "source": "curated", "kind": "street"},
        ],
        "sections": [
            {
                "id": "s:1",
                "parent": "w1",
                "from": None,
                "to": "n:2",
                "surface_id": "ground:w1",
                "layer": 0,
                "access": ["drive", "walk"],
                "xyz_m": [[300.0, 220.0, 400.0], [400.0, 221.5, 400.0]],
                "station0_m": 0.0,
                "width_m": 7.0,
                "width_source": "class_default",
                "material": "asphalt",
                "forward_lanes": 1,
                "backward_lanes": 1,
                "oneway": "two_way",
                "name_id": "n:a",
                "clipped": False,
            },
            {
                "id": "s:2",
                "parent": "w1",
                "from": "n:2",
                "to": None,
                "surface_id": "ground:w1",
                "layer": 0,
                "access": ["drive", "walk"],
                "xyz_m": [[400.0, 221.5, 400.0], [500.0, 223.0, 400.0]],
                "station0_m": 100.0,
                "width_m": None,
                "width_source": "class_default",
                "material": "asphalt",
                "forward_lanes": 1,
                "backward_lanes": 1,
                "oneway": "two_way",
                "name_id": None,
                "clipped": False,
            },
        ],
        "junctions": [],
        "frontages": [],
        "name_runs": [],
        "envelopes": [],
    }


class WireFormat(unittest.TestCase):
    def test_serde_pretty_nesting(self):
        text = contract.bake(minimal_document())
        self.assertTrue(
            text.startswith(
                '{\n  "schema": 1,\n  "doc": "test",\n  "frame": "cq_slice_xz_m",\n'
                '  "source_manifest": "x",\n  "coverage": {\n    "polygon_xz": [\n      [\n'
                "        300.0,\n        400.0\n      ],\n"
            ),
            text[:200],
        )
        self.assertTrue(text.endswith("}\n"))

    def test_numbers_are_shortest_f32(self):
        self.assertEqual(contract.format_f32(300.0), "300.0")
        self.assertEqual(contract.format_f32(0.1), "0.1")
        self.assertEqual(contract.format_f32(0.1 + 0.2), "0.3")
        self.assertEqual(contract.format_f32(0.001), "0.001")
        self.assertEqual(contract.format_f32(-12.345), "-12.345")
        self.assertEqual(contract.format_f32(337.29998779296875), "337.3")

    def test_quantization_is_one_millimetre(self):
        self.assertEqual(contract.format_f32(contract.q3(1.23456)), "1.235")
        self.assertEqual(contract.format_f32(contract.q3(-1.23456)), "-1.235")
        self.assertEqual(contract.format_f32(contract.q3(0.0004)), "0.0")
        self.assertEqual(str(contract.q3(-0.0004)), "0.0")

    def test_canonical_order_and_dedup(self):
        document = minimal_document()
        baked = json.loads(contract.bake(document))
        self.assertEqual([entry["id"] for entry in baked["names"]], ["n:a", "n:b"])
        self.assertEqual(baked["coverage"]["crossing_ways"], ["w1"])
        self.assertEqual(baked["sections"][0]["access"], ["walk", "drive"])
        self.assertEqual(baked["coverage"]["polygon_xz"][0], [300.0, 400.0])
        self.assertIsNone(baked["sections"][1]["width_m"])
        self.assertIn('"width_m": null', contract.bake(document))

    def test_bake_is_a_fixed_point(self):
        once = contract.bake(minimal_document())
        twice = contract.bake(contract.document_from_text(once))
        self.assertEqual(once, twice)

    def test_permuted_input_order_is_identical(self):
        document = minimal_document()
        shuffled = minimal_document()
        shuffled["names"].reverse()
        shuffled["coverage"]["crossing_ways"].reverse()
        shuffled["sections"].reverse()
        self.assertEqual(contract.bake(document), contract.bake(shuffled))


class Validation(unittest.TestCase):
    def test_clean_document_passes(self):
        self.assertEqual(contract.validate(minimal_document()), [])

    def test_swapped_axes_are_rejected(self):
        document = minimal_document()
        document["sections"][0]["xyz_m"] = [[106.57, 29.56, 29.57], [106.58, 29.56, 29.57]]
        codes = {error.code for error in contract.validate(document)}
        self.assertIn("looks_like_degrees", codes)
        self.assertIn("coordinate_out_of_world", codes)

    def test_oneway_reverse_lanes(self):
        document = minimal_document()
        document["sections"][0]["oneway"] = "backward"
        codes = {error.code for error in contract.validate(document)}
        self.assertIn("oneway_lane_mismatch", codes)

    def test_oneway_reverse_is_legal_with_backward_lanes(self):
        document = minimal_document()
        document["sections"][0]["oneway"] = "backward"
        document["sections"][0]["forward_lanes"] = 0
        document["sections"][0]["backward_lanes"] = 2
        self.assertEqual(contract.validate(document), [])

    def test_single_dangling_port_is_reported(self):
        document = minimal_document()
        document["sections"][1]["to"] = "n:3"
        codes = {error.code for error in contract.validate(document)}
        self.assertIn("node_port_dangling", codes)

    def test_station_restart_is_reported(self):
        document = minimal_document()
        document["sections"][1]["station0_m"] = 0.0
        codes = {error.code for error in contract.validate(document)}
        self.assertIn("station_continuity", codes)

    def test_width_zero_is_rejected(self):
        document = minimal_document()
        document["sections"][0]["width_m"] = 0.0
        codes = {error.code for error in contract.validate(document)}
        self.assertIn("width_not_positive", codes)

    def test_through_way_must_be_represented(self):
        document = minimal_document()
        document["coverage"]["crossing_ways"] = ["w9"]
        codes = {error.code for error in contract.validate(document)}
        self.assertIn("through_way_lost_by_endpoint_filter", codes)

    def test_clipped_needs_a_boundary_port(self):
        document = minimal_document()
        document["sections"][0]["clipped"] = True
        codes = {error.code for error in contract.validate(document)}
        self.assertIn("clipped_without_boundary", codes)

    def test_drive_section_needs_lanes(self):
        document = minimal_document()
        document["sections"][0]["forward_lanes"] = 0
        document["sections"][0]["backward_lanes"] = 0
        codes = {error.code for error in contract.validate(document)}
        self.assertIn("lane_access_mismatch", codes)


if __name__ == "__main__":
    unittest.main()
