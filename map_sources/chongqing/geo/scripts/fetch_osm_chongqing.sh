#!/usr/bin/env bash
# Fetch the OpenStreetMap extract for Chongqing municipality (ODbL 1.0).
#
# The province-sized extract (34 MB) is *not* committed: only the clipped AOI
# extract produced by scripts/extract_aoi.py is.  This script fills the local
# cache that extract_aoi.py reads.
#
#   GTCSA_MAP_CACHE   cache root (default: ${XDG_CACHE_HOME:-$HOME/.cache}/gtcsa/map_sources)
#   GTCSA_OSM_URL     override the extract URL
#
# The host mirror is configured through the environment only, never committed.
set -euo pipefail

CACHE_ROOT="${GTCSA_MAP_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/gtcsa/map_sources}"
URL="${GTCSA_OSM_URL:-https://download.openstreetmap.fr/extracts/asia/china/chongqing-latest.osm.pbf}"
OUT_DIR="$CACHE_ROOT/osm"
OUT="$OUT_DIR/chongqing-latest.osm.pbf"
MD5_URL="$URL.md5"

mkdir -p "$OUT_DIR"

echo "[fetch] source  $URL"
echo "[fetch] target  $OUT"
echo "[fetch] licence ODbL-1.0 / (c) OpenStreetMap contributors"

if [ -f "$OUT" ] && [ "${1:-}" != "--force" ]; then
  echo "[fetch] reusing cached extract ($(du -h "$OUT" | cut -f1)); pass --force to refetch"
else
  # Resume a partial download: the public mirrors are rate limited and a
  # dropped connection should not restart 34 MB.
  curl -fSL --retry 5 --retry-delay 3 --retry-all-errors -C - -o "$OUT" "$URL"
fi

# Verify against the publisher's md5 when the mirror exposes it.
if curl -fsSL -o "$OUT.md5" "$MD5_URL" 2>/dev/null; then
  EXPECTED="$(awk '{print $1}' "$OUT.md5")"
  ACTUAL="$(md5sum "$OUT" | awk '{print $1}')"
  if [ -n "$EXPECTED" ] && [ "$EXPECTED" != "$ACTUAL" ]; then
    echo "[fetch] md5 mismatch: expected $EXPECTED, got $ACTUAL" >&2
    exit 1
  fi
  echo "[fetch] md5 ok  $ACTUAL"
else
  echo "[fetch] no md5 published at $MD5_URL; recording sha256 only" >&2
  md5sum "$OUT" > "$OUT.md5" || true
fi

curl -fsSL -o "$OUT.state.txt" "${URL%.osm.pbf}.state.txt" 2>/dev/null || true

{
  echo "url=$URL"
  echo "md5=$(md5sum "$OUT" | awk '{print $1}')"
  echo "sha256=$(sha256sum "$OUT" | awk '{print $1}')"
  echo "bytes=$(stat -c %s "$OUT")"
  echo "fetched_utc=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "license=ODbL-1.0"
} > "$OUT.provenance.txt"

cat "$OUT.provenance.txt"
echo "[fetch] ok"
