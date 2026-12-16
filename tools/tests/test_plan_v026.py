#!/usr/bin/env python3
"""Tests for the v0.2.6 W0 data contracts, validator and vector exporter.

Run with either:
    python3 -m unittest discover -s tools/tests -v
    python3 tools/tests/test_plan_v026.py
"""

from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools"
PLAN = ROOT / "assets" / "maps" / "hk_downtown" / "plan_v026"
MAP = ROOT / "assets" / "maps" / "hk_downtown"
VECTORS = ROOT / "captures" / "v026" / "plan"
FIXTURE = TOOLS / "fixtures" / "plan_v026" / "sample_plan.json"


def run(script: str, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run([sys.executable, str(TOOLS / script), *args], cwd=ROOT,
                          capture_output=True, text=True)


def load(path: Path):
    return json.loads(path.read_text(encoding="utf-8"))


def copy_plan(dst: Path):
    for name in ("schema.json", "spines.json", "ports.json"):
        shutil.copy2(PLAN / name, dst / name)


def copy_plan_with_districts(dst: Path):
    """Copy the W0 write set plus the read-only district submissions it cites."""
    copy_plan(dst)
    source = PLAN / "districts"
    for district in sorted(source.iterdir()):
        target = dst / "districts" / district.name
        target.mkdir(parents=True, exist_ok=True)
        for name in ("REPORT.md", "district.json"):
            shutil.copy2(district / name, target / name)


class PlanDocumentsTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.schema = load(PLAN / "schema.json")
        cls.spines = load(PLAN / "spines.json")
        cls.ports = load(PLAN / "ports.json")
        cls.metamap = load(MAP / "metamap.json")
        cls.lots = load(MAP / "building_lots.json")
        cls.fixture_doc = load(MAP / "v024_world_fixture.json")

    def test_repository_plan_passes_validator(self):
        result = run("validate_plan_v026.py")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("result    : OK", result.stdout)

    def test_json_report_has_the_contract_counts(self):
        result = run("validate_plan_v026.py", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        payload = json.loads(result.stdout)
        self.assertTrue(payload["ok"])
        self.assertEqual(payload["skipped_invariants"], [])
        stats = payload["stats"]
        self.assertEqual(stats["chunks"], 60)
        self.assertEqual(stats["districts"], 5)
        self.assertEqual(stats["edges"], 30)
        self.assertEqual(stats["pairs"], 7)
        self.assertEqual(stats["ports"], 20)
        self.assertEqual(stats["crossings"], 1)
        self.assertEqual(stats["dispositions"], {"excluded": 7, "public_open_space": 4, "retained": 5, "reworked": 44})

    def test_every_chunk_has_one_disposition_and_the_metamap_district(self):
        expected = {(c["coord"]["cx"], c["coord"]["cz"]): c["district"] for c in self.metamap["chunks"]}
        self.assertEqual(len(self.spines["chunks"]), 60)
        got = {(c["coord"][0], c["coord"][1]): c for c in self.spines["chunks"]}
        self.assertEqual(set(got), set(expected))
        for key, chunk in got.items():
            self.assertEqual(chunk["district"], expected[key], key)
            self.assertIn(chunk["disposition"], self.schema["enums"]["disposition"])
            self.assertGreaterEqual(len(chunk["reason"].strip()), 20)

    def test_ports_cover_every_neighbor_pair_with_two_pedestrian_routes(self):
        self.assertEqual(len(self.ports["pairs"]), 7)
        ports = {p["id"]: p for p in self.ports["ports"]}
        edges = {e["id"]: e for e in self.spines["edges"]}
        for pair in self.ports["pairs"]:
            self.assertEqual(len(pair["districts"]), 2)
            primary = ports[pair["primary_walk_port"]]
            alternate = ports[pair["alternate_walk_port"]]
            self.assertNotEqual(primary["edge_id"], alternate["edge_id"])
            for port in (primary, alternate):
                edge = edges[port["edge_id"]]
                self.assertIn("pedestrian", edge["traversal_mask"])
                self.assertIn(edge["mode"], ("walk", "stair", "ramp"))
                self.assertLessEqual(abs(port["pos"][0 if pair["border"]["axis"] == "x" else 2] - pair["border"]["value"]), 2.0)
            if pair["divided_by"]:
                self.assertIsNotNone(alternate)

    def test_x1_has_three_distinct_support_ids_and_explicit_links(self):
        crossing = self.spines["crossings"][0]
        ids = [s["support_id"] for s in crossing["supports"]]
        self.assertEqual(len(ids), 3)
        self.assertEqual(len(set(ids)), 3)
        self.assertTrue(crossing["no_implicit_turn"])
        self.assertGreaterEqual(len(crossing["level_links"]), 2)
        edges = {e["id"]: e for e in self.spines["edges"]}
        for link in crossing["level_links"]:
            self.assertIn(edges[link]["mode"], ("stair", "ramp"))
        self.assertEqual({s["level"] for s in crossing["supports"]}, {"ground", "arcade", "upper"})

    def test_as_built_defects_are_recorded_not_hidden(self):
        defects = self.spines["as_built"]["known_defects"]
        self.assertEqual(defects["ledger_rows"], 404)
        self.assertEqual(defects["ledger_unique_ids"], 403)
        self.assertEqual(defects["duplicate_ids"], [{"id": "exfil_mtr_emergency_exit", "rows": 2}])
        targets = {(r["from"], r["target"]) for r in defects["dangling_targets"]}
        self.assertIn(("v023/parked/028", "v024/slot/des_voeux_bay_0"), targets)
        self.assertIn(("city_sheung_wan_market", "v024/stop/sheung_wan_market_junction"), targets)
        self.assertEqual(defects["binding_status"], "blocked_until_prerequisites_repaired")
        self.assertEqual(defects["mission_wire"]["canonical"], "flat mission_id and mission_phase")
        self.assertTrue(defects["envelopes"]["hero_contained_in_city"])

    def test_binding_contract_is_w4_owned_and_not_stored_in_w0_data(self):
        contract = self.schema["binding_contract"]
        self.assertEqual(contract["owner"], "w4")
        self.assertIn("not stored", contract["canonical_table"])
        for field in ("anchor_id", "envelope", "surface_id", "local_offset_m", "facing_yaw_deg", "approach_route_id"):
            self.assertIn(field, contract["row_fields"])
        self.assertEqual(set(contract["envelope_values"]), {"hero", "city"})
        self.assertEqual(len(self.schema["migration_prerequisites"]["items"]), 4)

    def test_reference_review_blocks_the_third_party_plan(self):
        review = self.spines["reference_review"]
        self.assertEqual(review["state"], "mood_reference_only")
        self.assertEqual(review["provenance"], "blocked_third_party")
        self.assertFalse(review["authoritative_plan"])
        self.assertEqual(review["assigned_images"], [])
        self.assertEqual(review["mood_references"], ["target_look/city_plan.png", "target.tiff"])
        evidence = review["evidence"][0]
        self.assertEqual(evidence["filename"], "target_look/city_plan.png")
        self.assertEqual(evidence["sha256"], "f95c4e7e9c250d3090df66a874acf955461b0f19cf981312a4da9a34b02c9b57")
        self.assertEqual(evidence["provenance"], "blocked_third_party")
        self.assertFalse(evidence["authoritative_plan"])
        self.assertIn("third-party", evidence["visible_fact"].lower())
        self.assertIn("NIGHT CITY", evidence["visible_fact"].upper())
        for label in ("KABUKI", "WATSON", "WESTBROOK", "HEYWOOD", "JAPANTOWN"):
            self.assertIn(label, evidence["visible_fact"].upper())
        for field in ("visible_fact", "inference", "design_or_test"):
            self.assertGreaterEqual(len(evidence[field]), 15)
        self.assertIn("pos", evidence["camera_pose"])
        self.assertIn("pitch_rad", evidence["camera_pose"])
        meta = next(f for f in self.schema["reference_protocol"]["files"] if f["path"] == "target_look/city_plan.png")
        self.assertEqual(meta["provenance"], "blocked_third_party")
        self.assertFalse(meta["authoritative_plan"])
        self.assertEqual(meta["usage"], "mood_reference_only")
        self.assertNotIn("target_look/city_plan.png", self.schema["source_of_truth"])

    def test_every_bound_port_is_signed_by_both_districts(self):
        ports = self.ports["ports"]
        self.assertEqual(len(ports), 20)
        for port in ports:
            self.assertIn(port["status"], ("signed", "signed_with_caveat"), port["id"])
            expected = sorted({port["owner_district"], *port["affected_districts"]})
            self.assertEqual(sorted(port["signed_by"]), expected, port["id"])
            self.assertGreaterEqual(len(port["signed_at"]), 10, port["id"])
            self.assertIsNone(port.get("caveat"), port["id"])

    def test_every_bound_port_proves_both_crossing_directions(self):
        for port in self.ports["ports"]:
            test = port["crossing_test"]
            self.assertEqual(test["id"], port["crossing_test_id"], port["id"])
            self.assertEqual(test["verdict"], "pass", port["id"])
            pair = {port["owner_district"], *port["affected_districts"]}
            for name, suffix, reverse in (("owner_to_neighbour", "-A_TO_B", "neighbour_to_owner"),
                                          ("neighbour_to_owner", "-B_TO_A", "owner_to_neighbour")):
                direction = test[name]
                self.assertTrue(direction["pass"], (port["id"], name))
                self.assertTrue(direction["test_id"].endswith(suffix), (port["id"], name))
                self.assertEqual({direction["from_district"], direction["to_district"]}, pair, (port["id"], name))
                self.assertEqual({row["district"] for row in direction["evidence"]}, pair, (port["id"], name))
                self.assertEqual(direction["approach_pos"], test[reverse]["exit_pos"], (port["id"], name))
                self.assertEqual(direction["exit_pos"], test[reverse]["approach_pos"], (port["id"], name))
            self.assertEqual(set(test["directions"]), {"owner_to_neighbour", "neighbour_to_owner"})

    def test_signoff_splits_district_tests_from_w0_marches(self):
        sources = {}
        for port in self.ports["ports"]:
            sources[port["crossing_test"]["source"]] = sources.get(port["crossing_test"]["source"], 0) + 1
        self.assertEqual(sources, {"district_crossing_test": 10, "w0_frozen_edge_march": 10})
        self.assertEqual(self.ports["signoff"]["counts"],
                         {"bound": 20, "signed": 20, "signed_with_caveat": 0, "pending": 2, "rejected": 7})

    def test_staged_seams_stay_pending_and_do_not_join_the_bound_set(self):
        bound = {port["id"] for port in self.ports["ports"]}
        self.assertEqual(len(bound), 20)
        pending = self.ports["pending_ports"]
        self.assertEqual({row["id"] for row in pending},
                         {"hk026:pending:admiralty-wan-chai:upper", "hk026:pending:wan-chai-mid-levels:road-east"})
        for row in pending:
            self.assertEqual(row["status"], "pending", row["id"])
            self.assertIs(row["bound"], False, row["id"])
            self.assertIsNone(row["signed_by"], row["id"])
            self.assertIsNone(row["signed_at"], row["id"])
            self.assertNotIn(row["promotes_to"], bound, row["id"])

    def test_no_reference_or_binary_content_is_embedded(self):
        for path in PLAN.iterdir():
            if not path.is_file():
                continue
            self.assertIn(path.suffix, (".json",), path.name)
            self.assertNotIn(path.suffix, (".png", ".tiff", ".jpg"))
        for path in PLAN.glob("*.json"):
            text = path.read_text(encoding="utf-8")
            self.assertNotIn("data:image", text)
            self.assertNotIn("iVBORw0KGgo", text)

    def test_schema_invariant_ids_have_implementations(self):
        source = (TOOLS / "validate_plan_v026.py").read_text(encoding="utf-8")
        implemented = set(re.findall(r"INV-\d{3}", source))
        declared = {row["id"] for row in self.schema["invariants"]}
        self.assertEqual(declared - implemented, set(), f"unimplemented invariants: {declared - implemented}")


class MutatedDocumentTests(unittest.TestCase):
    def setUp(self):
        self.temp = Path(tempfile.mkdtemp(prefix="plan-v026-test-"))
        copy_plan(self.temp)
        self.spines = load(self.temp / "spines.json")
        self.ports = load(self.temp / "ports.json")
        self.schema = load(self.temp / "schema.json")

    def tearDown(self):
        shutil.rmtree(self.temp, ignore_errors=True)

    def write(self):
        for name, doc in (("spines.json", self.spines), ("ports.json", self.ports), ("schema.json", self.schema)):
            (self.temp / name).write_text(json.dumps(doc, indent=2), encoding="utf-8")

    def assert_fails(self, invariant):
        self.write()
        result = run("validate_plan_v026.py", "--plan-dir", str(self.temp), "--json")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        payload = json.loads(result.stdout)
        self.assertFalse(payload["ok"])
        self.assertIn(invariant, {row["invariant"] for row in payload["errors"]}, payload["errors"])

    def test_missing_chunk_disposition_fails(self):
        self.spines["chunks"].pop()
        self.assert_fails("INV-006")

    def test_duplicate_id_fails(self):
        self.spines["edges"][1]["id"] = self.spines["edges"][0]["id"]
        self.assert_fails("INV-003")

    def test_port_yaw_mismatch_fails(self):
        self.ports["ports"][0]["yaw_deg"] += 30.0
        self.assert_fails("INV-019")

    def test_removed_level_links_fail_x1(self):
        self.spines["crossings"][0]["level_links"] = []
        self.assert_fails("INV-015")

    def test_stale_as_built_digest_fails(self):
        self.spines["as_built"]["sources"][0]["sha256"] = "0" * 64
        self.assert_fails("INV-021")

    def test_stale_ledger_defect_list_fails(self):
        self.spines["as_built"]["known_defects"]["duplicate_ids"] = []
        self.assert_fails("INV-027")

    def test_mood_reference_without_evidence_fails(self):
        self.spines["reference_review"]["evidence"] = []
        self.assert_fails("INV-022")

    def test_third_party_reference_cannot_claim_authority(self):
        self.spines["reference_review"]["authoritative_plan"] = True
        self.assert_fails("INV-022")

    def test_binding_contract_owner_drift_fails(self):
        self.schema["binding_contract"]["owner"] = "w0"
        self.assert_fails("INV-028")

    def test_retired_record_without_replacement_fails(self):
        self.spines["retired"].append({"id": "hk026:edge:old", "reason": "test retirement"})
        self.assert_fails("INV-023")

    def test_unsigned_port_fails(self):
        port = self.ports["ports"][0]
        port["status"] = "proposed"
        port["signed_by"] = None
        port["signed_at"] = None
        self.assert_fails("INV-030")

    def test_one_sided_signed_by_fails(self):
        port = self.ports["ports"][0]
        port["signed_by"] = [port["owner_district"]]
        self.assert_fails("INV-030")

    def test_caveat_without_text_fails(self):
        port = self.ports["ports"][0]
        port["status"] = "signed_with_caveat"
        port.pop("caveat", None)
        self.assert_fails("INV-030")

    def test_one_sided_crossing_test_fails(self):
        self.ports["ports"][0]["crossing_test"].pop("neighbour_to_owner")
        self.assert_fails("INV-031")

    def test_crossing_test_must_be_the_reverse_march(self):
        self.ports["ports"][0]["crossing_test"]["neighbour_to_owner"]["approach_pos"] = [0.0, 0.0, 0.0]
        self.assert_fails("INV-031")

    def test_promoted_staged_seam_fails(self):
        self.ports["pending_ports"][0]["status"] = "signed"
        self.ports["pending_ports"][0]["bound"] = True
        self.assert_fails("INV-032")


class DistrictEvidenceTests(unittest.TestCase):
    """A signature is only valid when it resolves to the district submissions."""

    def setUp(self):
        self.temp = Path(tempfile.mkdtemp(prefix="plan-v026-evidence-"))
        copy_plan_with_districts(self.temp)
        self.ports = load(self.temp / "ports.json")

    def tearDown(self):
        shutil.rmtree(self.temp, ignore_errors=True)

    def test_signatures_resolve_against_the_district_submissions(self):
        result = run("validate_plan_v026.py", "--plan-dir", str(self.temp), "--json")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue(json.loads(result.stdout)["ok"])

    def test_missing_evidence_file_fails(self):
        row = self.ports["ports"][0]["crossing_test"]["owner_to_neighbour"]["evidence"][0]
        row["path"] = "districts/missing/district.json"
        (self.temp / "ports.json").write_text(json.dumps(self.ports, indent=2), encoding="utf-8")
        result = run("validate_plan_v026.py", "--plan-dir", str(self.temp), "--json")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("INV-031", {row["invariant"] for row in json.loads(result.stdout)["errors"]})

    def test_district_attested_position_drift_fails(self):
        row = self.ports["ports"][0]["crossing_test"]["owner_to_neighbour"]["evidence"][0]
        target = self.temp / row["path"]
        district_doc = load(target)
        for border in district_doc["border_ports"]:
            if border["port"] == self.ports["ports"][0]["id"]:
                border["pos"] = [border["pos"][0] + 3.0, border["pos"][1], border["pos"][2]]
        target.write_text(json.dumps(district_doc, indent=2), encoding="utf-8")
        result = run("validate_plan_v026.py", "--plan-dir", str(self.temp), "--json")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("INV-031", {row["invariant"] for row in json.loads(result.stdout)["errors"]})


class ExporterTests(unittest.TestCase):
    def test_fixture_passes_with_declared_relaxations(self):
        result = run("validate_plan_v026.py", "--fixture", str(FIXTURE), "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        payload = json.loads(result.stdout)
        self.assertTrue(payload["ok"])
        self.assertEqual(set(payload["skipped_invariants"]),
                         set(load(PLAN / "schema.json")["fixture_contract"]["relaxed_invariants"]))

    def test_export_is_byte_deterministic(self):
        a = Path(tempfile.mkdtemp(prefix="plan-svg-a-"))
        b = Path(tempfile.mkdtemp(prefix="plan-svg-b-"))
        try:
            self.assertEqual(run("export_plan_v026_svg.py", "--out-dir", str(a)).returncode, 0)
            self.assertEqual(run("export_plan_v026_svg.py", "--out-dir", str(b)).returncode, 0)
            files_a = sorted(str(p.relative_to(a)) for p in a.rglob("*") if p.is_file())
            files_b = sorted(str(p.relative_to(b)) for p in b.rglob("*") if p.is_file())
            self.assertEqual(files_a, files_b)
            for rel in files_a:
                self.assertEqual((a / rel).read_bytes(), (b / rel).read_bytes(), rel)
        finally:
            shutil.rmtree(a, ignore_errors=True)
            shutil.rmtree(b, ignore_errors=True)

    def test_committed_vectors_are_current(self):
        result = run("export_plan_v026_svg.py", "--check")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("byte-identical", result.stdout)

    def test_svg_layers_ids_insets_profiles_and_section(self):
        root = ET.parse(VECTORS / "city-plan.svg").getroot()
        groups = {g.get("id") for g in root.iter() if g.tag.endswith("g")}
        for name in ("grid", "districts", "open-spaces", "exclusions", "parcels", "as-built",
                     "structures", "roads", "trams", "walks", "portals", "labels", "legend"):
            self.assertIn(name, groups)
        ids = {node.get("data-id") for node in root.iter() if node.get("data-id")}
        for edge in ("hk026:edge:R1", "hk026:edge:R2", "hk026:edge:U1", "hk026:edge:P1"):
            self.assertIn(edge, ids)
        self.assertIn("hk026:edge:R4", ids)
        for wire in ("sheung_wan", "central", "admiralty", "wan_chai", "mid_levels"):
            self.assertTrue((VECTORS / "districts" / f"{wire}.svg").exists(), wire)
        for rel in ("profiles/r4-west-ascent.svg", "profiles/r5-east-ascent.svg", "sections/x1.svg", "before-after.svg"):
            self.assertTrue((VECTORS / rel).exists(), rel)
        section = ET.parse(VECTORS / "sections/x1.svg").getroot()
        section_attrs = {value for node in section.iter() for value in node.attrib.values()}
        section_text = "".join(section.itertext())
        self.assertIn("hk026:edge:U1", section_attrs)
        self.assertIn("hk026:edge:P1", section_attrs)
        self.assertIn("6.35", section_text)
        self.assertIn("5.80", section_text)
        index = load(VECTORS / "index.json")
        self.assertEqual(len(index["outputs"]), 10)
        self.assertEqual(len(index["sources"]), 4)


class ToolingReconciliationTests(unittest.TestCase):
    """The tooling branch must audit the authoritative documents, not fork them."""

    def test_build_audit_matches_the_pinned_as_built_rows(self):
        proc = run("build_plan_v026.py", "--check")
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)

    def test_build_audit_reports_as_built_drift(self):
        with tempfile.TemporaryDirectory() as tmp:
            copy_plan(Path(tmp))
            target = Path(tmp) / "spines.json"
            doc = load(target)
            doc["as_built"]["sources"][0]["counts"]["lanes"] += 1
            target.write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
            proc = run("build_plan_v026.py", "--plan-dir", tmp, "--check")
            self.assertEqual(proc.returncode, 1, proc.stdout + proc.stderr)
            self.assertIn("DRIFT", proc.stdout)
            self.assertIn("lanes", proc.stdout)

    def test_build_emit_is_a_projection_with_fresh_digests(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "as_built.json"
            proc = run("build_plan_v026.py", "--emit", str(out))
            self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
            projection = load(out)
            self.assertEqual(projection["doc"], "as_built_projection")
            self.assertIs(projection["authoritative"], False)
            self.assertTrue(projection["derived_from"].endswith("spines.json#as_built"))
            self.assertEqual(len(projection["sources"]), 4)

    def test_d2_reference_is_the_repo_root_target_tiff(self):
        schema = load(PLAN / "schema.json")
        spines = load(PLAN / "spines.json")
        files = {row["path"]: row for row in schema["reference_protocol"]["files"]}
        self.assertIn("target.tiff", files)
        self.assertEqual(files["target.tiff"]["provenance"], "blocked_third_party")
        self.assertIs(files["target.tiff"]["authoritative_plan"], False)
        self.assertEqual(files["target.tiff"]["pixels"], [1920, 1080])
        reconciliation = schema["reference_protocol"]["path_reconciliation"]
        self.assertEqual(reconciliation["resolved_path"], "target.tiff")
        self.assertIn("target_look/target.tiff", reconciliation["absent_paths"])
        assignments = [row for row in spines["reference_review"]["district_assignments"]
                       if row["district"] == "central"]
        self.assertTrue(any(row["file"] == "target.tiff" for row in assignments))
        self.assertNotIn("target_look/target.tiff", files)
        self.assertNotIn("target_look/target.tiff", schema["reference_protocol"]["mood_references"])
        self.assertNotIn("target_look/target.tiff", spines["reference_review"]["mood_references"])
        self.assertFalse((ROOT / "target_look" / "target.tiff").exists())

    def test_export_entry_point_checks_the_committed_vectors(self):
        proc = run("export_plan_v026.py", "--check")
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIn("byte-identical", proc.stdout)


if __name__ == "__main__":
    unittest.main()
