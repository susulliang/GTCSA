#!/usr/bin/env python3
"""City profile registry shared by the GTCSA content pipeline.

The pipeline used to be Hong Kong only: ``tools/build_hk_metamap.py`` and
``tools/build_hk_chunks.py`` hard-coded ``assets/maps/hk_downtown`` in their
path constants.  This module turns "which city" into one explicit profile row so
a second map (Chongqing CBD) can live beside HK without touching HK data:

* :data:`HK` resolves to exactly the committed HK paths and constants the two
  generators already used, so the HK output stays byte-identical.
* :data:`CHONGQING` resolves to ``map_sources/chongqing/plan`` — the authored
  plan tree, its normalized geo import and its compiled lot document.  No HK
  asset, test or fixture is read, written or moved by that profile.

Profiles deliberately carry no geometry: bounds, districts and chunk grids are
read from the city's own plan documents (``schema.json`` / ``districts.json``)
by :mod:`build_city_plan`.

Usage
-----
    python3 tools/build_city_plan.py --city chongqing
    python3 tools/build_city_plan.py --city chongqing --check
    python3 tools/validate_city_plan.py --city chongqing
"""

from __future__ import annotations

import argparse
import json
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


@dataclass(frozen=True)
class CityProfile:
    """One selectable city: where its inputs live and whether it ships."""

    #: Stable CLI id (``--city <id>``).
    id: str
    label: str
    #: Map id published in the document headers (``hk_downtown``, ...).
    map_id: str
    #: Streaming chunk edge length in metres.
    chunk_size_m: float
    #: Authored plan directory this city's documents live under.
    plan_dir: Path
    #: Committed runtime metamap, or ``None`` while the city is source-only.
    metamap: Path | None
    #: Committed runtime building-lot document, or ``None`` while source-only.
    building_lots: Path | None
    #: Rust file that owns the envelope constants, when the city has one.
    geography_rs: Path | None
    #: District wire ids in authoring order.
    districts: tuple[str, ...]
    #: True when the documents live under ``assets/`` and the build embeds them.
    runtime_assets: bool

    def relative(self, path: Path) -> str:
        return str(path.relative_to(ROOT))


HK = CityProfile(
    id="hk",
    label="Hong Kong downtown",
    map_id="hk_downtown",
    chunk_size_m=128.0,
    plan_dir=ROOT / "assets" / "maps" / "hk_downtown" / "plan_v0217",
    metamap=ROOT / "assets" / "maps" / "hk_downtown" / "metamap.json",
    building_lots=ROOT / "assets" / "maps" / "hk_downtown" / "building_lots.json",
    geography_rs=ROOT / "crates" / "GTCSA" / "src" / "city_chunks" / "geography.rs",
    districts=("sheung_wan", "central", "admiralty", "wan_chai", "mid_levels"),
    runtime_assets=True,
)

CHONGQING = CityProfile(
    id="chongqing",
    label="Chongqing walled old city",
    map_id="chongqing_cbd",
    chunk_size_m=128.0,
    plan_dir=ROOT / "map_sources" / "chongqing" / "plan",
    metamap=None,
    building_lots=None,
    geography_rs=None,
    districts=(
        "jiefangbei",
        "hongyadong",
        "jialing_riverside",
        "chaotianmen",
        "dongshuimen",
        "taipingmen",
        "nanjimen",
        "tongyuanmen",
        "linjiangmen",
    ),
    runtime_assets=False,
)

PROFILES: dict[str, CityProfile] = {profile.id: profile for profile in (HK, CHONGQING)}


def profile(city_id: str) -> CityProfile:
    """Profile for ``city_id``; raises ``SystemExit`` with the legal ids."""
    try:
        return PROFILES[city_id]
    except KeyError:
        raise SystemExit(
            f"unknown city {city_id!r}; choose one of {sorted(PROFILES)}"
        ) from None


def city_ids() -> tuple[str, ...]:
    return tuple(sorted(PROFILES))


def add_city_argument(parser: argparse.ArgumentParser, default: str = "chongqing") -> None:
    """Registers the shared ``--city`` selector on a tool's parser."""
    parser.add_argument(
        "--city",
        default=default,
        choices=city_ids(),
        help="city profile to build/validate (default: %(default)s)",
    )


def load_json(path: Path):
    with open(path, "r", encoding="utf-8") as handle:
        return json.load(handle)


def write_json(path: Path, document) -> None:
    """Writes a document the same way the HK generators do (indent 1, UTF-8)."""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(document, indent=1) + "\n", encoding="utf-8")


def rust_archetype_ids(archetypes_rs: Path) -> list[str]:
    """Archetype ids parsed from ``Archetype::id`` (the Rust contract).

    The plan documents may only name archetypes the Rust generator accepts, so
    the validators read the ids from ``archetypes.rs`` instead of restating them.
    """
    return _id_arms(archetypes_rs, "Archetype")


def rust_content_kind_ids(archetypes_rs: Path) -> list[str]:
    """Content-kind ids parsed from ``ContentKind::id``."""
    return _id_arms(archetypes_rs, "ContentKind")


def rust_struct_fields(rust_file: Path, struct_name: str) -> list[str]:
    """``pub <name>: <type>`` field names of one Rust struct, in source order."""
    block = _slice(rust_file.read_text(encoding="utf-8"), f"pub struct {struct_name} {{", "\n}")
    fields = []
    for line in block.splitlines()[1:]:
        line = line.strip()
        if line.startswith("pub "):
            fields.append(line[4:].split(":", 1)[0].strip())
    return fields


def _id_arms(rust_file: Path, type_name: str) -> list[str]:
    """The quoted ids returned by ``impl <type_name> { ... fn id ... }``."""
    source = rust_file.read_text(encoding="utf-8")
    impl = _slice(source, f"impl {type_name} {{", "\n}")
    body = _slice(impl, "pub const fn id(self) -> &'static str", "\n    }")
    ids = []
    for line in body.splitlines():
        line = line.strip()
        if line.startswith("Self::") and '=> "' in line:
            ids.append(line.split('=> "', 1)[1].split('"', 1)[0])
    return ids


def _slice(text: str, header: str, closing: str) -> str:
    start = text.index(header)
    tail = text[start:]
    return tail[: tail.index(closing)]


ARCHETYPES_RS = ROOT / "crates" / "GTCSA" / "src" / "city_chunks" / "archetypes.rs"
