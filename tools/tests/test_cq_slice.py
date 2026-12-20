#!/usr/bin/env python3
"""Scoped tests for the playable Chongqing slice under `assets/maps/chongqing_cbd`.

Run with:
    python3 -m unittest tools.tests.test_cq_slice -v
"""

from __future__ import annotations

import json
import hashlib
import re
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools"
SLICE = ROOT / "assets" / "maps" / "chongqing_cbd"
RUST = ROOT / "crates" / "GTCSA" / "src" / "city_chunks" / "geography_cq.rs"
DISTRICTS = {"jiefangbei", "hongyadong", "jialing_riverside"}


def load(path: Path):
    return json.loads(path.read_text(encoding="utf-8"))


class SliceDocumentTest(unittest.TestCase):
    def test_documents_match_a_fresh_build(self):
        result = subprocess.run(
            [sys.executable, str(TOOLS / "build_cq_slice.py"), "--check"],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_metamap_grid_is_complete_and_chongqing_only(self):
        meta = load(SLICE / "metamap.json")
        self.assertEqual(meta["schema_version"], 3)
        self.assertEqual(meta["chunk_size_m"], 128.0)
        coords = {(chunk["coord"]["cx"], chunk["coord"]["cz"]) for chunk in meta["chunks"]}
        self.assertEqual(coords, {(cx, cz) for cx in range(6) for cz in range(7)})
        districts = {chunk["district"] for chunk in meta["chunks"]}
        self.assertTrue(districts <= DISTRICTS, districts)
        self.assertGreater(len(meta["nodes"]), 100)
        self.assertGreater(len(meta["lanes"]), 200)

    def test_lanes_carry_bridge_tunnel_and_lane_counts(self):
        meta = load(SLICE / "metamap.json")
        lanes = meta["lanes"]
        self.assertTrue(any(lane["bridge"] for lane in lanes))
        self.assertTrue(any(lane["tunnel"] for lane in lanes))
        for lane in lanes:
            self.assertGreaterEqual(lane["lanes_total"], 1)
            self.assertIn(lane["district"], DISTRICTS)
            self.assertGreaterEqual(len(lane["control_points"]), 2)

    def test_everything_is_rebased_on_the_river(self):
        slice_meta = load(SLICE / "slice.json")
        self.assertEqual(slice_meta["river_datum_m"], 168.0)
        meta = load(SLICE / "metamap.json")
        ys = [node["pos"][1] for node in meta["nodes"]]
        self.assertGreaterEqual(min(ys), -2.0)
        self.assertLessEqual(max(ys), meta["city_bounds"]["max"][1])
        self.assertGreater(max(ys) - min(ys), 30.0)
        for chunk in meta["chunks"]:
            ground = chunk.get("ground_y_m")
            if ground is not None:
                self.assertGreaterEqual(ground, -2.0)
                self.assertLessEqual(ground, meta["city_bounds"]["max"][1])

    def test_lots_are_chunk_local(self):
        lots = load(SLICE / "building_lots.json")
        self.assertEqual(lots["chunk_size_m"], 128.0)
        self.assertEqual(len(lots["chunks"]), 42)
        total = 0
        known = {row["id"] for row in lots["archetypes"]}
        for chunk in lots["chunks"]:
            self.assertFalse(chunk["authored"])
            for lot in chunk["lots"]:
                total += 1
                self.assertIn(lot["archetype"], known)
                self.assertEqual(
                    (int(lot["center"][0] // 128), int(lot["center"][1] // 128)),
                    (chunk["cx"], chunk["cz"]),
                )
                self.assertGreater(lot["height_m"], 0.0)
                self.assertIn("support_level_m", lot)
                if lot["support_level_m"] is not None:
                    self.assertLessEqual(lot["support_level_m"], lots["city_bounds"]["max"][1])
        self.assertGreater(total, 100)

    def test_rust_geography_matches_the_slice(self):
        source = RUST.read_text(encoding="utf-8")
        self.assertIn('include_str!("../../../../assets/maps/chongqing_cbd/metamap.json")', source)
        self.assertIn('include_str!("../../../../assets/maps/chongqing_cbd/building_lots.json")', source)
        self.assertIn("pub const CQ_CHUNKS_X: i16 = 6;", source)
        self.assertIn("pub const CQ_CHUNKS_Z: i16 = 7;", source)
        self.assertIn("pub const CQ_RIVER_DATUM_M: f32 = 168.0;", source)
        for landmark in load(SLICE / "slice.json")["landmarks"]:
            self.assertIn(landmark["id"], source)
            self.assertIn(f"{landmark['x']:.1f}", source)
            self.assertIn(f"{landmark['z']:.1f}", source)

    def test_attribution_names_both_licences(self):
        text = (SLICE / "ATTRIBUTION.md").read_text(encoding="utf-8")
        self.assertIn("OpenStreetMap contributors", text)
        self.assertIn("ODbL", text)
        self.assertIn("Copernicus", text)
        self.assertIsNone(re.search(r"CC0", text))

    def test_slice_does_not_reuse_hk_district_ids(self):
        meta = load(SLICE / "metamap.json")
        hk = {"sheung_wan", "central", "admiralty", "wan_chai", "mid_levels"}
        self.assertFalse({lane["district"] for lane in meta["lanes"]} & hk)
        self.assertFalse({chunk["district"] for chunk in meta["chunks"]} & hk)

    def test_every_parcel_is_a_single_footprint(self):
        """The merged geo layer lists each building twice; the slice must not.

        Duplicate rows compiled into two coplanar shells per parcel, which is
        what made the block read as pale double-lit slabs.
        """
        document = load(SLICE / "building_lots.json")
        seen: set[tuple] = set()
        seen_osm: set[int] = set()
        for chunk in document["chunks"]:
            for lot in chunk["lots"]:
                key = (
                    lot["osm_id"],
                    round(lot["center"][0], 1),
                    round(lot["center"][1], 1),
                )
                if lot["osm_id"] is None:
                    key = (
                        None,
                        round(lot["center"][0], 2),
                        round(lot["center"][1], 2),
                        round(lot["yaw_rad"], 4),
                    )
                else:
                    # One OSM feature is one parcel, even when the merged layer
                    # repeats it with a swapped size pair or 1 cm of jitter.
                    self.assertNotIn(lot["osm_id"], seen_osm, f"duplicate osm_id {lot['osm_id']}")
                    seen_osm.add(lot["osm_id"])
                self.assertNotIn(key, seen, f"duplicate parcel {key}")
                seen.add(key)

    def test_heights_keep_their_provenance(self):
        """Only estimated heights may be re-profiled into a skyline in Rust."""
        document = load(SLICE / "building_lots.json")
        allowed = {"osm_height", "osm_levels", "district_median_estimate"}
        counts: dict[str, int] = {}
        for chunk in document["chunks"]:
            for lot in chunk["lots"]:
                source = lot.get("height_source")
                self.assertIn(source, allowed, f"lot {lot['id']} has {source!r}")
                counts[source] = counts.get(source, 0) + 1
        self.assertGreater(counts.get("district_median_estimate", 0), 0)
        self.assertGreater(counts.get("osm_height", 0), 0)


class FacadeLibraryTest(unittest.TestCase):
    """The Rust facade slots, the licence manifest and assets/ must agree.

    The layout is rebuilt in parallel, so the facade library is the stable
    contract: every slot in `FACADE_FAMILIES` has a manifest entry with the same
    horizontal/vertical repeat, and both trees ship the derived PBR files.
    """

    MANIFEST = ROOT / "map_sources" / "chongqing" / "textures" / "textures_manifest.json"

    def _rust_block(self, name: str) -> str:
        text = RUST.read_text(encoding="utf-8")
        match = re.search(rf"pub const {name}: \[[^\]]+\] = \[(.*?)\n\];", text, re.S)
        self.assertIsNotNone(match, f"{name} not found in {RUST}")
        return match.group(1)

    def test_facade_slots_match_the_manifest(self):
        manifest = {family["id"]: family for family in load(self.MANIFEST)["families"]}
        procedural = {
            family["id"]: family
            for family in load(SLICE / "textures" / "procedural_manifest.json")["families"]
        }
        families = re.findall(r'"([^"]+)"', self._rust_block("FACADE_FAMILIES"))
        self.assertEqual(
            len(families), 11, "expected ten facades plus the podium frontage"
        )
        uvs = [
            (float(u), float(v))
            for u, v in re.findall(r"\(([\d.]+),\s*([\d.]+)\)", self._rust_block("FACADE_TILE_UV_M"))
        ]
        self.assertEqual(len(uvs), len(families))
        for family, (u, v) in zip(families, uvs, strict=True):
            # Every family is either a CC0 photo pack (with its upstream URL) or
            # a procedural family recorded with the same CC0 dedication.
            if family in manifest:
                entry = manifest[family]
                self.assertEqual(entry["license"], "CC0-1.0", family)
                self.assertTrue(entry.get("upstream_url"), f"{family} has no source URL")
                self.assertAlmostEqual(entry["metres_per_tile"], u, places=2)
                self.assertAlmostEqual(entry["metres_per_tile_v"], v, places=2)
            else:
                self.assertIn(family, procedural, f"{family} has no licence record")
                entry = procedural[family]
                self.assertEqual(entry["license"], "CC0-1.0", family)
                self.assertEqual(entry["source"], "procedural", family)
                self.assertEqual(entry["generator"], "tools/make_cq_proc_textures.py")
            # The faceted podium is a 4.2 m band, not a storey grid, so its V is
            # one facet row rather than a tower repeat.
            if family not in ("cq_board_concrete", "cq_podium_facets"):
                self.assertGreater(
                    v, 10.0, f"{family} still squeezes storeys into one floor"
                )

    def test_retired_facades_are_not_shipped(self):
        retired = {
            "cq_curtain_glass",
            "cq_office_grid",
            "cq_glass_warm_night",
            "cq_old_tiles",
            "ph_rect_facade_tiles",
            "ph_concrete_tile_facade",
        }
        runtime = SLICE / "textures"
        for family in retired:
            self.assertFalse(
                (runtime / family).exists(),
                f"{family} is no longer in the library but still ships",
            )

    def test_every_facade_has_full_pbr_files(self):
        families = re.findall(r'"([^"]+)"', self._rust_block("FACADE_FAMILIES"))
        for family in families:
            for name in ("albedo", "normal", "rough", "albedo_low", "normal_low", "rough_low"):
                self.assertTrue(
                    any((SLICE / "textures" / family / f"{name}.{ext}").exists() for ext in ("jpg", "png")),
                    f"{family} is missing {name}",
                )

    def test_procedural_manifest_matches_the_shipped_files(self):
        manifest = load(SLICE / "textures" / "procedural_manifest.json")
        families = {entry["id"]: entry for entry in manifest["families"]}
        for family in ("cq_led_cyan", "cq_led_amber", "cq_led_red", "cq_apple_glass", "cq_monument_stone"):
            self.assertIn(family, families)
        for family, entry in families.items():
            self.assertEqual(entry["license"], "CC0-1.0", family)
            self.assertEqual(entry["source"], "procedural", family)
            self.assertTrue(entry["files"], f"{family} records no files")
            for name, meta in entry["files"].items():
                path = SLICE / "textures" / family / name
                self.assertTrue(path.exists(), f"{family}/{name} is recorded but missing")
                self.assertEqual(
                    hashlib.sha256(path.read_bytes()).hexdigest(),
                    meta["sha256"],
                    f"{family}/{name} hash drifted from the manifest",
                )

    def test_generator_family_list_matches_the_manifest(self):
        """The generator script is the only writer of the procedural manifest."""
        source = (ROOT / "tools" / "make_cq_proc_textures.py").read_text(encoding="utf-8")
        block = re.search(r"PROC_FAMILIES = \[(.*?)\]", source, re.S)
        self.assertIsNotNone(block, "PROC_FAMILIES not found in the generator")
        generated = re.findall(r'"([^"]+)"', block.group(1))
        self.assertTrue(generated, "the generator declares no families")
        self.assertEqual(len(generated), len(set(generated)), "duplicate family id")

        manifest = {
            entry["id"]: entry
            for entry in load(SLICE / "textures" / "procedural_manifest.json")["families"]
        }
        self.assertEqual(sorted(generated), sorted(manifest))

        required = {"normal.jpg", "normal_low.jpg", "rough.jpg", "rough_low.jpg"}
        for family in generated:
            self.assertTrue(
                (SLICE / "textures" / family).is_dir(),
                f"{family} is generated but not shipped",
            )
            entry = manifest[family]
            self.assertEqual(entry["generator"], "tools/make_cq_proc_textures.py")
            files = set(entry["files"])
            self.assertTrue(required <= files, f"{family} records an incomplete PBR pack")
            self.assertTrue(
                "albedo.jpg" in files or "albedo.png" in files,
                f"{family} records no albedo",
            )


if __name__ == "__main__":
    unittest.main(verbosity=2)
