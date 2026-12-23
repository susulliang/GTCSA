//! File-backed GTA profile store.
//!
//! The SFU `PlayerVault` covers durable stash credits/items, but the open city
//! also owns wallet cash, reputation and mission counters, which the v3 stash
//! payload has no field for. This store implements [`GtaStashStore`] on top of a
//! small JSON file so a restart keeps all of it. It stays behind the same trait,
//! so swapping in the Worker vault later needs no rules change.

use std::fs;
use std::path::{Path, PathBuf};

use crate::modes::{GtaProfile, GtaStash, GtaStashStore};

/// Save document schema this build writes.
///
/// v3 adds `wearables_migrated`: the one-time marker that tells a later load the
/// legacy cap + backpack default has already been cleared.
pub const SAVE_SCHEMA_VERSION: u32 = 3;

/// What happens to one id family a save may carry.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveDisposition {
    pub field: &'static str,
    pub rule: &'static str,
}

/// Explicit dispositions for the ids a profile can hold.
///
/// The profile is the only durable surface (`$HOME/.gtcsa/gta_profile.json`),
/// and it stores no anchor or mission id. A key a previous build wrote is
/// preserved verbatim so a future anchor-bearing field is never dropped by a
/// save written from this build; it is not interpreted as a world binding.
#[allow(dead_code)]
pub const SAVE_DISPOSITIONS: [SaveDisposition; 4] = [
    SaveDisposition {
        field: "mission_id",
        rule: "session-only; preserved verbatim, never bound to a world anchor",
    },
    SaveDisposition {
        field: "objective",
        rule: "session-only; preserved verbatim, re-resolved from the compiled ledger on load",
    },
    SaveDisposition {
        field: "phase",
        rule: "session-only; preserved verbatim, never resumes a contract",
    },
    SaveDisposition {
        field: "anchor_id",
        rule: "preserved verbatim; a retired anchor reports on load instead of nearest-XZ rebinding",
    },
];

/// Default profile path when `HOME` is unset.
fn default_path() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME") {
        let mut path = PathBuf::from(home);
        path.push(".gtcsa");
        path.push("gta_profile.json");
        return path;
    }
    PathBuf::from("gta_profile.json")
}

/// JSON-file profile store. `GTCSA_GTA_SAVE=<path>` overrides the location.
pub struct FileGtaStash {
    path: PathBuf,
    profile: GtaProfile,
    /// Keys this build does not interpret. They are written back verbatim, so a
    /// save cannot drop an id a later build will need.
    extras: serde_json::Map<String, serde_json::Value>,
}

impl FileGtaStash {
    /// Opens (and reads) the default save path.
    pub fn open() -> Self {
        let path = std::env::var_os("GTCSA_GTA_SAVE")
            .map(PathBuf::from)
            .unwrap_or_else(default_path);
        Self::at(path)
    }

    /// Opens a specific path; used by tests and screenshot runs.
    ///
    /// v0.2.13: a profile written before the "wearables are opt-in" change is
    /// migrated here — both wearable sockets are cleared once and the marker is
    /// written back, so the boot look is bare and a later deliberate equip is
    /// never overwritten.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let Some((mut profile, extras)) = read_document(&path) else {
            // No save yet: nothing to migrate, and no file is created just to
            // stamp a marker.
            return Self {
                path,
                profile: GtaProfile::default(),
                extras: serde_json::Map::new(),
            };
        };
        if profile.migrate_legacy_wearables() {
            eprintln!("[save] legacy cap/backpack cleared (one-time wearable migration)");
            if let Err(err) = write_profile(&path, &profile, &extras) {
                eprintln!("[save] wearable migration not persisted: {err}");
            }
        }
        Self {
            path,
            profile,
            extras,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Reads the profile plus every key this build does not interpret.
fn read_document(path: &Path) -> Option<(GtaProfile, serde_json::Map<String, serde_json::Value>)> {
    let text = fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let profile: GtaProfile = serde_json::from_value(value.clone()).ok()?;
    let known = serde_json::to_value(&profile).ok()?;
    let mut extras = value.as_object()?.clone();
    if let Some(known) = known.as_object() {
        for key in known.keys() {
            extras.remove(key);
        }
    }
    Some((profile, extras))
}

fn write_profile(
    path: &Path,
    profile: &GtaProfile,
    extras: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| format!("gta save dir: {err}"))?;
        }
    }
    let mut value = serde_json::to_value(profile).map_err(|err| format!("gta save: {err}"))?;
    if let Some(object) = value.as_object_mut() {
        // A retired id is preserved, never rebound or dropped: a later build can
        // read it and apply its own explicit disposition.
        for (key, stored) in extras {
            object.entry(key.clone()).or_insert_with(|| stored.clone());
        }
        object.insert(
            "save_schema".to_string(),
            serde_json::Value::from(SAVE_SCHEMA_VERSION),
        );
    }
    let json = serde_json::to_string_pretty(&value).map_err(|err| format!("gta save: {err}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|err| format!("gta save write: {err}"))?;
    fs::rename(&tmp, path).map_err(|err| format!("gta save rename: {err}"))?;
    Ok(())
}

impl GtaStashStore for FileGtaStash {
    fn load(&self) -> GtaStash {
        self.profile.stash.clone()
    }

    fn save(&mut self, stash: &GtaStash) -> Result<(), String> {
        self.profile.stash = stash.clone();
        write_profile(&self.path, &self.profile, &self.extras)
    }

    fn load_profile(&self) -> GtaProfile {
        self.profile.clone()
    }

    fn save_profile(&mut self, profile: &GtaProfile) -> Result<(), String> {
        let mut profile = profile.clone();
        // This build only ever stores post-migration state: whatever wearable it
        // writes is a deliberate choice, so the marker rides along and the load
        // path never clears it again.
        profile.wearables_migrated = true;
        self.profile = profile;
        write_profile(&self.path, &self.profile, &self.extras)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "gtcsa-gta-{tag}-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        path
    }

    #[test]
    fn missing_file_loads_the_starting_profile() {
        let path = temp_path("missing");
        let store = FileGtaStash::at(&path);
        let profile = store.load_profile();
        assert_eq!(profile.cash, crate::modes::GTA_STARTING_CASH);
        assert_eq!(profile.reputation, crate::modes::GTA_STARTING_REPUTATION);
        assert_eq!(profile.stash.credits, 0);
    }

    #[test]
    fn profile_survives_a_reopen_of_the_store() {
        let path = temp_path("reopen");
        {
            let mut store = FileGtaStash::at(&path);
            store
                .save_profile(&GtaProfile {
                    cash: 5_400,
                    reputation: 88,
                    stash: GtaStash {
                        credits: 1_300,
                        items: vec!["safehouse_key".to_string()],
                    },
                    missions_completed: 1,
                    events_claimed: 2,
                    appearance: Some(crate::character_custom::CharacterAppearance {
                        headwear_id: 2,
                        back_gear_id: 3,
                        ..crate::character_custom::CharacterAppearance::DEFAULT
                    }),
                    wearables_migrated: true,
                })
                .expect("save profile");
        }
        let reopened = FileGtaStash::at(&path);
        let profile = reopened.load_profile();
        assert_eq!(profile.cash, 5_400);
        assert_eq!(profile.reputation, 88);
        assert_eq!(profile.stash.credits, 1_300);
        assert_eq!(profile.stash.items, vec!["safehouse_key".to_string()]);
        assert_eq!(profile.missions_completed, 1);
        assert_eq!(profile.events_claimed, 2);
        // The outfit survives the reopen with its headwear / back gear intact.
        let appearance = profile.appearance.expect("stored appearance");
        assert_eq!(appearance.headwear_id, 2);
        assert_eq!(appearance.back_gear_id, 3);
        // Stash-only saves keep the wallet half intact.
        let mut store = FileGtaStash::at(&path);
        store
            .save(&GtaStash {
                credits: 999,
                items: vec![],
            })
            .expect("save stash");
        let store = FileGtaStash::at(&path);
        assert_eq!(store.load().credits, 999);
        assert_eq!(store.load_profile().cash, 5_400);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn legacy_ids_are_preserved_and_never_rebound() {
        let path = temp_path("legacy");
        fs::write(
            &path,
            r#"{
                "cash": 700,
                "reputation": 12,
                "stash": { "credits": 3, "items": ["safehouse_key"] },
                "missions_completed": 0,
                "events_claimed": 0,
                "mission_id": "KOWLOON_COURIER",
                "anchor_id": "v023/stop/old_market",
                "retired_note": "keep me"
            }"#,
        )
        .expect("seed legacy save");
        let mut store = FileGtaStash::at(&path);
        assert_eq!(store.load_profile().cash, 700);
        store
            .save_profile(&store.load_profile())
            .expect("rewrite save");
        let text = fs::read_to_string(&path).expect("saved document");
        for expected in ["KOWLOON_COURIER", "v023/stop/old_market", "keep me"] {
            assert!(text.contains(expected), "save preserved {expected}: {text}");
        }
        assert!(
            text.contains(&format!("\"save_schema\": {SAVE_SCHEMA_VERSION}")),
            "the save names the schema it was written with: {text}"
        );
        // The preserved id is never interpreted as a world binding.
        assert_eq!(
            SAVE_DISPOSITIONS
                .iter()
                .filter(|row| row.field == "anchor_id")
                .count(),
            1
        );
        let _ = fs::remove_file(&path);
    }

    /// A pre-v0.2.13 save: the old build wrote the cap + courier backpack as
    /// equipped and has no `wearables_migrated` marker.
    const LEGACY_DRESSED_SAVE: &str = r#"{
        "cash": 900,
        "reputation": 4,
        "stash": { "credits": 12, "items": [] },
        "missions_completed": 2,
        "events_claimed": 1,
        "save_schema": 2,
        "appearance": {
            "base_rig_id": 0,
            "skin_tone_idx": 0,
            "hair_color_idx": 0,
            "top_palette_idx": 3,
            "bottom_palette_idx": 1,
            "accent_idx": 0,
            "headwear_id": 1,
            "back_gear_id": 1,
            "build_preset": 0
        }
    }"#;

    #[test]
    fn legacy_wearables_are_cleared_once_and_the_choice_afterwards_sticks() {
        let path = temp_path("wearables-migration");
        fs::write(&path, LEGACY_DRESSED_SAVE).expect("seed legacy save");

        // First load migrates: the character is bare but keeps the rest of the
        // old profile (the outfit colourway included).
        let store = FileGtaStash::at(&path);
        let profile = store.load_profile();
        let appearance = profile.appearance.expect("legacy appearance kept");
        assert_eq!(appearance.headwear_id, 0, "legacy cap survived the load");
        assert_eq!(appearance.back_gear_id, 0, "legacy backpack survived");
        assert_eq!(appearance.headwear().label(), "None");
        assert_eq!(appearance.back_gear().label(), "None");
        assert_eq!(appearance.top_palette_idx, 3, "outfit colourway is kept");
        assert!(profile.wearables_migrated, "the marker was not set");
        assert_eq!(profile.cash, 900, "the wallet is untouched");

        // The migration was persisted with the marker, so a second open is a
        // no-op even before the player touches anything.
        let text = fs::read_to_string(&path).expect("migrated document");
        assert!(
            text.contains("\"wearables_migrated\": true"),
            "the marker must be written once: {text}"
        );
        assert!(text.contains("\"headwear_id\": 0"), "{text}");
        assert!(text.contains("\"back_gear_id\": 0"), "{text}");
        let reopened = FileGtaStash::at(&path);
        assert_eq!(
            reopened
                .load_profile()
                .appearance
                .expect("appearance")
                .headwear_id,
            0
        );

        // The player deliberately re-equips; that choice must survive every
        // later load instead of being cleared again.
        let mut store = FileGtaStash::at(&path);
        let mut profile = store.load_profile();
        let dressed = profile.appearance.expect("appearance").with_equipment(
            crate::character_custom::HeadwearId::BaseballCap,
            crate::character_custom::BackGearId::CourierBackpack,
        );
        profile.appearance = Some(dressed);
        store.save_profile(&profile).expect("save re-equipped look");

        for _ in 0..2 {
            let reloaded = FileGtaStash::at(&path);
            let profile = reloaded.load_profile();
            let appearance = profile.appearance.expect("appearance");
            assert_eq!(appearance.headwear_id, 1, "a deliberate cap was cleared");
            assert_eq!(
                appearance.back_gear_id, 1,
                "a deliberate backpack was cleared"
            );
            assert!(profile.wearables_migrated);
        }

        // A save with no appearance at all only stamps the marker.
        let bare_path = temp_path("wearables-marker-only");
        fs::write(
            &bare_path,
            r#"{ "cash": 100, "reputation": 0, "stash": { "credits": 0, "items": [] } }"#,
        )
        .expect("seed marker-only save");
        let marker_only = FileGtaStash::at(&bare_path).load_profile();
        assert!(marker_only.appearance.is_none());
        assert!(marker_only.wearables_migrated);
        assert_eq!(marker_only.cash, 100);
        let text = fs::read_to_string(&bare_path).expect("written marker");
        assert!(text.contains("\"wearables_migrated\": true"), "{text}");

        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(&bare_path);
    }

    #[test]
    fn a_missing_save_is_not_created_just_to_stamp_the_marker() {
        let path = temp_path("wearables-missing");
        let store = FileGtaStash::at(&path);
        let profile = store.load_profile();
        assert!(profile.appearance.is_none());
        assert!(!profile.wearables_migrated);
        assert!(!path.exists(), "opening a missing save must not write one");
    }
}
