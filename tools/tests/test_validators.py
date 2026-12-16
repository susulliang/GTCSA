#!/usr/bin/env python3
"""Automated checks for the v0.2.4 W0-4 validators.

Run with either:

    python3 -m unittest discover -s tools/tests -v
    python3 tools/tests/test_validators.py

These are process-level tests on purpose: the acceptance contract is an exit
code (`validate_assets.py` exits 1 on a renamed GLB; both generators exit 1 on a
malformed `editor_overrides.json` fixture), not an internal return value.
"""

from __future__ import annotations

import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools"
FIXTURES = TOOLS / "fixtures" / "editor_overrides"
sys.path.insert(0, str(TOOLS))

import hk_editor_overrides  # noqa: E402

METAMAP = ROOT / "assets" / "maps" / "hk_downtown" / "metamap.json"
LOTS = ROOT / "assets" / "maps" / "hk_downtown" / "building_lots.json"


def run_tool(script: str, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(TOOLS / script), *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )


def load_documents() -> tuple[dict, dict]:
    return (
        json.loads(METAMAP.read_text(encoding="utf-8")),
        json.loads(LOTS.read_text(encoding="utf-8")),
    )


def valid_patch(ops: list[dict]) -> dict:
    metamap, lots = load_documents()
    return {
        "schema_version": 1,
        "generated_by": "GTCSA in-game editor (--editor)",
        "base_layout_revision": hk_editor_overrides.layout_revision(metamap, lots),
        "ops": ops,
    }


URBAN_OPS = [
    {
        "id": "bldg_0001",
        "op": "place",
        "kind": "building",
        "archetype": "tong_lau_shophouse",
        "district": "sheung_wan",
        "pos": [12.5, 0.036, -40.0],
        "yaw_rad": 1.5708,
        "scale": [1.0, 1.0, 1.0],
    },
    {
        "id": "car_0001",
        "op": "place",
        "kind": "parked_car",
        "archetype": "cyber_coupe",
        "pos": [6.8, 0.036, 20.0],
        "yaw_rad": 0.0,
    },
    {
        "id": "coh_0001",
        "op": "place",
        "kind": "cohort_anchor",
        "cohort": "dragons",
        "pos": [30.0, 0.036, -8.0],
        "yaw_rad": 3.14,
        "radius_m": 18.0,
    },
    {
        "id": "road_0001",
        "op": "place",
        "kind": "roadway",
        "class": "side_street",
        "points": [[0.0, 0.036, -20.0], [0.0, 0.036, 20.0]],
    },
    {
        "id": "walk_0001",
        "op": "place",
        "kind": "walkway",
        "pos": [0.0, 6.2, 0.0],
        "yaw_rad": 0.0,
        "length_m": 24.0,
        "width_m": 2.4,
    },
]


class ValidateAssetsTests(unittest.TestCase):
    def test_repository_tree_passes(self) -> None:
        result = run_tool("validate_assets.py")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("contract GLBs: 21/21 ok", result.stdout)
        self.assertIn("(9 base rigs, 4 fixers, 8 attachments)", result.stdout)
        self.assertIn("characters: OK", result.stdout)

    def test_json_report_is_complete_and_clean(self) -> None:
        result = run_tool("validate_assets.py", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        payload = json.loads(result.stdout)
        self.assertTrue(payload["ok"])
        self.assertEqual(payload["failures"], [])
        kinds = [row["kind"] for row in payload["files"]]
        self.assertEqual(kinds.count("base_rig"), 9)
        self.assertEqual(kinds.count("fixer"), 4)
        self.assertEqual(kinds.count("attachment"), 8)
        self.assertEqual(len(payload["files"]), 27)

    def test_renamed_glb_exits_1_and_names_the_file(self) -> None:
        victim = ROOT / "assets" / "characters" / "swat_rigged.glb"
        parked = victim.with_name(victim.name + ".w0-rename-test")
        self.assertTrue(victim.is_file(), f"fixture precondition: {victim} must exist")
        if parked.exists():  # a previous interrupted run left the file parked
            parked.replace(victim)
        victim.rename(parked)
        try:
            result = run_tool("validate_assets.py")
        finally:
            parked.rename(victim)

        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("assets/characters/swat_rigged.glb", result.stdout)
        self.assertIn("listed in the manifest but missing on disk", result.stdout)
        self.assertIn("contract GLBs: 20/21 ok", result.stdout)
        # the rename is undone, so a second run must be green again
        self.assertEqual(run_tool("validate_assets.py").returncode, 0)

    def test_missing_manifest_exits_2(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            result = run_tool("validate_assets.py", "--root", temp)
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        self.assertIn("cannot read", result.stderr)

    def test_packaged_root_with_only_the_manifest_fails(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            target = root / "assets" / "characters"
            target.mkdir(parents=True)
            shutil.copy2(
                ROOT / "assets" / "characters" / "characters_manifest.json",
                target / "characters_manifest.json",
            )
            result = run_tool("validate_assets.py", "--root", temp)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("contract GLBs: 0/21 ok", result.stdout)


class EditorOverridesCheckTests(unittest.TestCase):
    def test_absent_default_patch_passes_with_a_notice(self) -> None:
        if hk_editor_overrides.DEFAULT_OVERRIDES.exists():
            self.skipTest("the repository now ships editor_overrides.json")
        for script in ("build_hk_chunks.py", "build_hk_metamap.py"):
            result = run_tool(script, "--check")
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("is absent — no editor overrides to validate", result.stdout)

    def test_explicit_missing_patch_fails(self) -> None:
        result = run_tool(
            "build_hk_chunks.py", "--check", "--overrides", "tools/fixtures/does-not-exist.json"
        )
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("explicit --overrides file is missing", result.stderr)

    def test_malformed_fixtures_fail_with_the_expected_reason(self) -> None:
        expectations = {
            "duplicate_ids.json": "duplicate id",
            "nan_scale.json": "non-finite JSON literal NaN",
            "out_of_bounds.json": "is outside the city envelope",
            "unknown_archetype.json": "unknown building archetype 'haunted_tenement'",
            "unknown_kind.json": "unknown kind 'dragon_statue'",
            "unsorted_ops.json": "ops are not sorted by id",
            "wrong_revision.json": "does not match the compiled layout",
            "zero_scale.json": "scale[1] must be positive",
        }
        for name, marker in sorted(expectations.items()):
            with self.subTest(fixture=name):
                path = FIXTURES / name
                self.assertTrue(path.is_file(), f"missing fixture {path}")
                result = run_tool("build_hk_chunks.py", "--check", "--overrides", str(path))
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn(marker, result.stderr)
                self.assertIn(name, result.stderr)

    def test_metamap_check_rejects_a_malformed_fixture(self) -> None:
        result = run_tool(
            "build_hk_metamap.py", "--check", "--overrides", str(FIXTURES / "unsorted_ops.json")
        )
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("ops are not sorted by id", result.stderr)

    def test_canonical_patch_passes_both_generators(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "editor_overrides.json"
            path.write_text(
                json.dumps(valid_patch(URBAN_OPS), indent=1, ensure_ascii=False) + "\n",
                encoding="utf-8",
            )
            for script in ("build_hk_chunks.py", "build_hk_metamap.py"):
                result = run_tool(script, "--check", "--overrides", str(path))
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn("editor_overrides.json OK", result.stdout)

    def test_regeneration_applies_a_building_move_deterministically(self) -> None:
        _metamap, lots = load_documents()
        chunk, lot = self._movable_lot(lots)
        origin = [lot["center"][0], 0.0, lot["center"][1]]
        move = {
            "id": f"lot:{chunk['cx']}:{chunk['cz']}:{lot['id']}",
            "op": "move",
            "kind": "building",
            "archetype": lot["archetype"],
            "pos": [origin[0] + 1.0, 0.0, origin[2]],
        }
        with tempfile.TemporaryDirectory() as temp:
            patch = Path(temp) / "editor_overrides.json"
            patch.write_text(
                json.dumps(valid_patch([move]), indent=1, ensure_ascii=False) + "\n",
                encoding="utf-8",
            )
            outputs = []
            for name in ("first", "second"):
                out = Path(temp) / f"{name}.json"
                result = run_tool("build_hk_chunks.py", "--overrides", str(patch), "--out", str(out))
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn("applied 1 building record", result.stdout)
                outputs.append(out.read_bytes())
            self.assertEqual(outputs[0], outputs[1], "two runs are byte-identical")

            regenerated = json.loads(outputs[0])
            moved = next(
                row
                for row in next(
                    chunk_row
                    for chunk_row in regenerated["chunks"]
                    if (chunk_row["cx"], chunk_row["cz"]) == (chunk["cx"], chunk["cz"])
                )["lots"]
                if row["id"] == lot["id"]
            )
            self.assertAlmostEqual(moved["center"][0], origin[0] + 1.0, places=4)

    def test_tombstone_deletion_removes_the_lot(self) -> None:
        _metamap, lots = load_documents()
        chunk = next(
            chunk for chunk in lots["chunks"] if not chunk["authored"] and len(chunk["lots"]) > 1
        )
        victim = chunk["lots"][0]
        delete = {
            "id": f"lot:{chunk['cx']}:{chunk['cz']}:{victim['id']}",
            "op": "delete",
            "kind": "building",
        }
        with tempfile.TemporaryDirectory() as temp:
            patch = Path(temp) / "editor_overrides.json"
            patch.write_text(json.dumps(valid_patch([delete])), encoding="utf-8")
            out = Path(temp) / "lots.json"
            result = run_tool("build_hk_chunks.py", "--overrides", str(patch), "--out", str(out))
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            regenerated = json.loads(out.read_text(encoding="utf-8"))
            remaining = [
                lot
                for row in regenerated["chunks"]
                if (row["cx"], row["cz"]) == (chunk["cx"], chunk["cz"])
                for lot in row["lots"]
            ]
            self.assertNotIn(victim["id"], {lot["id"] for lot in remaining})
            self.assertEqual(len(remaining), len(chunk["lots"]) - 1)

    def test_regeneration_applies_a_parked_slot_move(self) -> None:
        metamap, _lots = load_documents()
        slot = next(
            (row for row in metamap["parked_vehicles"] if row.get("slot_id")), None
        )
        if slot is None:
            self.skipTest("regenerate metamap.json once to assign slot ids")
        move = {
            "id": f"car:{slot['slot_id']}",
            "op": "move",
            "kind": "parked_car",
            "archetype": slot["allowed_archetypes"][0],
            "pos": [slot["pos"][0] + 1.0, slot["pos"][1], slot["pos"][2]],
        }
        with tempfile.TemporaryDirectory() as temp:
            patch = Path(temp) / "editor_overrides.json"
            patch.write_text(json.dumps(valid_patch([move])), encoding="utf-8")
            out = Path(temp) / "metamap.json"
            result = run_tool("build_hk_metamap.py", "--overrides", str(patch), "--out", str(out))
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            regenerated = json.loads(out.read_text(encoding="utf-8"))
            moved = next(
                row for row in regenerated["parked_vehicles"] if row["slot_id"] == slot["slot_id"]
            )
            self.assertAlmostEqual(moved["pos"][0], slot["pos"][0] + 1.0, places=4)

    def test_placed_building_keeps_its_patch_id_across_regeneration(self) -> None:
        _metamap, lots = load_documents()
        chunk = next(
            row
            for row in lots["chunks"]
            if not row["authored"] and row["building_lots"] and (row["cx"], row["cz"]) == (1, 0)
        )
        place = {
            "id": "new_bldg_0001",
            "op": "place",
            "kind": "building",
            "archetype": "tong_lau_shophouse",
            "district": "central",
            "pos": [chunk["cx"] * 128.0 + 64.0, 0.0, chunk["cz"] * 128.0 + 64.0],
            "yaw_rad": 0.0,
            "scale": [1.0, 1.0, 1.0],
        }
        with tempfile.TemporaryDirectory() as temp:
            patch = Path(temp) / "editor_overrides.json"
            patch.write_text(json.dumps(valid_patch([place])), encoding="utf-8")
            out = Path(temp) / "lots.json"
            result = run_tool("build_hk_chunks.py", "--overrides", str(patch), "--out", str(out))
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            regenerated = json.loads(out.read_text(encoding="utf-8"))
            target = next(
                row for row in regenerated["chunks"] if (row["cx"], row["cz"]) == (1, 0)
            )
            placed = [lot for lot in target["lots"] if lot.get("lot_id") == "new_bldg_0001"]
            self.assertEqual(len(placed), 1, "the placed parcel keeps the patch ID")
            self.assertEqual(placed[0]["archetype"], "tong_lau_shophouse")

    def test_regeneration_rejects_a_stale_base_revision(self) -> None:
        _metamap, lots = load_documents()
        chunk, lot = self._movable_lot(lots)
        patch = valid_patch(
            [
                {
                    "id": f"lot:{chunk['cx']}:{chunk['cz']}:{lot['id']}",
                    "op": "move",
                    "kind": "building",
                    "archetype": lot["archetype"],
                    "pos": [lot["center"][0] + 1.0, 0.0, lot["center"][1]],
                }
            ]
        )
        patch["base_layout_revision"] = "layout-0000000000000000"
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "editor_overrides.json"
            path.write_text(json.dumps(patch), encoding="utf-8")
            out = Path(temp) / "lots.json"
            result = run_tool("build_hk_chunks.py", "--overrides", str(path), "--out", str(out))
            self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
            self.assertIn("does not match the compiled layout", result.stderr)
            self.assertFalse(out.exists(), "a rejected patch writes nothing")

    @staticmethod
    def _movable_lot(lots: dict) -> tuple[dict, dict]:
        for chunk in lots["chunks"]:
            if chunk["authored"]:
                continue
            origin_x = chunk["cx"] * lots["chunk_size_m"]
            for lot in chunk["lots"]:
                if lot["center"][0] + lot["size"][0] * 0.5 + 1.5 < origin_x + lots["chunk_size_m"]:
                    return chunk, lot
        raise AssertionError("no movable generated lot")

    def test_layout_revision_is_the_cross_language_golden(self) -> None:
        # editor/world.rs asserts the same constant from the Rust canonicalizer.
        self.assertEqual(
            hk_editor_overrides.layout_revision(*load_documents()),
            "layout-d09a03c43854901e",
        )

    def test_layout_revision_is_deterministic_and_content_bound(self) -> None:
        metamap, lots = load_documents()
        revision = hk_editor_overrides.layout_revision(metamap, lots)
        self.assertEqual(revision, hk_editor_overrides.layout_revision(metamap, lots))
        self.assertRegex(revision, r"^layout-[0-9a-f]{16}$")
        self.assertNotEqual(revision, hk_editor_overrides.layout_revision(metamap, None))
        mutated = json.loads(json.dumps(lots))
        mutated["chunks"][0]["district"] = "replanned"
        self.assertNotEqual(revision, hk_editor_overrides.layout_revision(metamap, mutated))

    def test_h4_surface_provenance_and_size_cap(self) -> None:
        """Every H4 source row is licensed, hashed and under the 2 MB asset cap."""
        manifest_path = ROOT / "assets" / "textures" / "hk_surfaces" / "surfaces_manifest.json"
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        self.assertGreaterEqual(len(manifest["surfaces"]), 3)
        for surface in manifest["surfaces"]:
            self.assertEqual(surface["license"], "CC0-1.0")
            self.assertTrue(surface["upstream_url"].startswith("https://ambientcg.com/view?id="))
            self.assertRegex(surface["upstream_zip_sha256"], r"^[0-9a-f]{64}$")
            self.assertGreater(surface["metres_per_tile"], 0.0)
            self.assertIn("+Y", surface["normal_convention"])
            for name, info in surface["files"].items():
                path = ROOT / "assets" / "textures" / "hk_surfaces" / surface["id"] / name
                self.assertTrue(path.is_file(), f"missing {path}")
                self.assertLess(path.stat().st_size, 2 * 1024 * 1024, f"{path} over 2 MB")
                self.assertRegex(info["sha256"], r"^[0-9a-f]{64}$")
        check = run_tool("fetch_hk_surfaces.py", "--check")
        self.assertEqual(check.returncode, 0, check.stdout + check.stderr)

    def test_unknown_keys_are_rejected(self) -> None:
        patch = valid_patch([dict(URBAN_OPS[0], archetpe="tong_lau_shophouse")])
        problems = hk_editor_overrides.validate(patch, *load_documents())
        self.assertTrue(any("unknown key 'archetpe'" in problem for problem in problems))


if __name__ == "__main__":
    unittest.main(verbosity=2)
