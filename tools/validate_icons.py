#!/usr/bin/env python3
"""Validate the committed GTCSA icon set and every packaging reference to it.

Standard-library only, so CI can run it on a bare runner:

    python3 tools/validate_icons.py

Checks:
  * the 1024x1024 RGBA master and the transparent-alpha PNG exports;
  * ``gtcsa.ico`` really carries 16/24/32/48/64/128/256 frames with the right
    payload encoding (DIB below 128 px, PNG at 128 px and above);
  * ``gtcsa.icns`` has the ``icns`` magic, a consistent byte length and the
    full 16-1024 px @1x/@2x family;
  * the freedesktop entry is well formed and points at ``Icon=gtcsa``;
  * the runtime window icon, the Windows resource, the release workflow and the
    README all reference files that exist.

Exit code 0 means every check passed.
"""

from __future__ import annotations

import re
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ICON_DIR = ROOT / "assets" / "icon"

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
PNG_SIZES = [16, 24, 32, 48, 64, 128, 256, 512]
ICO_SIZES = [16, 24, 32, 48, 64, 128, 256]
ICNS_SIZES = {
    b"icp4": 16,
    b"icp5": 32,
    b"icp6": 64,
    b"ic07": 128,
    b"ic08": 256,
    b"ic09": 512,
    b"ic10": 1024,
    b"ic11": 32,
    b"ic12": 64,
    b"ic13": 256,
    b"ic14": 512,
}

failures: list[str] = []
checks = 0


def ok(label: str, detail: str = "") -> None:
    global checks
    checks += 1
    suffix = f" ({detail})" if detail else ""
    print(f"  PASS {label}{suffix}")


def fail(label: str, detail: str) -> None:
    failures.append(f"{label}: {detail}")
    print(f"  FAIL {label}: {detail}")


def require(condition: bool, label: str, detail: str = "") -> bool:
    if condition:
        ok(label, detail)
    else:
        fail(label, detail or "condition not met")
    return condition


# --------------------------------------------------------------------------- PNG


def png_header(data: bytes) -> tuple[int, int, int, int]:
    """Returns (width, height, bit_depth, colour_type) from the IHDR chunk."""
    if data[:8] != PNG_SIGNATURE:
        raise ValueError("not a PNG (bad signature)")
    if data[12:16] != b"IHDR":
        raise ValueError("first chunk is not IHDR")
    width, height, depth, colour = struct.unpack(">IIBB", data[16:26])
    return width, height, depth, colour


def check_png(path: Path, expected: int, label: str) -> None:
    data = path.read_bytes()
    try:
        width, height, depth, colour = png_header(data)
    except (ValueError, struct.error) as err:
        fail(label, f"{path.relative_to(ROOT)}: {err}")
        return
    if not require(
        (width, height) == (expected, expected),
        label,
        f"{width}x{height}",
    ):
        return
    # colour type 6 = truecolour with alpha, 4 = greyscale with alpha.
    require(colour in (4, 6), f"{label} alpha channel", f"colour type {colour}")
    require(depth == 8, f"{label} bit depth", str(depth))


def check_master() -> None:
    print("master artwork")
    path = ICON_DIR / "game-icon.png"
    if not require(path.exists(), "assets/icon/game-icon.png exists"):
        return
    data = path.read_bytes()
    width, height, depth, colour = png_header(data)
    require((width, height) == (1024, 1024), "master is 1024x1024", f"{width}x{height}")
    require(colour == 6, "master is RGBA", f"colour type {colour}")
    require(depth == 8, "master is 8-bit", str(depth))


def check_pngs() -> None:
    print("Linux/portable PNG exports")
    for size in PNG_SIZES:
        path = ICON_DIR / "png" / f"icon-{size}.png"
        if not require(path.exists(), f"png/icon-{size}.png exists"):
            continue
        check_png(path, size, f"png/icon-{size}.png is {size}px")


# --------------------------------------------------------------------------- ICO


def check_ico() -> None:
    print("Windows icon")
    path = ICON_DIR / "gtcsa.ico"
    if not require(path.exists(), "assets/icon/gtcsa.ico exists"):
        return
    data = path.read_bytes()
    reserved, kind, count = struct.unpack("<HHH", data[:6])
    if not require(reserved == 0 and kind == 1, "ICO header", f"reserved={reserved} type={kind}"):
        return
    if not require(count == len(ICO_SIZES), "ICO frame count", f"{count} frames"):
        return

    seen: list[int] = []
    for index in range(count):
        base = 6 + 16 * index
        width, height, _colors, _res, planes, bits, length, offset = struct.unpack(
            "<BBBBHHII", data[base : base + 16]
        )
        size = width or 256
        seen.append(size)
        payload = data[offset : offset + length]
        if len(payload) != length:
            fail(f"ICO frame {size}px", "payload truncated")
            continue
        if planes != 1 or bits != 32:
            fail(f"ICO frame {size}px", f"planes={planes} bitcount={bits}")
            continue
        if size >= 128:
            try:
                dims = png_header(payload)[:2]
            except (ValueError, struct.error) as err:
                fail(f"ICO frame {size}px", f"expected PNG payload: {err}")
                continue
            require(dims == (size, size), f"ICO {size}px PNG frame", f"{dims[0]}x{dims[1]}")
        else:
            if payload[:4] != struct.pack("<I", 40):
                fail(f"ICO frame {size}px", "expected a 40-byte BITMAPINFOHEADER")
                continue
            bi_width, bi_height = struct.unpack("<ii", payload[4:12])
            bi_bits = struct.unpack("<H", payload[14:16])[0]
            require(
                (bi_width, bi_height, bi_bits) == (size, size * 2, 32),
                f"ICO {size}px DIB frame",
                f"{bi_width}x{bi_height} {bi_bits}bpp",
            )
    require(sorted(seen) == ICO_SIZES, "ICO sizes 16/24/32/48/64/128/256", str(sorted(seen)))


# -------------------------------------------------------------------------- ICNS


def check_icns() -> None:
    print("macOS icon")
    path = ICON_DIR / "gtcsa.icns"
    if not require(path.exists(), "assets/icon/gtcsa.icns exists"):
        return
    data = path.read_bytes()
    require(data[:4] == b"icns", "ICNS magic", data[:4].decode("latin-1"))
    declared = struct.unpack(">I", data[4:8])[0]
    if not require(declared == len(data), "ICNS byte length", f"{declared} == {len(data)}"):
        return

    found: dict[bytes, int] = {}
    offset = 8
    while offset + 8 <= len(data):
        code = data[offset : offset + 4]
        length = struct.unpack(">I", data[offset + 4 : offset + 8])[0]
        if length < 8 or offset + length > len(data):
            fail("ICNS chunk length", f"{code!r} declares {length} bytes at {offset}")
            return
        payload = data[offset + 8 : offset + length]
        if code in ICNS_SIZES:
            expected = ICNS_SIZES[code]
            try:
                dims = png_header(payload)[:2]
            except (ValueError, struct.error) as err:
                fail(f"ICNS {code.decode()}", f"expected PNG payload: {err}")
            else:
                require(
                    dims == (expected, expected),
                    f"ICNS {code.decode()} is {expected}px",
                    f"{dims[0]}x{dims[1]}",
                )
            found[code] = expected
        offset += length

    missing = sorted(set(ICNS_SIZES) - set(found))
    require(not missing, "ICNS covers 16-1024 px @1x/@2x", f"missing {missing}" if missing else "")
    require(max(found.values(), default=0) == 1024, "ICNS has a 1024px frame")


# ----------------------------------------------------------------- desktop entry


def check_desktop_entry() -> None:
    print("Linux desktop entry")
    path = ICON_DIR / "linux" / "gtcsa.desktop"
    if not require(path.exists(), "assets/icon/linux/gtcsa.desktop exists"):
        return
    text = path.read_text()
    require(text.startswith("[Desktop Entry]"), "desktop entry header")
    for key, expected in (
        ("Type", "Application"),
        ("Name", "GTCSA"),
        ("Exec", "GTCSA"),
        ("Icon", "gtcsa"),
    ):
        match = re.search(rf"^{key}=(.*)$", text, re.MULTILINE)
        value = match.group(1).strip() if match else None
        require(value == expected, f"desktop {key}={expected}", f"found {value!r}")
    categories = re.search(r"^Categories=(.*)$", text, re.MULTILINE)
    require(
        categories is not None and "Game" in categories.group(1),
        "desktop Categories includes Game",
    )


# --------------------------------------------------------------- source wiring


def check_sources() -> None:
    print("runtime + Windows resource wiring")
    icon_module = ROOT / "crates" / "GTCSA" / "src" / "icon_assets.rs"
    if require(icon_module.exists(), "crates/GTCSA/src/icon_assets.rs exists"):
        text = icon_module.read_text()
        match = re.search(r'include_bytes!\("([^"]+)"\)', text)
        if require(match is not None, "icon_assets.rs embeds a PNG via include_bytes!"):
            embedded = (icon_module.parent / match.group(1)).resolve()
            require(embedded.exists(), "embedded window icon exists", str(embedded.relative_to(ROOT)))
        require("Icon::from_rgba" in text, "icon_assets.rs builds winit Icon::from_rgba")
        require("fallback_icon" in text and text.count("fallback_icon()") >= 2,
                "icon_assets.rs falls back when decoding fails")

    main_rs = ROOT / "crates" / "GTCSA" / "src" / "main.rs"
    window_events_rs = ROOT / "crates" / "GTCSA" / "src" / "app" / "window_events.rs"
    if require(main_rs.exists(), "crates/GTCSA/src/main.rs exists"):
        text = main_rs.read_text()
        require("mod icon_assets;" in text, "main.rs declares the icon module")
        window_text = text + ("\n" + window_events_rs.read_text() if window_events_rs.exists() else "")
        require(".with_window_icon(crate::icon_assets::window_icon())" in window_text,
                "main.rs applies the window icon")

    build_rs = ROOT / "crates" / "GTCSA" / "build.rs"
    if require(build_rs.exists(), "crates/GTCSA/build.rs exists"):
        text = build_rs.read_text()
        require("assets/icon/gtcsa.ico" in text, "build.rs points at gtcsa.ico")
        require("set_icon" in text, "build.rs embeds the executable icon")
        for key in ("FileDescription", "ProductName", "ProductVersion", "FileVersion"):
            require(key in text, f"build.rs sets {key}")

    manifest = ROOT / "crates" / "GTCSA" / "Cargo.toml"
    if require(manifest.exists(), "crates/GTCSA/Cargo.toml exists"):
        text = manifest.read_text()
        require('winres = "0.1"' in text, "Cargo.toml has the winres build dependency")


def check_release_workflow() -> None:
    print("release workflow packaging")
    path = ROOT / ".github" / "workflows" / "release.yml"
    if not require(path.exists(), ".github/workflows/release.yml exists"):
        return
    text = path.read_text()
    expectations = [
        ("tools/validate_icons.py", "workflow runs the icon validation"),
        ("assets/icon/gtcsa.icns", "workflow packages the macOS .icns"),
        ("CFBundleIconFile", "macOS app bundle declares CFBundleIconFile"),
        ("GTCSA.app", "workflow builds a macOS .app bundle"),
        ("share/icons/hicolor", "workflow installs Linux hicolor icons"),
        ("gtcsa.desktop", "workflow packages the desktop entry"),
        ("assets/icon/gtcsa.ico", "Windows archive carries the .ico"),
    ]
    for needle, label in expectations:
        require(needle in text, label, needle)
    loop = re.search(r"for size in ([0-9 ]+); do", text)
    if require(loop is not None, "Linux hicolor install loops over sizes"):
        sizes = [int(value) for value in loop.group(1).split()]
        require(
            sizes == PNG_SIZES,
            f"Linux hicolor sizes {PNG_SIZES}",
            str(sizes),
        )
        require("icon-${size}.png" in text, "Linux step copies icon-<size>.png")


def check_readme() -> None:
    print("README")
    path = ROOT / "README.md"
    if not require(path.exists(), "README.md exists"):
        return
    text = path.read_text()
    require("docs/media/gtcsa-social-preview.png" in text, "README links the social preview")
    require("assets/icon/" in text, "README documents the icon assets")
    require("tools/gen_game_icon.py" in text, "README documents the icon generator")


def main() -> int:
    check_master()
    check_pngs()
    check_ico()
    check_icns()
    check_desktop_entry()
    check_sources()
    check_release_workflow()
    check_readme()

    print()
    if failures:
        print(f"{len(failures)} check(s) failed out of {checks + len(failures)}:")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print(f"All {checks} icon checks passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
