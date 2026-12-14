# Ported Maps Directory

All converted CS2 / CS:GO maps live under `assets/maps/<map_name>/`.

## Available Maps
- **`cenote`** (**Default Launch Map**, `assets/maps/cenote/cenote.glb`, ported from CS2 Steam Workshop ID `3854456555` / `maps/cenote.vmap_c` via `Source2Viewer-CLI` with `cenote_entities.txt` spawns/lights/bombsites):
  ```bash
  cargo run --release -p GTCSA
  ```
- **`de_dust2_night`** (`assets/maps/de_dust2_night/de_dust2_night.glb`, ported from Steam Workshop ID `419646474` / `de_dust2_night.bsp` with displacement terrain):
  ```bash
  cargo run --release -p GTCSA -- --map assets/maps/de_dust2_night/de_dust2_night.glb
  ```
- **`aim_course`** (`assets/maps/aim_course/aim_course.glb`, ported from Steam Workshop ID `330746573` / `aim_course.bsp`):
  ```bash
  cargo run --release -p GTCSA -- --map assets/maps/aim_course/aim_course.glb
  ```
- **`de_snow`** (built-in procedural snow compound with full voxel wall destruction & ceramic hallway):
  ```bash
  cargo run --release -p GTCSA -- --map de_snow
  ```

## Porting Additional Maps
Use `tools/port_cs2_map.sh` (uses `~/cli-macos-arm64/Source2Viewer-CLI` for Source 2 `.vpk` maps and `tools/bsp_to_glb.py` for legacy `.bsp` workshop downloads):
```bash
./tools/port_cs2_map.sh de_dust2 "steam:730/game/csgo/maps/de_dust2.vpk" "maps/de_dust2.vmap_c"
```
