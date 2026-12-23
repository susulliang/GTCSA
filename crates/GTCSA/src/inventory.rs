//! Wearable inventory (v0.2.13 item 3).
//!
//! The boot look is bare: [`CharacterAppearance::player_default`] fills neither
//! attachment socket, so the cap and backpack only appear once the player puts
//! them on. This module owns the *explicit* equipped state behind that panel:
//!
//! * [`Wearable`] — one owned row (slot + selector value + `equipped` flag),
//! * [`Inventory`] — the owned rows, the cursor and the open flag,
//!
//! and everything here is pure, so the equip/unequip contract is unit-tested
//! without a window, a GPU or a rig. The host (`GameApp`) mirrors the result
//! into [`CharacterAppearance`] through [`Inventory::apply`] and then re-runs
//! the normal appearance commit, which re-dresses the rig, publishes the
//! 10-byte mirror to peers and writes the profile.

use crate::character_custom::CharacterAppearance;
use crate::character_custom::attachments::{BackGearId, HeadwearId, back_gear_spec, headwear_spec};

/// Key that opens/closes the panel. `I` is unused by every other reducer
/// (`M` map, `Z` lobby, `Escape` pause, `Tab` bullet time/lobby focus, `C`/`H`/
/// `B` outfit cycling, `E` interact, `J` journal).
pub const TOGGLE_HINT: &str = "[I] INVENTORY";
/// Panel title drawn by the HUD.
pub const PANEL_TITLE: &str = "INVENTORY";
/// Footer hint drawn by the HUD.
pub const PANEL_HINT: &str = "UP/DOWN SELECT   ENTER EQUIP/UNEQUIP   [I]/ESC CLOSE";

/// The two wearable slots the panel lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WearSlot {
    Head,
    Back,
}

impl WearSlot {
    pub fn label(self) -> &'static str {
        match self {
            Self::Head => "HEAD",
            Self::Back => "BACK",
        }
    }
}

/// One owned wearable row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wearable {
    /// Slot this row occupies.
    pub slot: WearSlot,
    /// Selector value inside the slot (always `>= 1`: `0` is "empty").
    pub item: u8,
    /// Whether the row is currently worn. Exactly one row per slot may be set.
    pub equipped: bool,
}

impl Wearable {
    pub fn new(slot: WearSlot, item: u8) -> Self {
        Self {
            slot,
            item,
            equipped: false,
        }
    }

    /// HUD label of the underlying attachment.
    pub fn label(&self) -> &'static str {
        match self.slot {
            WearSlot::Head => {
                headwear_spec(HeadwearId::from_id(self.item)).map_or("None", |s| s.label)
            }
            WearSlot::Back => {
                back_gear_spec(BackGearId::from_id(self.item)).map_or("None", |s| s.label)
            }
        }
    }

    /// Row action, so the panel never shows a stale verb.
    pub fn action_label(&self) -> &'static str {
        if self.equipped { "UNEQUIP" } else { "EQUIP" }
    }

    /// `slot: label` row title.
    pub fn title(&self) -> String {
        format!("{}  {}", self.slot.label(), self.label().to_uppercase())
    }
}

/// Owned wearables plus the explicit equipped state and the panel cursor.
#[derive(Clone, Debug)]
pub struct Inventory {
    open: bool,
    cursor: usize,
    rows: Vec<Wearable>,
}

impl Default for Inventory {
    fn default() -> Self {
        Self::new()
    }
}

impl Inventory {
    /// The starting kit: every authored attachment GLB, in slot order — the five
    /// headwear meshes then the three back-gear meshes — and **none of them
    /// worn**. The baseball cap and the courier backpack are part of that list;
    /// they used to be attached by default, and since v0.2.13 they are opt-in.
    pub fn new() -> Self {
        let mut rows = Vec::new();
        for id in HeadwearId::ALL {
            if headwear_spec(id).is_some() {
                rows.push(Wearable::new(WearSlot::Head, id.id()));
            }
        }
        for id in BackGearId::ALL {
            if back_gear_spec(id).is_some() {
                rows.push(Wearable::new(WearSlot::Back, id.id()));
            }
        }
        Self {
            open: false,
            cursor: 0,
            rows,
        }
    }

    /// Seeds the equipped flags from the look the process booted with, so a
    /// stored profile that already wears an item opens the panel with that row
    /// marked worn instead of silently unequipping it.
    pub fn from_appearance(appearance: &CharacterAppearance) -> Self {
        let mut inventory = Self::new();
        let (head, back) = appearance.sanitized().equipment();
        for row in &mut inventory.rows {
            row.equipped = match row.slot {
                WearSlot::Head => HeadwearId::from_id(row.item) == head,
                WearSlot::Back => BackGearId::from_id(row.item) == back,
            };
        }
        inventory
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn rows(&self) -> &[Wearable] {
        &self.rows
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Moves the cursor, wrapping at both ends. `0` is a no-op.
    pub fn move_cursor(&mut self, direction: i32) {
        if direction == 0 || self.rows.is_empty() {
            return;
        }
        let len = self.rows.len() as i32;
        self.cursor = (self.cursor as i32 + direction.signum()).rem_euclid(len) as usize;
    }

    /// Equips/unequips one row. Equipping clears any other row in the same slot,
    /// so "head" and "back" can never hold two meshes at once.
    pub fn toggle_at(&mut self, index: usize) -> bool {
        let Some(slot) = self.rows.get(index).map(|row| row.slot) else {
            return false;
        };
        let equipping = !self.rows[index].equipped;
        if equipping {
            for row in self.rows.iter_mut().filter(|row| row.slot == slot) {
                row.equipped = false;
            }
        }
        self.rows[index].equipped = equipping;
        true
    }

    /// Worn headwear ( [`HeadwearId::None`] when the head socket is empty).
    pub fn equipped_head(&self) -> HeadwearId {
        self.rows
            .iter()
            .find(|row| row.slot == WearSlot::Head && row.equipped)
            .map_or(HeadwearId::None, |row| HeadwearId::from_id(row.item))
    }

    /// Worn back gear ( [`BackGearId::None`] when the back socket is empty).
    pub fn equipped_back(&self) -> BackGearId {
        self.rows
            .iter()
            .find(|row| row.slot == WearSlot::Back && row.equipped)
            .map_or(BackGearId::None, |row| BackGearId::from_id(row.item))
    }

    /// Writes the equipped state into an appearance (the attachment sockets read
    /// it back through `CharacterAppearance::headwear`/`back_gear`).
    pub fn apply(&self, appearance: &mut CharacterAppearance) {
        *appearance = appearance.with_equipment(self.equipped_head(), self.equipped_back());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character_custom::populated_sockets;

    fn socket_keys(appearance: &CharacterAppearance) -> [Option<&'static str>; 2] {
        populated_sockets(appearance).map(|spec| spec.map(|spec| spec.key))
    }

    fn row_index(inventory: &Inventory, slot: WearSlot, item: u8) -> usize {
        inventory
            .rows()
            .iter()
            .position(|row| row.slot == slot && row.item == item)
            .expect("the starting kit owns every authored attachment")
    }

    #[test]
    fn fresh_inventory_owns_both_slots_and_wears_nothing() {
        let inventory = Inventory::new();
        assert!(!inventory.is_open());
        assert_eq!(inventory.rows().len(), 8, "5 headwear + 3 back gear");
        assert_eq!(
            inventory
                .rows()
                .iter()
                .filter(|row| row.slot == WearSlot::Head)
                .count(),
            5
        );
        assert_eq!(
            inventory
                .rows()
                .iter()
                .filter(|row| row.slot == WearSlot::Back)
                .count(),
            3
        );
        assert!(inventory.rows().iter().all(|row| !row.equipped));
        assert!(inventory.rows().iter().all(|row| row.item >= 1));
        assert_eq!(inventory.equipped_head(), HeadwearId::None);
        assert_eq!(inventory.equipped_back(), BackGearId::None);
        let cap = row_index(&inventory, WearSlot::Head, HeadwearId::BaseballCap.id());
        let pack = row_index(&inventory, WearSlot::Back, BackGearId::CourierBackpack.id());
        assert_eq!(inventory.rows()[cap].label(), "Baseball Cap");
        assert_eq!(inventory.rows()[pack].label(), "Courier Backpack");
    }

    #[test]
    fn a_fresh_character_has_no_cap_or_backpack_until_equipped() {
        let mut appearance = CharacterAppearance::player_default();
        assert_eq!(socket_keys(&appearance), [None, None]);

        let mut inventory = Inventory::new();
        let cap = row_index(&inventory, WearSlot::Head, HeadwearId::BaseballCap.id());
        let pack = row_index(&inventory, WearSlot::Back, BackGearId::CourierBackpack.id());
        // Head row: the cap mesh appears only after equipping.
        assert!(inventory.toggle_at(cap));
        inventory.apply(&mut appearance);
        assert_eq!(socket_keys(&appearance), [Some("baseball_cap"), None]);

        // Back row: the backpack mesh appears on its own socket.
        assert!(inventory.toggle_at(pack));
        inventory.apply(&mut appearance);
        assert_eq!(
            socket_keys(&appearance),
            [Some("baseball_cap"), Some("courier_backpack")]
        );
    }

    #[test]
    fn toggling_twice_returns_to_the_unequipped_state() {
        let mut appearance = CharacterAppearance::player_default();
        let mut inventory = Inventory::new();
        for index in 0..inventory.rows().len() {
            assert!(inventory.toggle_at(index), "equip row {index}");
            inventory.apply(&mut appearance);
            assert!(inventory.rows()[index].equipped);
            assert_eq!(inventory.rows()[index].action_label(), "UNEQUIP");

            assert!(inventory.toggle_at(index), "unequip row {index}");
            inventory.apply(&mut appearance);
            assert!(!inventory.rows()[index].equipped);
            assert_eq!(inventory.rows()[index].action_label(), "EQUIP");
        }
        // Both sockets are empty again and the appearance is the boot look.
        assert_eq!(socket_keys(&appearance), [None, None]);
        assert_eq!(appearance, CharacterAppearance::player_default());
        assert_eq!(inventory.equipped_head(), HeadwearId::None);
        assert_eq!(inventory.equipped_back(), BackGearId::None);
    }

    #[test]
    fn equipping_one_slot_leaves_the_other_alone() {
        let mut inventory = Inventory::new();
        let cap = row_index(&inventory, WearSlot::Head, HeadwearId::BaseballCap.id());
        let pack = row_index(&inventory, WearSlot::Back, BackGearId::CourierBackpack.id());
        inventory.toggle_at(pack);
        assert_eq!(inventory.equipped_back(), BackGearId::CourierBackpack);
        assert_eq!(inventory.equipped_head(), HeadwearId::None);
        inventory.toggle_at(cap);
        assert_eq!(inventory.equipped_head(), HeadwearId::BaseballCap);
        assert_eq!(inventory.equipped_back(), BackGearId::CourierBackpack);

        // A second head item replaces the first instead of stacking.
        let beanie = row_index(&inventory, WearSlot::Head, HeadwearId::Beanie.id());
        inventory.toggle_at(beanie);
        assert_eq!(inventory.equipped_head(), HeadwearId::Beanie);
        assert!(!inventory.rows()[cap].equipped);
    }

    #[test]
    fn cursor_wraps_and_a_missing_row_is_a_no_op() {
        let mut inventory = Inventory::new();
        let rows = inventory.rows().len();
        assert_eq!(inventory.cursor(), 0);
        inventory.move_cursor(1);
        assert_eq!(inventory.cursor(), 1);
        for _ in 1..rows {
            inventory.move_cursor(1);
        }
        assert_eq!(inventory.cursor(), 0, "wraps forward");
        inventory.move_cursor(-1);
        assert_eq!(inventory.cursor(), rows - 1, "wraps backward");
        inventory.move_cursor(0);
        assert_eq!(inventory.cursor(), rows - 1);
        assert_eq!(inventory.rows()[inventory.cursor()].slot, WearSlot::Back);
        assert!(!inventory.toggle_at(rows), "out-of-range row is ignored");
    }

    #[test]
    fn from_appearance_marks_the_stored_look_as_worn() {
        let stored = CharacterAppearance::player_default()
            .with_equipment(HeadwearId::BaseballCap, BackGearId::CourierBackpack);
        let inventory = Inventory::from_appearance(&stored);
        assert_eq!(inventory.equipped_head(), HeadwearId::BaseballCap);
        assert_eq!(inventory.equipped_back(), BackGearId::CourierBackpack);
        assert_eq!(
            inventory.rows().iter().filter(|row| row.equipped).count(),
            2
        );
        // The boot look seeds an empty panel.
        let bare = Inventory::from_appearance(&CharacterAppearance::player_default());
        assert!(bare.rows().iter().all(|row| !row.equipped));
        // An item the boot look did not choose is not marked worn either.
        let beanie = Inventory::from_appearance(
            &CharacterAppearance::player_default()
                .with_equipment(HeadwearId::Beanie, BackGearId::None),
        );
        assert_eq!(beanie.equipped_head(), HeadwearId::Beanie);
        assert_eq!(beanie.equipped_back(), BackGearId::None);
    }

    #[test]
    fn panel_opens_and_closes_without_touching_the_worn_set() {
        let mut inventory = Inventory::new();
        inventory.open();
        assert!(inventory.is_open());
        inventory.close();
        assert!(!inventory.is_open());
        assert!(inventory.rows().iter().all(|row| !row.equipped));
    }
}
