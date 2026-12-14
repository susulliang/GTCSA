#!/usr/bin/env bash
set -euo pipefail

# Unified map porting tool for CS3:
# - Uses ~/cli-macos-arm64/Source2Viewer-CLI for CS2 Source 2 .vpk / .vmap_c archives
# - Automatically extracts & converts legacy Source 1 .bsp / workshop .bin zip maps via bsp_to_glb.py
#
# Usage:
#   ./tools/port_cs2_map.sh <map_name> <input_vpk_or_workshop_bin_or_bsp> [vmap_filter]
# Examples:
#   ./tools/port_cs2_map.sh de_dust2 "steam:730/game/csgo/maps/de_dust2.vpk" "maps/de_dust2.vmap_c"
#   ./tools/port_cs2_map.sh aim_course "/Users/susul/Library/Application Support/Steam/steamapps/workshop/content/730/330746573/39731539377829360_legacy.bin"

if [[ $# -lt 2 ]]; then
  echo "Usage: $0 <map_name> <input_vpk_or_bin_or_bsp> [vmap_filter]"
  exit 1
fi

MAP_NAME="$1"
INPUT="$2"
FILTER="${3:-maps/${MAP_NAME}.vmap_c}"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="${ROOT_DIR}/assets/maps/${MAP_NAME}"
S2V="${HOME}/cli-macos-arm64/Source2Viewer-CLI"

mkdir -p "${OUT_DIR}"

export_vpk() {
  local vpk_in="$1"
  local vmap_filter="$2"
  # 1. Unpack any custom vmat_c / vtex_c PBR materials bundled inside the VPK
  if "${S2V}" -i "${vpk_in}" -e "vtex_c,vmat_c" -l | grep -qE "\.(vtex_c|vmat_c)$"; then
    "${S2V}" -i "${vpk_in}" -e "vtex_c,vmat_c" -d -o "${OUT_DIR}" || true
  fi
  # 2. Export map geometry & any embedded PBR materials
  "${S2V}" -i "${vpk_in}" -f "${vmap_filter}" -o "${OUT_DIR}/${MAP_NAME}.glb" \
    --gltf_export_format glb --gltf_export_materials --gltf_textures_adapt --gltf_export_extras
  # 3. Export entities for spawns/bombsites/lights
  "${S2V}" -i "${vpk_in}" -f "maps/${MAP_NAME}/entities/default_ents.vents_c" -d \
    -o "${OUT_DIR}/${MAP_NAME}_entities.txt" >/dev/null 2>&1 || true
}

if [[ -d "${INPUT}" ]]; then
  DIR_VPK="$(find "${INPUT}" -maxdepth 1 -name "*_dir.vpk" | head -n 1 || true)"
  if [[ -n "${DIR_VPK}" ]]; then
    # Unpack addon root custom materials (if any) before extracting inner map VPK
    if "${S2V}" -i "${DIR_VPK}" -e "vtex_c,vmat_c" -l | grep -qE "\.(vtex_c|vmat_c)$"; then
      "${S2V}" -i "${DIR_VPK}" -e "vtex_c,vmat_c" -d -o "${OUT_DIR}" || true
    fi
    "${S2V}" -i "${DIR_VPK}" -f "maps/${MAP_NAME}.vpk" -o "${OUT_DIR}"
    export_vpk "${OUT_DIR}/maps/${MAP_NAME}.vpk" "${FILTER}"
  else
    echo "No *_dir.vpk found in directory ${INPUT}"
    exit 1
  fi
elif [[ "${INPUT}" == *.bsp ]]; then
  cp -f "${INPUT}" "${OUT_DIR}/${MAP_NAME}.bsp"
  python3 "${ROOT_DIR}/tools/bsp_to_glb.py" "${OUT_DIR}/${MAP_NAME}.bsp" "${OUT_DIR}/${MAP_NAME}.glb"
elif file "${INPUT}" | grep -qi "Zip archive"; then
  TMP_DIR="$(mktemp -d)"
  unzip -qo "${INPUT}" -d "${TMP_DIR}"
  VPK_FOUND="$(find "${TMP_DIR}" -name "*.vpk" | head -n 1 || true)"
  BSP_FOUND="$(find "${TMP_DIR}" -name "*.bsp" | head -n 1 || true)"
  if [[ -n "${VPK_FOUND}" ]]; then
    cp -f "${VPK_FOUND}" "${OUT_DIR}/${MAP_NAME}.vpk"
    export_vpk "${OUT_DIR}/${MAP_NAME}.vpk" "${FILTER}"
  elif [[ -n "${BSP_FOUND}" ]]; then
    cp -f "${BSP_FOUND}" "${OUT_DIR}/${MAP_NAME}.bsp"
    python3 "${ROOT_DIR}/tools/bsp_to_glb.py" "${OUT_DIR}/${MAP_NAME}.bsp" "${OUT_DIR}/${MAP_NAME}.glb"
  else
    echo "No .vpk or .bsp found inside ${INPUT}"
    rm -rf "${TMP_DIR}"
    exit 1
  fi
  rm -rf "${TMP_DIR}"
else
  export_vpk "${INPUT}" "${FILTER}"
fi

echo "Organized ported map in ${OUT_DIR}"
ls -lh "${OUT_DIR}"
