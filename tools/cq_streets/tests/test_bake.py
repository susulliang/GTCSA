#!/usr/bin/env python3
"""Acceptance tests for the v0.2.12 street bake.

The plan's test list, plus the invariants a reviewer would otherwise have to
trust: two bakes byte-identical, a permuted snapshot identical, swapped axes
rejected, a clipped through-way kept, ``oneway=-1`` travelling backwards,
junction connectivity on the gold route, and the bilingual names checked against
the curated index.
"""

from __future__ import annotations

import json
import math
import unittest
from pathlib import Path
from unittest import mock

from tools.cq_streets import build, contract, frame, manifest, osm, pipeline, route, tags

CURATED = json.loads(
    (manifest.ROOT / "map_sources/chongqing/old_city/streets.geojson").read_text(encoding="utf-8")
)


class BakeCase(unittest.TestCase):
    """One bake shared by the read-only assertions."""

    @classmethod
    def setUpClass(cls):
        cls.outputs, cls.info = pipeline._outputs()
        cls.document = json.loads(cls.outputs[manifest.ARTIFACT_PATH])
        cls.snapshot = osm.load_snapshot()
        cls.polygon = frame.clip_polygon(frame.aoi_polygon())["polygon_xz"]
        cls.sections = {section["id"]: section for section in cls.document["sections"]}
        cls.names = {entry["id"]: entry for entry in cls.document["names"]}


class Determinism(BakeCase):
    def test_bake_twice_is_byte_identical(self):
        again, _ = pipeline._outputs()
        self.assertEqual(again[manifest.ARTIFACT_PATH], self.outputs[manifest.ARTIFACT_PATH])
        for path in self.outputs:
            self.assertEqual(again[path], self.outputs[path], path)

    def test_permuted_snapshot_is_identical(self):
        original = osm.load_snapshot()

        def shuffled(path=None):
            return osm.Snapshot(
                path=original.path,
                elements=list(reversed(original.elements)),
                timestamp=original.timestamp,
                generator=original.generator,
                copyright=original.copyright,
            )

        with mock.patch.object(pipeline.osm, "load_snapshot", shuffled):
            again, _ = pipeline._outputs()
        self.assertEqual(again[manifest.ARTIFACT_PATH], self.outputs[manifest.ARTIFACT_PATH])

    def test_committed_outputs_match_a_fresh_bake(self):
        self.assertGreater(self.info["checked"] if "checked" in self.info else 1, 0)
        for path, data in self.outputs.items():
            self.assertTrue(path.exists(), path)
            self.assertEqual(path.read_bytes(), data, path)


class Projection(BakeCase):
    def test_three_control_points_agree_with_the_shipped_compiler(self):
        controls = pipeline.control_points(self.snapshot)
        self.assertGreaterEqual(len(controls), 4)
        self.assertTrue(pipeline._non_collinear(controls))
        for control in controls:
            self.assertLess(control["residual_m"], 0.05, control)

    def test_swapped_axes_is_rejected(self):
        swapped = []
        for control in pipeline.control_points(self.snapshot)[:3]:
            lon, lat = frame.unproject(*control["expected_xz"])
            x, z = frame.project(lat, lon)
            swapped.append(math.hypot(x - control["expected_xz"][0], z - control["expected_xz"][1]))
        self.assertGreater(min(swapped), 100.0)

    def test_frame_matches_the_published_formula(self):
        x, z = frame.project(106.575, 29.571)
        self.assertAlmostEqual(x, 512.0, places=6)
        self.assertAlmostEqual(z, -512.0, places=6)
        lon, lat = frame.unproject(352.8, 696.7)
        self.assertAlmostEqual(lon, 106.57335, places=4)
        self.assertAlmostEqual(lat, 29.56009, places=4)


class Clipping(BakeCase):
    def test_clipped_through_way_is_preserved(self):
        through = [
            section
            for section in self.document["sections"]
            if str(section["from"]).startswith("b:") and str(section["to"]).startswith("b:")
        ]
        self.assertTrue(through, "no way crosses the coverage polygon end to end")
        whole_ways = []
        for section in through:
            parent = int(section["parent"][1:])
            way = next(way for way in self.snapshot.elements if way.id == parent)
            outside = [
                point
                for point in way.points
                if not contract.ring_contains(self.polygon, point)
            ]
            self.assertTrue(outside, f"{section['id']} has no parent geometry outside coverage")
            middle = section["xyz_m"][len(section["xyz_m"]) // 2]
            self.assertTrue(contract.ring_contains(self.polygon, (middle[0], middle[2])))
            self.assertTrue(section["clipped"])
            if not contract.ring_contains(self.polygon, way.points[0]) and not contract.ring_contains(
                self.polygon, way.points[-1]
            ):
                whole_ways.append(section["id"])
        # The case an endpoint filter deletes outright: every node outside, the
        # middle inside.
        self.assertTrue(whole_ways, "no way passes through coverage with both ends outside")

    def test_every_crossing_way_is_represented(self):
        represented = {section["parent"] for section in self.document["sections"]}
        self.assertEqual(represented, set(self.document["coverage"]["crossing_ways"]))
        for way in self.snapshot.elements:
            hits = any(
                contract.ring_contains(self.polygon, point)
                for point in way.points
            ) or any(
                contract.ring_contains(self.polygon, ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2))
                for a, b in zip(way.points, way.points[1:])
            )
            if not hits:
                continue
            if any(tag not in tags.CLASS_TABLE for tag in [way.tags.get("highway")]):
                continue
            self.assertIn(f"w{way.id}", represented, f"way {way.id} intersects coverage but is missing")

    def test_halo_only_ways_are_reported_not_baked(self):
        coverage = json.loads(self.outputs[manifest.COVERAGE_PATH])
        halo = coverage["aoi"]["excluded_halo_ways"]
        self.assertTrue(halo)
        represented = {section["parent"] for section in self.document["sections"]}
        for way in halo:
            self.assertNotIn(f"w{way}", represented)

    def test_station_does_not_restart(self):
        by_parent: dict[str, list[dict]] = {}
        for section in self.document["sections"]:
            by_parent.setdefault(section["parent"], []).append(section)
        for parent, sections in by_parent.items():
            for section in sections:
                length = contract.section_length(section)
                self.assertLess(section["station0_m"] + length, 20000.0, parent)
            for section in sections:
                if not section["to"]:
                    continue
                for other in sections:
                    if other is section or other["from"] != section["to"]:
                        continue
                    expected = section["station0_m"] + contract.section_length(section)
                    self.assertAlmostEqual(other["station0_m"], expected, delta=0.001)


class Direction(BakeCase):
    def test_gold_route_is_one_way_forward(self):
        sections = [s for s in self.document["sections"] if s["parent"] == "w59146720"]
        self.assertTrue(sections)
        for section in sections:
            self.assertEqual(section["oneway"], "forward")
            self.assertGreater(section["forward_lanes"], 0)
            self.assertEqual(section["backward_lanes"], 0)

    def test_oneway_minus_one_travels_backwards(self):
        start = (300.0, 400.0)
        end = (400.0, 400.0)
        lonlat = [frame.unproject(*start), frame.unproject(*end)]
        way = osm.Way(
            id=990000001,
            nodes=[11, 12],
            tags={"highway": "tertiary", "oneway": "-1", "lanes": "2", "name": "测试路"},
            points=[start, end],
            lonlat=lonlat,
        )
        snapshot = osm.Snapshot(path=Path("synthetic"), elements=[way], timestamp="", generator="test", copyright="")
        polygon = {"polygon_xz": [(250.0, 350.0), (450.0, 350.0), (450.0, 550.0), (250.0, 550.0)]}

        class FlatElevation:
            def profile(self, points, bridge):
                return [230.0] * len(points)

        result = build.build(
            snapshot,
            FlatElevation(),
            {"names": {}, "ways": {}, "matches": []},
            {"halo_m": 50.0, "rects": [], "polygon_xz": polygon["polygon_xz"]},
            polygon,
            set(),
        )
        document = result["document"]
        document["source_manifest"] = "test"
        self.assertEqual(contract.validate(document), [])
        section = document["sections"][0]
        self.assertEqual(section["oneway"], "backward")
        self.assertEqual(section["forward_lanes"], 0)
        self.assertEqual(section["backward_lanes"], 2)
        # Geometry keeps the OSM node order; travel is what reverses.
        self.assertEqual(section["xyz_m"][0][0], 300.0)
        self.assertEqual(section["xyz_m"][-1][0], 400.0)
        self.assertEqual(section["from"], None)  # single-use node ports become null
        self.assertEqual(section["to"], None)

    def test_walk_only_has_no_lanes(self):
        walk = [section for section in self.document["sections"] if "drive" not in section["access"]]
        self.assertTrue(walk)
        for section in walk:
            self.assertEqual(section["forward_lanes"], 0)
            self.assertEqual(section["backward_lanes"], 0)
            self.assertTrue(section["clipped"] or section["from"] or section["to"])

    def test_oneway_with_backward_lanes_is_accepted(self):
        document = json.loads(self.outputs[manifest.ARTIFACT_PATH])
        document["sections"][0]["oneway"] = "backward"
        document["sections"][0]["forward_lanes"] = 0
        document["sections"][0]["backward_lanes"] = max(1, document["sections"][0]["backward_lanes"])
        codes = {error.code for error in contract.validate(document)}
        self.assertNotIn("oneway_lane_mismatch", codes)


class Junctions(BakeCase):
    def test_gold_route_junction_connects_two_named_streets(self):
        node = route.GOLD_ROUTE["junction_node"]
        junction = next(
            (item for item in self.document["junctions"] if item["id"] == f"j:n:{node}"), None
        )
        self.assertIsNotNone(junction, f"node {node} is not a junction")
        self.assertGreaterEqual(len(junction["approaches"]), 3)
        parents = {self.sections[approach["section_id"]]["parent"] for approach in junction["approaches"]}
        self.assertIn("w589450449", parents)  # 邹容路 pedestrian
        self.assertIn("w59146720", parents)  # 八一路
        # Every approach really terminates on the shared node.
        for approach in junction["approaches"]:
            section = self.sections[approach["section_id"]]
            point = section["xyz_m"][0] if approach["end"] == "start" else section["xyz_m"][-1]
            other = self.sections[junction["approaches"][0]["section_id"]]
            other_point = other["xyz_m"][0] if junction["approaches"][0]["end"] == "start" else other["xyz_m"][-1]
            self.assertLess(math.hypot(point[0] - other_point[0], point[2] - other_point[2]), 0.01)
            self.assertEqual(section["layer"], junction["layer"])

    def test_turns_respect_one_way(self):
        for junction in self.document["junctions"]:
            approaches = {approach["id"]: approach for approach in junction["approaches"]}
            for turn in junction["allowed_turns"]:
                target = approaches[turn["to"]]
                section = self.sections[target["section_id"]]
                if target["end"] == "start":
                    self.assertIn(section["oneway"], ("forward", "two_way"), turn)
                else:
                    self.assertIn(section["oneway"], ("backward", "two_way"), turn)

    def test_no_junction_across_levels(self):
        for junction in self.document["junctions"]:
            layers = {self.sections[approach["section_id"]]["layer"] for approach in junction["approaches"]}
            self.assertEqual(layers, {junction["layer"]})

    def test_stacked_crossing_is_not_a_junction(self):
        upper = route.GOLD_ROUTE["stacked_crossing_upper_way"]
        lower = route.GOLD_ROUTE["stacked_crossing_lower_way"]
        upper_sections = [s for s in self.document["sections"] if s["parent"] == f"w{upper}"]
        lower_sections = [s for s in self.document["sections"] if s["parent"] == f"w{lower}"]
        self.assertTrue(upper_sections and lower_sections)
        self.assertNotEqual({s["layer"] for s in upper_sections}, {s["layer"] for s in lower_sections})
        joined = set()
        for junction in self.document["junctions"]:
            parents = {self.sections[a["section_id"]]["parent"] for a in junction["approaches"]}
            if f"w{upper}" in parents and f"w{lower}" in parents:
                joined.add(junction["id"])
        self.assertEqual(joined, set(), "a stacked crossing must not be joined at one layer")


class Names(BakeCase):
    def test_curated_index_is_reproduced_exactly(self):
        by_zh = {entry["zh"]: entry for entry in self.document["names"]}
        checked = 0
        for feature in CURATED["features"]:
            properties = feature["properties"]
            zh, en = properties["name_zh"], properties["name_en"]
            ways = [way for way in self.snapshot.elements if way.name_zh == zh]
            represented = [
                way for way in ways if f"w{way.id}" in {s["parent"] for s in self.document["sections"]}
            ]
            if not represented:
                continue
            checked += 1
            self.assertIn(zh, by_zh, f"{zh} is in coverage but has no name entry")
            self.assertEqual(by_zh[zh]["en"], en, f"{zh} must read {en!r}")
            self.assertEqual(by_zh[zh]["source"], "curated")
            for way in represented:
                for section in (s for s in self.document["sections"] if s["parent"] == f"w{way.id}"):
                    self.assertEqual(section["name_id"], by_zh[zh]["id"])
        self.assertGreaterEqual(checked, 15, "the curated index barely intersects the bake")

    def test_no_name_is_borrowed_from_a_neighbour(self):
        allowed = {"osm", "curated", "authored"}
        reviewed = pipeline.load_override_bundle()["ways"]
        for section in self.document["sections"]:
            if not section["name_id"]:
                continue
            entry = self.names[section["name_id"]]
            way = next(way for way in self.snapshot.elements if f"w{way.id}" == section["parent"])
            self.assertIn(entry["source"], allowed)
            if way.name_zh:
                self.assertEqual(entry["zh"], way.name_zh)
            else:
                # Only a reviewed override may label a way that never named itself.
                self.assertIn(way.id, reviewed)
                self.assertEqual(entry["zh"], reviewed[way.id]["name_zh"])

    def test_bilingual_signs_are_present(self):
        entries = [entry for entry in self.document["names"] if entry["en"]]
        self.assertGreater(len(entries), 20)
        for entry in self.document["names"]:
            self.assertTrue(entry["zh"].strip())


class Geometry(BakeCase):
    def test_quantized_and_sorted(self):
        for section in self.document["sections"]:
            for point in section["xyz_m"]:
                for value in point:
                    self.assertEqual(value, round(value, 3), section["id"])
            for a, b in zip(section["xyz_m"], section["xyz_m"][1:]):
                self.assertGreaterEqual(
                    math.hypot(b[0] - a[0], b[2] - a[2]), contract.MIN_SEGMENT_M, section["id"]
                )
        ids = [section["id"] for section in self.document["sections"]]
        self.assertEqual(ids, sorted(ids))
        self.assertEqual([entry["id"] for entry in self.document["names"]], sorted(e["id"] for e in self.document["names"]))
        self.assertEqual(self.document["coverage"]["crossing_ways"], sorted(set(self.document["coverage"]["crossing_ways"])))

    def test_points_stay_inside_the_world(self):
        for section in self.document["sections"]:
            for x, y, z in section["xyz_m"]:
                self.assertTrue(frame.WORLD_X_M[0] <= x <= frame.WORLD_X_M[1], section["id"])
                self.assertTrue(frame.WORLD_Z_M[0] <= z <= frame.WORLD_Z_M[1], section["id"])
                self.assertTrue(frame.WORLD_Y_M[0] <= y <= frame.WORLD_Y_M[1], section["id"])

    def test_widths_are_never_zero_and_arterials_are_measured(self):
        for section in self.document["sections"]:
            if section["width_m"] is not None:
                self.assertGreater(section["width_m"], 1.0, section["id"])
        widths = {}
        for section in self.document["sections"]:
            if section["width_source"] == "authored":
                widths.setdefault(section["name_id"], set()).add(section["width_m"])
        expected = {"n:minzu-rd": 30.0, "n:zourong-rd": 30.0, "n:zhonghua-rd": 24.0, "n:bayi-rd": 22.0}
        for name_id, width in expected.items():
            self.assertIn(width, widths.get(name_id, set()), name_id)

    def test_decks_and_tunnels_are_labelled(self):
        for section in self.document["sections"]:
            prefix = section["surface_id"].split(":", 1)[0]
            self.assertIn(prefix, {"ground", "deck", "tunnel", "walk"})
            if "drive" not in section["access"]:
                self.assertEqual(prefix, "walk")

    def test_rings_close_geometrically(self):
        seams = [s for s in self.document["sections"] if s["to"] is None and s["parent"] == "w1358370847"]
        ring = [s for s in self.document["sections"] if s["parent"] == "w1358370847"]
        self.assertEqual(len(seams), 1)
        first = ring[0]["xyz_m"][0]
        last = [s for s in ring if s["to"] is None][0]["xyz_m"][-1]
        self.assertLess(math.hypot(first[0] - last[0], first[2] - last[2]), 0.01)


class GoldRoute(BakeCase):
    def test_apple_store_is_on_the_left_facing_chaotianmen(self):
        self.assertGreater(route.apple_is_left(), 0)
        report = route.gold_route_report(self.document)
        self.assertTrue(report["start"]["apple_is_left"])
        self.assertGreater(report["start"]["distance_monument_to_chaotianmen_m"], 500)
        self.assertAlmostEqual(report["start"]["heading_deg"], 68.3, delta=1.0)

    def test_sloping_side_street_really_slopes(self):
        report = route.gold_route_report(self.document)
        self.assertGreater(report["sloping_side_street"]["grade_percent"], 8.0)
        self.assertGreater(report["second_street"]["grade_percent"], 8.0)
        self.assertTrue(report["sloping_side_street"]["sections"])

    def test_route_ways_are_in_the_document(self):
        report = route.gold_route_report(self.document)
        for key in ("plaza_ring", "shopping_street", "second_street", "third_street", "sloping_side_street"):
            self.assertTrue(report[key]["sections"], key)
        self.assertIsNotNone(report["junction"], "the gold route junction must exist")

    def test_names_are_bilingual_or_flagged(self):
        report = route.gold_route_report(self.document)
        self.assertTrue(any("Zourong" in name for name in report["shopping_street"]["name"]))
        self.assertTrue(any("Bayi" in name for name in report["second_street"]["name"]))


class Coverage(BakeCase):
    def test_shipped_slice_is_a_strict_subset_of_the_frame(self):
        coverage = json.loads(self.outputs[manifest.COVERAGE_PATH])
        self.assertGreater(coverage["length_m_frame"], coverage["length_m_shipped_slice"])
        self.assertLess(coverage["share_of_frame_in_shipped_slice"], 0.5)
        self.assertGreater(coverage["share_of_frame_in_shipped_slice"], 0.1)
        self.assertEqual(
            sorted(coverage["by_class_frame_m"]), sorted(coverage["by_class_shipped_slice_m"])
        )

    def test_exceptions_are_classified(self):
        coverage = json.loads(self.outputs[manifest.COVERAGE_PATH])
        exceptions = coverage["exceptions"]
        for feature in ("dangle", "clipped_at_coverage", "halo_only_way"):
            self.assertIn(feature, exceptions)
        self.assertNotIn("degree_guard_drop", exceptions)

    def test_manifest_records_every_digest(self):
        manifest_doc = json.loads(self.outputs[manifest.MANIFEST_PATH])
        self.assertEqual(manifest_doc["bake"]["sha256"], self.info["sha256"])
        self.assertEqual(manifest_doc["bake"]["bytes"], len(self.outputs[manifest.ARTIFACT_PATH]))
        self.assertEqual(manifest_doc["bundle_sha256"], manifest_doc["source_manifest"].split(":")[-1])
        self.assertEqual(self.document["source_manifest"], manifest_doc["source_manifest"])
        roles = {row["role"] for row in manifest_doc["sources"]}
        self.assertTrue({"street_snapshot", "elevation", "shipped_slice", "walled_frame", "query", "override"} <= roles)
        self.assertIn("ODbL", manifest_doc["licences"]["street_data"]["licence"])


if __name__ == "__main__":
    unittest.main()
