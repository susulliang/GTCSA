use std::path::PathBuf;

/// The five accepted districts, in D1-D5 order.
pub const DISTRICTS: [&'static str; 5] = [
    "sheung_wan",
    "central",
    "admiralty",
    "wan_chai",
    "mid_levels",
];

/// One switch per district; the release surface always permits all five.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DistrictSelector {
    rejected: Vec<&'static str>,
}

impl DistrictSelector {
    /// All five districts enabled. This is the only constructor a release
    /// binary can reach: the masking path is `cfg(test)`-only.
    pub fn all_enabled() -> Self {
        Self::default()
    }

    /// Rejects exactly one district. Test-only: no shipped flag or
    /// environment variable can call this.
    #[cfg(test)]
    pub fn reject(district: &str) -> Result<Self, String> {
        Self::all_enabled().set(district, false)
    }

    /// Sets one district on or off, refusing to disable every district.
    /// Test-only, like [`Self::reject`].
    #[cfg(test)]
    pub fn set(mut self, district: &str, enabled: bool) -> Result<Self, String> {
        let Some(canonical) = DISTRICTS.iter().copied().find(|id| *id == district) else {
            return Err(format!(
                "'{district}' is not one of {}",
                DISTRICTS.join(", ")
            ));
        };
        self.rejected.retain(|id| *id != canonical);
        if !enabled {
            self.rejected.push(canonical);
        }
        if self.rejected.len() == DISTRICTS.len() {
            return Err("the owner selector cannot reject all five districts".into());
        }
        Ok(self)
    }

    /// True when the district's detail and routes may be consumed.
    pub fn permits(&self, district: &str) -> bool {
        !self.rejected.iter().any(|id| *id == district)
    }

    /// Rejected districts, D1-D5 order.
    pub fn rejected(&self) -> impl Iterator<Item = &'static str> + '_ {
        DISTRICTS
            .iter()
            .copied()
            .filter(|district| !self.permits(district))
    }

    /// One-line startup/HUD summary.
    pub fn summary(&self) -> String {
        format!(
            "owner selector: {}/{} districts on (off: {})",
            DISTRICTS.len() - self.rejected.len(),
            DISTRICTS.len(),
            {
                let off: Vec<&str> = self.rejected().collect();
                if off.is_empty() {
                    "none".to_string()
                } else {
                    off.join(", ")
                }
            }
        )
    }
}

/// Map documents the packaged executable resolved through `assets/`.
#[derive(Clone, Debug)]
pub struct PackagedMapInputs {
    pub metamap: PathBuf,
    pub lots: PathBuf,
    pub fixture: PathBuf,
    pub digest: String,
    pub chunks: usize,
    pub parcels: usize,
    pub entrances: usize,
    pub chunks_match: bool,
    pub parcels_match: bool,
    pub entrances_match: bool,
}

/// Resolves the three map inputs next to the packaged executable and proves
/// the shipped fixture is the compiled one.
///
/// Every path goes through [`crate::runtime_paths`]; no source-tree path and
/// no private reference art is read. A missing input or a digest mismatch is
/// an error, never a silent fallback.
pub fn preflight_map_inputs() -> Result<PackagedMapInputs, String> {
    preflight_map_inputs_at(crate::runtime_paths::RuntimePaths::global())
}

/// Preflight against an explicit resolver (the packaged-run test builds a
/// throwaway `dist/` and drives this without touching the dev tree).
pub fn preflight_map_inputs_at(
    paths: &crate::runtime_paths::RuntimePaths,
) -> Result<PackagedMapInputs, String> {
    use crate::city_chunks::district_plan;

    let mut missing = Vec::new();
    let mut resolve = |relative: &str| {
        paths.resolve(relative).unwrap_or_else(|| {
            missing.push(relative.to_string());
            paths.root().join(relative)
        })
    };
    let metamap = resolve("assets/maps/hk_downtown/metamap.json");
    let lots = resolve("assets/maps/hk_downtown/building_lots.json");
    let fixture = resolve("assets/maps/hk_downtown/v024_world_fixture.json");
    if !missing.is_empty() {
        return Err(format!(
            "packaged map inputs missing under {}: {}",
            paths.root().display(),
            missing.join(", ")
        ));
    }

    let text =
        std::fs::read_to_string(&fixture).map_err(|err| format!("{}: {err}", fixture.display()))?;
    let document: serde_json::Value = serde_json::from_str(&text)
        .map_err(|err| format!("{}: not JSON: {err}", fixture.display()))?;
    let digest = document
        .get("digest")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("{}: no compiled digest", fixture.display()))?
        .to_string();
    let compiled = district_plan::compile();
    if digest != compiled.digest() {
        return Err(format!(
            "{}: digest {digest} is not the compiled {}",
            fixture.display(),
            compiled.digest()
        ));
    }
    let districts = document
        .get("districts")
        .ok_or_else(|| format!("{}: no districts block", fixture.display()))?;
    let count = |key: &str| {
        districts
            .get(key)
            .and_then(serde_json::Value::as_array)
            .map_or(0, Vec::len)
    };
    let chunks = count("chunks");
    let parcels = count("parcels");
    let entrances = count("entrances");
    Ok(PackagedMapInputs {
        metamap,
        lots,
        fixture,
        digest,
        chunks,
        parcels,
        entrances,
        chunks_match: chunks == compiled.districts.chunks.len(),
        parcels_match: parcels == compiled.districts.parcels.len(),
        entrances_match: entrances == compiled.districts.entrances.len(),
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_switch_per_district_keeps_the_other_four_on() {
        // Release path: `all_enabled` is the only reachable constructor and
        // permits every district.
        let shipped = DistrictSelector::all_enabled();
        assert_eq!(shipped.rejected().count(), 0);
        assert!(shipped.summary().contains("5/5"));
        for district in DISTRICTS {
            assert!(shipped.permits(district), "{district} ships enabled");
        }

        // Internal capability retained for tests (`cfg(test)` only), used
        // here to prove the four-district rehearsal.
        let rejected = DistrictSelector::reject("sheung_wan").expect("internal switch");
        assert_eq!(rejected.rejected().collect::<Vec<_>>(), vec!["sheung_wan"]);
        for district in ["central", "admiralty", "wan_chai", "mid_levels"] {
            assert!(rejected.permits(district), "{district} stays on");
        }
        assert!(!rejected.permits("sheung_wan"));
        assert!(rejected.summary().contains("4/5"));

        assert!(DistrictSelector::all_enabled().set("d1", false).is_err());
        let mut all_off = DistrictSelector::all_enabled();
        for district in DISTRICTS {
            match all_off.set(district, false) {
                Ok(next) => all_off = next,
                Err(err) => {
                    assert!(err.contains("all five"), "{err}");
                    return;
                }
            }
        }
        panic!("rejecting every district must be refused");
    }

    #[test]
    fn host_consumers_share_one_compiled_id_set() {
        use crate::city_chunks::district_plan;
        use crate::editor::compiled_saved_id;

        let compiled = district_plan::compile();
        let selector = DistrictSelector::all_enabled();
        let (_, index) = crate::minimap_data::build_compiled_minimap(
            &selector,
            crate::city_chunks::active_metamap(),
            &[],
        )
        .expect("compiled minimap");
        assert_eq!(index.chunk_ids.len(), compiled.districts.chunks.len());

        let metamap = crate::runtime_paths::asset_path("assets/maps/hk_downtown/metamap.json");
        let lots = crate::runtime_paths::asset_path("assets/maps/hk_downtown/building_lots.json");
        let world = crate::editor::world::EditorWorld::load_from_paths(&metamap, &lots, &[])
            .expect("editor world");
        assert_eq!(world.districts, compiled.districts.accepted);
        let resolved = world
            .all_entities()
            .filter(|entity| entity.kind == crate::editor::EntityKind::Building)
            .filter(|entity| {
                compiled_saved_id(&entity.id)
                    .and_then(|id| compiled.ledger_row(&id).map(|_| ()))
                    .is_some()
            })
            .count();
        assert!(
            resolved >= 200,
            "editor lot ids resolve through the compiled ledger: {resolved}"
        );
        assert!(
            world.retired_slots >= 1,
            "the retired bay is skipped, not moved"
        );

        let inputs = preflight_map_inputs().expect("packaged preflight");
        assert_eq!(inputs.chunks, compiled.districts.chunks.len());
        assert_eq!(inputs.parcels, compiled.districts.parcels.len());
        assert_eq!(inputs.entrances, compiled.districts.entrances.len());
        assert_eq!(
            crate::minimap_data::COMPILED_MARKER_IDS.len(),
            index.marker_ids.len(),
            "the minimap resolves every ledger marker id"
        );
    }

    #[test]
    fn packaged_dist_resolves_the_compiled_fixture_without_the_dev_tree() {
        let dist = std::env::temp_dir().join(format!(
            "gtcsa_w4_manifest_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let maps = dist.join("assets/maps/hk_downtown");
        std::fs::create_dir_all(&maps).expect("dist map dir");
        std::fs::write(dist.join("GTCSA"), b"placeholder").expect("dist exe");
        let source = crate::runtime_paths::dev_root().join("assets/maps/hk_downtown");
        for name in [
            "metamap.json",
            "building_lots.json",
            "v024_world_fixture.json",
        ] {
            std::fs::copy(source.join(name), maps.join(name)).expect("copy map input");
        }
        let paths = crate::runtime_paths::RuntimePaths::discover(Some(dist.clone()), None);
        let inputs = preflight_map_inputs_at(&paths).expect("packaged preflight");
        let canonical = std::fs::canonicalize(&dist).expect("canonical dist");
        assert!(inputs.fixture.starts_with(&canonical));
        assert!(inputs.metamap.starts_with(&canonical));
        assert!(inputs.lots.starts_with(&canonical));
        assert_eq!(
            inputs.digest,
            crate::city_chunks::district_plan::compile().digest()
        );
        assert!(inputs.chunks_match && inputs.parcels_match && inputs.entrances_match);
        assert_eq!(
            (inputs.chunks, inputs.parcels, inputs.entrances),
            (60, 39, 81)
        );

        // A packaged tree without the fixture fails; nothing falls back to
        // the source tree.
        std::fs::remove_file(maps.join("v024_world_fixture.json")).expect("remove fixture");
        let err = preflight_map_inputs_at(&paths).expect_err("missing fixture is fatal");
        assert!(err.contains("v024_world_fixture.json"), "{err}");
        let _ = std::fs::remove_dir_all(&dist);
    }
}
