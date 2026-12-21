#!/usr/bin/env python3
"""Release-specific fixture tests for the v0.2.12 capture baseline (owner Q).

The capture runner is only reproducible if the pose document stays anchored to
committed data. These tests pin that contract without touching game code:

* every golden pose exists and fills one of the roles plan section 0 requires,
* poses stay inside the shipped slice and within 40 m of a committed lane
  control point, so a pose cannot silently drift off the inventoried street,
* resolutions/time-of-day/weather are restricted to the pinned values,
* control poses copy a golden pose instead of carrying their own coordinates,
* the runner resolves the same pose set (``--list``) and rejects an unknown route.

Run with either:
    python3 -m unittest discover -s tools/tests -v
    python3 tools/tests/test_v0212_poses.py
"""

from __future__ import annotations

import json
import math
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools"
POSES = TOOLS / "v0212_poses.json"
RUNNER = TOOLS / "v0212_capture.sh"
METAMAP = ROOT / "assets" / "maps" / "chongqing_cbd" / "metamap.json"

# Slice envelope from crates/GTCSA/src/city_chunks/geography_cq.rs.
SLICE_X_M = 768.0
SLICE_Z_M = 896.0
NEAREST_LANE_M = 40.0
PINNED_RESOLUTIONS = {("1280x720"), ("1920x1080")}
PINNED_WEATHER = {"clear", "snow", "rain"}
REQUIRED_ROLES = {
    "gold_route_start",
    "named_shopping_street",
    "same_level_junction",
    "sloping_side_street",
    "stacked_crossing",
}


def load_poses() -> dict:
    return json.loads(POSES.read_text(encoding="utf-8"))


def lane_points() -> list[tuple[float, float]]:
    meta = json.loads(METAMAP.read_text(encoding="utf-8"))
    return [
        (point[0], point[2])
        for lane in meta["lanes"]
        for point in lane["control_points"]
    ]


class PoseDocumentTests(unittest.TestCase):
    def setUp(self) -> None:
        self.doc = load_poses()
        self.route = self.doc["routes"]["cbd-gold"]

    def test_route_declares_the_plan_gold_route_roles(self) -> None:
        roles = {pose["role"] for pose in self.route["poses"]}
        self.assertEqual(roles, REQUIRED_ROLES)

    def test_pose_names_are_unique_across_poses_and_controls(self) -> None:
        names = [pose["name"] for pose in self.route["poses"]]
        names += [control["name"] for control in self.route["controls"]]
        self.assertEqual(len(names), len(set(names)))

    def test_every_pose_sits_inside_the_slice_near_a_committed_lane(self) -> None:
        points = lane_points()
        for pose in self.route["poses"]:
            x, y, z = pose["cam_pos"]
            self.assertGreaterEqual(x, 0.0, pose["name"])
            self.assertLessEqual(x, SLICE_X_M, pose["name"])
            self.assertGreaterEqual(z, 0.0, pose["name"])
            self.assertLessEqual(z, SLICE_Z_M, pose["name"])
            self.assertGreater(y, 0.0, pose["name"])
            self.assertLess(y, 200.0, pose["name"])
            nearest = min(math.hypot(x - px, z - pz) for px, pz in points)
            self.assertLessEqual(
                nearest,
                NEAREST_LANE_M,
                f"{pose['name']} is {nearest:.1f} m from the nearest lane control point",
            )

    def test_look_at_differs_from_cam_pos(self) -> None:
        for pose in self.route["poses"]:
            cam = pose["cam_pos"]
            look = pose["look_at"]
            distance = math.dist(cam, look)
            self.assertGreater(distance, 5.0, f"{pose['name']} has a degenerate view ray")

    def test_resolution_tod_and_weather_are_pinned(self) -> None:
        for pose in self.route["poses"] + self.route["controls"]:
            for resolution in pose.get("resolutions", ["1280x720", "1920x1080"]):
                self.assertIn(resolution, PINNED_RESOLUTIONS, pose["name"])
            self.assertIn(pose.get("weather", "clear"), PINNED_WEATHER, pose["name"])
            hour = pose.get("tod", 13.5)
            self.assertGreaterEqual(hour, 0.0, pose["name"])
            self.assertLess(hour, 24.0, pose["name"])

    def test_control_poses_copy_a_golden_pose(self) -> None:
        by_name = {pose["name"]: pose for pose in self.route["poses"]}
        for control in self.route["controls"]:
            self.assertIn(control["copies"], by_name, control["name"])
            self.assertNotIn("cam_pos", control)
            self.assertNotIn("look_at", control)
            self.assertEqual(control.get("resolutions"), ["1280x720"], control["name"])

    def test_every_pose_documents_its_evidence_note(self) -> None:
        for pose in self.route["poses"] + self.route["controls"]:
            note = pose.get("note", "")
            self.assertGreater(len(note), 40, f"{pose['name']} needs a note")


class RunnerTests(unittest.TestCase):
    def test_list_resolves_the_documented_pose_set(self) -> None:
        result = subprocess.run(
            [str(RUNNER), "--route", "cbd-gold", "--list"],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        listed = [
            line.split()[0]
            for line in result.stdout.splitlines()
            if line.startswith("  ")
        ]
        doc = load_poses()["routes"]["cbd-gold"]
        expected = [pose["name"] for pose in doc["poses"]]
        expected += [control["name"] for control in doc["controls"]]
        self.assertEqual(listed, expected)

    def test_unknown_route_fails_before_any_window_work(self) -> None:
        result = subprocess.run(
            [str(RUNNER), "--route", "not-a-route", "--list"],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 2)
        self.assertIn("unknown route", result.stderr)


if __name__ == "__main__":
    unittest.main()
