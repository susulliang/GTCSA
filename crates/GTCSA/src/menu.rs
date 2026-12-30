//! Pre-game splash menu: Single Player / Multiplayer / Settings.
//!
//! All navigation and settings behaviour is kept in pure, deterministic
//! functions so it can be unit-tested without a window, GPU, or network.

use engine_core::GameMode;
use engine_render::QualityPreset;

use crate::character_choice::CharacterChoice;

/// City chosen on the launch screen. The id is the same string `--map` and
/// `GTCSA_MAP` accept, so the selector feeds the existing map-selection path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapChoice {
    HongKong,
    Chongqing,
}

impl MapChoice {
    pub const ALL: [MapChoice; 2] = [Self::HongKong, Self::Chongqing];

    /// City a fresh launch boots (v0.2.13 item 1: the Chongqing CBD slice).
    /// Hong Kong stays in [`Self::ALL`] and is reachable with left/right.
    pub const DEFAULT: MapChoice = Self::Chongqing;

    pub fn id(self) -> &'static str {
        match self {
            Self::HongKong => "hk_downtown",
            Self::Chongqing => "chongqing_cbd",
        }
    }

    /// Launch-screen label (the HUD badge prefixes it with `MAP · `).
    pub fn label(self) -> &'static str {
        match self {
            Self::HongKong => "HONG KONG — DOWNTOWN",
            Self::Chongqing => "CHONGQING — JIEFANGBEI CBD",
        }
    }

    pub fn cycle(self, direction: i32) -> Self {
        let index = Self::ALL.iter().position(|c| *c == self).unwrap_or(0) as i32;
        let next = (index + direction.signum()).rem_euclid(Self::ALL.len() as i32) as usize;
        Self::ALL[next]
    }

    pub fn from_id(id: &str) -> Self {
        if id.trim() == Self::Chongqing.id() {
            Self::Chongqing
        } else {
            Self::HongKong
        }
    }
}

/// Top-level entries offered by the splash menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplashItem {
    SinglePlayer,
    Map,
    Character,
    Multiplayer,
    Settings,
    ExitGame,
}

impl SplashItem {
    pub const ALL: [SplashItem; 6] = [
        Self::SinglePlayer,
        Self::Map,
        Self::Character,
        Self::Multiplayer,
        Self::Settings,
        Self::ExitGame,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SinglePlayer => "SINGLE PLAYER",
            Self::Map => "MAP",
            Self::Character => "CHARACTER",
            Self::Multiplayer => "MULTIPLAYER",
            Self::Settings => "SETTINGS",
            Self::ExitGame => "EXIT GAME",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::SinglePlayer => "OFFLINE MATCH VS TACTICAL BOTS",
            Self::Map => "CHOOSE THE CITY - LEFT/RIGHT - START LOADS IT",
            Self::Character => "CHOOSE YOUR PLAYER MODEL - LEFT/RIGHT TO CHANGE",
            Self::Multiplayer => "JOIN A 4-DIGIT SFU LOBBY",
            Self::Settings => "WEATHER, SNOW AND POST-PROCESSING",
            Self::ExitGame => "CLOSE GTCSA",
        }
    }
}

/// Which page of the pre-game flow is currently visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplashScreen {
    Main,
    ModeSelect,
    Settings,
}

/// Single-player modes offered after choosing "Single Player".
pub const SINGLE_PLAYER_MODES: [GameMode; 3] =
    [GameMode::BombDefusal, GameMode::Hunt, GameMode::Gta];

/// What the application should do after a menu key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    None,
    StartSinglePlayer(GameMode),
    OpenMultiplayer,
    OpenSettings,
    CloseSettings,
    Quit,
}

/// Keyboard intents consumed by the splash menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuNav {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    Digit(u8),
    Reset,
}

/// Exposed settings that already exist in the engine (`F1`/`F2`/`F3`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsValues {
    pub quality: QualityPreset,
    pub time_of_day: f32,
    pub snow_intensity: f32,
    pub fxaa_enabled: bool,
    pub auto_daylight: bool,
    /// `None` = auto: the HUD derives its factor from the window resolution
    /// (clamped 0.6..2.0). `Some(v)` forces a preset.
    pub ui_scale: Option<f32>,
}

pub const SNOW_PRESETS: [f32; 5] = [0.0, 0.25, 0.45, 0.75, 1.0];
/// `--ui-scale` / Settings row presets. `None` is `auto`.
pub const UI_SCALE_PRESETS: [Option<f32>; 5] = [None, Some(0.75), Some(1.0), Some(1.25), Some(1.5)];
pub const TIME_STEP_HOURS: f32 = 0.5;

impl Default for SettingsValues {
    fn default() -> Self {
        Self {
            quality: QualityPreset::Standard,
            time_of_day: 17.8,
            snow_intensity: 0.75,
            fxaa_enabled: true,
            auto_daylight: false,
            ui_scale: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsItem {
    Quality,
    UiScale,
    TimeOfDay,
    Snowfall,
    Fxaa,
    AutoDaylight,
}

impl SettingsItem {
    pub const ALL: [SettingsItem; 6] = [
        Self::Quality,
        Self::UiScale,
        Self::TimeOfDay,
        Self::Snowfall,
        Self::Fxaa,
        Self::AutoDaylight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Quality => "QUALITY PRESET",
            Self::UiScale => "UI SCALE",
            Self::TimeOfDay => "TIME OF DAY",
            Self::Snowfall => "SNOWFALL",
            Self::Fxaa => "FXAA",
            Self::AutoDaylight => "AUTO DAYLIGHT",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Quality => "RENDER SCALE, SHADOWS, AO, BLOOM, FOG",
            Self::UiScale => "AUTO FOLLOWS RESOLUTION - OR FIX 0.75X TO 1.5X",
            Self::TimeOfDay => "STATIC SUN ANGLE AND SKY COLOR",
            Self::Snowfall => "GPU SNOW PARTICLE DENSITY",
            Self::Fxaa => "ANTI-ALIASING FOR DISTANT EDGES",
            Self::AutoDaylight => "ADVANCE THE SUN WITH SIMULATION TIME",
        }
    }
}

impl SettingsValues {
    pub fn from_scene(
        time_of_day: f32,
        snow_intensity: f32,
        fxaa_enabled: bool,
        auto_daylight: bool,
        quality: QualityPreset,
    ) -> Self {
        Self {
            quality,
            time_of_day: time_of_day.rem_euclid(24.0),
            snow_intensity,
            fxaa_enabled,
            auto_daylight,
            ui_scale: None,
        }
    }

    pub fn value_text(&self, item: SettingsItem) -> String {
        match item {
            SettingsItem::Quality => self.quality.label().to_string(),
            SettingsItem::UiScale => match self.ui_scale {
                None => String::from("AUTO"),
                Some(scale) => format!("{scale:.2}X"),
            },
            SettingsItem::TimeOfDay => {
                let total_min = (self.time_of_day.rem_euclid(24.0) * 60.0).round() as u32;
                format!("{:02}:{:02}", (total_min / 60) % 24, total_min % 60)
            }
            SettingsItem::Snowfall => {
                format!("{:.0}%", self.snow_intensity.clamp(0.0, 1.0) * 100.0)
            }
            SettingsItem::Fxaa => on_off(self.fxaa_enabled),
            SettingsItem::AutoDaylight => on_off(self.auto_daylight),
        }
    }

    /// Applies a single left/right adjustment. `direction` is expected to be
    /// `-1` or `1`; `0` is a no-op.
    pub fn adjust(&mut self, item: SettingsItem, direction: i32) {
        if direction == 0 {
            return;
        }
        match item {
            SettingsItem::Quality => {
                self.quality = self.quality.cycle(direction);
                // Selecting a preset restores its AA configuration; the FXAA row
                // can still override it afterwards.
                self.fxaa_enabled = self.quality.settings().fxaa;
            }
            SettingsItem::UiScale => {
                let index = UI_SCALE_PRESETS
                    .iter()
                    .position(|preset| *preset == self.ui_scale)
                    .unwrap_or(0) as i32;
                let next =
                    (index + direction.signum()).rem_euclid(UI_SCALE_PRESETS.len() as i32) as usize;
                self.ui_scale = UI_SCALE_PRESETS[next];
            }
            SettingsItem::TimeOfDay => {
                self.time_of_day =
                    (self.time_of_day + direction as f32 * TIME_STEP_HOURS).rem_euclid(24.0);
            }
            SettingsItem::Snowfall => {
                let idx = nearest_snow_index(self.snow_intensity);
                let next = (idx as i32 + direction.signum()).rem_euclid(SNOW_PRESETS.len() as i32);
                self.snow_intensity = SNOW_PRESETS[next as usize];
            }
            SettingsItem::Fxaa => self.fxaa_enabled = !self.fxaa_enabled,
            SettingsItem::AutoDaylight => self.auto_daylight = !self.auto_daylight,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

fn on_off(value: bool) -> String {
    if value {
        "ON".to_string()
    } else {
        "OFF".to_string()
    }
}

fn nearest_snow_index(value: f32) -> usize {
    let mut best = 0;
    let mut best_dist = f32::MAX;
    for (i, preset) in SNOW_PRESETS.iter().enumerate() {
        let dist = (value - preset).abs();
        if dist < best_dist - 1e-6 {
            best = i;
            best_dist = dist;
        }
    }
    best
}

/// Deterministic state machine for the pre-game splash flow.
#[derive(Clone, Debug)]
pub struct SplashMenu {
    open: bool,
    screen: SplashScreen,
    splash_index: usize,
    mode_index: usize,
    settings_index: usize,
    map_choice: MapChoice,
    map_choice_overridden: bool,
    selected_character: CharacterChoice,
}

impl Default for SplashMenu {
    fn default() -> Self {
        Self {
            open: true,
            screen: SplashScreen::Main,
            splash_index: 0,
            mode_index: 0,
            settings_index: 0,
            map_choice: MapChoice::DEFAULT,
            map_choice_overridden: false,
            selected_character: CharacterChoice::Sul,
        }
    }
}

impl SplashMenu {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Leaves the splash flow and hands control to gameplay/network code.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Opens the splash on a specific page. Only used by the screenshot harness
    /// (`--menu-screen`) so automated captures can cover every page.
    pub fn open_at(&mut self, screen: SplashScreen) {
        self.open = true;
        self.screen = screen;
        self.splash_index = 0;
        self.mode_index = 0;
        self.settings_index = 0;
    }

    pub fn screen(&self) -> SplashScreen {
        self.screen
    }

    pub fn splash_index(&self) -> usize {
        self.splash_index
    }

    pub fn settings_index(&self) -> usize {
        self.settings_index
    }

    pub fn mode_index(&self) -> usize {
        self.mode_index
    }

    pub fn selected_single_mode(&self) -> GameMode {
        SINGLE_PLAYER_MODES[self.mode_index]
    }

    pub fn selected_map(&self) -> MapChoice {
        self.map_choice
    }

    pub fn selected_character(&self) -> CharacterChoice {
        self.selected_character
    }

    /// City the selected mode should launch in when no map override was set.
    ///
    /// v0.2.13 item 1: every mode defaults to [`MapChoice::DEFAULT`]
    /// (Chongqing), so a fresh boot never relaunches or lands in Hong Kong. A
    /// deliberate left/right selection still wins.
    pub fn map_choice_for_mode(&self, _mode: GameMode) -> MapChoice {
        if self.map_choice_overridden {
            self.map_choice
        } else {
            MapChoice::DEFAULT
        }
    }

    /// Seeds the selector from the boot map without confusing a mode default
    /// with a deliberate user selection.
    pub fn seed_map_choice(&mut self, choice: MapChoice, overridden: bool) {
        self.map_choice = choice;
        self.map_choice_overridden = overridden;
    }

    pub fn seed_character_choice(&mut self, choice: CharacterChoice) {
        self.selected_character = choice;
    }

    pub fn selected_item(&self) -> SplashItem {
        SplashItem::ALL[self.splash_index]
    }

    pub fn selected_setting(&self) -> SettingsItem {
        SettingsItem::ALL[self.settings_index]
    }

    pub fn handle(&mut self, nav: MenuNav, settings: &mut SettingsValues) -> MenuAction {
        if !self.open {
            return MenuAction::None;
        }
        match self.screen {
            SplashScreen::Main => self.handle_main(nav),
            SplashScreen::ModeSelect => self.handle_mode_select(nav),
            SplashScreen::Settings => self.handle_settings(nav, settings),
        }
    }

    fn handle_main(&mut self, nav: MenuNav) -> MenuAction {
        let len = SplashItem::ALL.len();
        match nav {
            MenuNav::Up => {
                self.splash_index = (self.splash_index + len - 1) % len;
                MenuAction::None
            }
            MenuNav::Down => {
                self.splash_index = (self.splash_index + 1) % len;
                MenuAction::None
            }
            MenuNav::Digit(n) if (1..=len as u8).contains(&n) => {
                self.splash_index = n as usize - 1;
                self.activate()
            }
            MenuNav::Left | MenuNav::Right if self.selected_item() == SplashItem::Map => {
                let direction = if nav == MenuNav::Left { -1 } else { 1 };
                self.map_choice = self.map_choice.cycle(direction);
                self.map_choice_overridden = true;
                MenuAction::None
            }
            MenuNav::Left | MenuNav::Right if self.selected_item() == SplashItem::Character => {
                let direction = if nav == MenuNav::Left { -1 } else { 1 };
                self.selected_character = self.selected_character.cycle(direction);
                MenuAction::None
            }
            MenuNav::Confirm => self.activate(),
            MenuNav::Back => MenuAction::Quit,
            _ => MenuAction::None,
        }
    }

    fn activate(&mut self) -> MenuAction {
        match self.selected_item() {
            SplashItem::SinglePlayer => {
                self.screen = SplashScreen::ModeSelect;
                self.mode_index = 0;
                MenuAction::None
            }
            SplashItem::Map => MenuAction::StartSinglePlayer(self.selected_single_mode()),
            SplashItem::Character => MenuAction::None,
            SplashItem::Multiplayer => MenuAction::OpenMultiplayer,
            SplashItem::Settings => {
                self.screen = SplashScreen::Settings;
                self.settings_index = 0;
                MenuAction::OpenSettings
            }
            SplashItem::ExitGame => MenuAction::Quit,
        }
    }

    fn handle_mode_select(&mut self, nav: MenuNav) -> MenuAction {
        let len = SINGLE_PLAYER_MODES.len();
        match nav {
            MenuNav::Up => {
                self.mode_index = (self.mode_index + len - 1) % len;
                MenuAction::None
            }
            MenuNav::Down => {
                self.mode_index = (self.mode_index + 1) % len;
                MenuAction::None
            }
            MenuNav::Digit(n) if (1..=len as u8).contains(&n) => {
                self.mode_index = n as usize - 1;
                MenuAction::StartSinglePlayer(self.selected_single_mode())
            }
            MenuNav::Confirm => MenuAction::StartSinglePlayer(self.selected_single_mode()),
            MenuNav::Back => {
                self.screen = SplashScreen::Main;
                MenuAction::None
            }
            _ => MenuAction::None,
        }
    }

    fn handle_settings(&mut self, nav: MenuNav, settings: &mut SettingsValues) -> MenuAction {
        let len = SettingsItem::ALL.len();
        match nav {
            MenuNav::Up => {
                self.settings_index = (self.settings_index + len - 1) % len;
                MenuAction::None
            }
            MenuNav::Down => {
                self.settings_index = (self.settings_index + 1) % len;
                MenuAction::None
            }
            MenuNav::Left => {
                settings.adjust(self.selected_setting(), -1);
                MenuAction::None
            }
            MenuNav::Right => {
                settings.adjust(self.selected_setting(), 1);
                MenuAction::None
            }
            MenuNav::Digit(n) if (1..=len as u8).contains(&n) => {
                self.settings_index = n as usize - 1;
                MenuAction::None
            }
            MenuNav::Reset => {
                settings.reset();
                MenuAction::None
            }
            MenuNav::Confirm | MenuNav::Back => {
                self.screen = SplashScreen::Main;
                MenuAction::CloseSettings
            }
            _ => MenuAction::None,
        }
    }
}

/// In-game Esc pause overlay entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseItem {
    Quality,
    Resume,
    MainMenu,
    ExitGame,
}

impl PauseItem {
    pub const ALL: [PauseItem; 4] = [
        Self::Quality,
        Self::Resume,
        Self::MainMenu,
        Self::ExitGame,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Quality => "QUALITY PRESET",
            Self::Resume => "RESUME",
            Self::MainMenu => "RETURN TO MAIN MENU",
            Self::ExitGame => "EXIT GAME",
        }
    }
}

/// What the app should do after a pause-menu key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseAction {
    None,
    Resume,
    MainMenu,
    Quit,
}

/// Deterministic state machine for the Esc pause overlay. `Left`/`Right` on the
/// quality row cycle the live preset; the splash menu reuses the same
/// `SettingsValues` so both entry points stay in sync.
#[derive(Clone, Debug)]
pub struct PauseMenu {
    index: usize,
}

impl Default for PauseMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl PauseMenu {
    pub fn new() -> Self {
        Self { index: 0 }
    }

    pub fn reset(&mut self) {
        self.index = 0;
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn selected_item(&self) -> PauseItem {
        PauseItem::ALL[self.index.min(PauseItem::ALL.len() - 1)]
    }

    pub fn handle(&mut self, nav: MenuNav, settings: &mut SettingsValues) -> PauseAction {
        let len = PauseItem::ALL.len();
        match nav {
            MenuNav::Up => {
                self.index = (self.index + len - 1) % len;
                PauseAction::None
            }
            MenuNav::Down => {
                self.index = (self.index + 1) % len;
                PauseAction::None
            }
            MenuNav::Left | MenuNav::Right => {
                if self.selected_item() == PauseItem::Quality {
                    let dir = if nav == MenuNav::Left { -1 } else { 1 };
                    settings.adjust(SettingsItem::Quality, dir);
                }
                PauseAction::None
            }
            MenuNav::Confirm => {
                match self.selected_item() {
                    PauseItem::Quality => PauseAction::None,
                    PauseItem::Resume => PauseAction::Resume,
                    PauseItem::MainMenu => PauseAction::MainMenu,
                    PauseItem::ExitGame => PauseAction::Quit,
                }
            }
            MenuNav::Back => PauseAction::Resume,
            _ => PauseAction::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_cursor_wraps_both_directions() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        assert_eq!(menu.selected_item(), SplashItem::SinglePlayer);
        menu.handle(MenuNav::Up, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::ExitGame);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::SinglePlayer);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::Map);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::Character);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::Multiplayer);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::Settings);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::ExitGame);
    }

    #[test]
    fn splash_exit_game_has_a_direct_shortcut() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();
        assert_eq!(
            menu.handle(MenuNav::Digit(6), &mut settings),
            MenuAction::Quit
        );
    }

    #[test]
    fn launch_map_selector_defaults_to_chongqing_and_cycles() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();
        assert_eq!(menu.selected_map(), MapChoice::Chongqing);
        assert_eq!(menu.selected_map(), MapChoice::DEFAULT);
        assert_eq!(menu.selected_map().label(), "CHONGQING — JIEFANGBEI CBD");
        assert_eq!(menu.selected_map().id(), "chongqing_cbd");
        // The MAP row is the second entry; left/right only act on it.
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::Map);
        // Hong Kong is still one press away and fully selectable.
        menu.handle(MenuNav::Right, &mut settings);
        assert_eq!(menu.selected_map(), MapChoice::HongKong);
        assert_eq!(menu.selected_map().label(), "HONG KONG — DOWNTOWN");
        assert_eq!(menu.selected_map().id(), "hk_downtown");
        menu.handle(MenuNav::Left, &mut settings);
        assert_eq!(menu.selected_map(), MapChoice::Chongqing);
        // Overrides seed the selector to the map the process booted.
        menu.seed_map_choice(MapChoice::from_id(" hk_downtown "), true);
        assert_eq!(menu.selected_map(), MapChoice::HongKong);
        assert_eq!(MapChoice::from_id("chongqing_cbd"), MapChoice::Chongqing);
    }

    #[test]
    fn startup_character_row_cycles_and_seeds_ronan() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();
        assert_eq!(menu.selected_character(), CharacterChoice::Sul);

        menu.handle(MenuNav::Down, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::Character);
        menu.handle(MenuNav::Left, &mut settings);
        assert_eq!(menu.selected_character(), CharacterChoice::Ronan);

        menu.seed_character_choice(CharacterChoice::Ronan);
        assert_eq!(menu.selected_character().display_name(), "Ronan");
    }

    #[test]
    fn boot_default_is_chongqing_unless_a_city_was_explicitly_selected() {
        let mut menu = SplashMenu::new();
        // v0.2.13 item 1: no mode-specific map defaults left — a fresh boot
        // resolves to Chongqing for every mode.
        for mode in GameMode::ALL {
            assert_eq!(menu.map_choice_for_mode(mode), MapChoice::Chongqing);
        }

        // A deliberate selection wins for every mode, including GTA.
        menu.seed_map_choice(MapChoice::HongKong, true);
        for mode in GameMode::ALL {
            assert_eq!(menu.map_choice_for_mode(mode), MapChoice::HongKong);
        }

        // A selector seeded from a Hong Kong boot (not overridden) still reports
        // the boot default, so the launch path never relaunches by accident.
        menu.seed_map_choice(MapChoice::Chongqing, false);
        assert_eq!(
            menu.map_choice_for_mode(GameMode::BombDefusal),
            MapChoice::Chongqing
        );
    }

    #[test]
    fn confirm_single_player_opens_mode_select() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        let action = menu.handle(MenuNav::Confirm, &mut settings);
        assert_eq!(action, MenuAction::None);
        assert_eq!(menu.screen(), SplashScreen::ModeSelect);
        assert_eq!(menu.selected_single_mode(), GameMode::BombDefusal);

        let action = menu.handle(MenuNav::Confirm, &mut settings);
        assert_eq!(action, MenuAction::StartSinglePlayer(GameMode::BombDefusal));
    }

    #[test]
    fn single_player_mode_select_offers_hunt() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        menu.handle(MenuNav::Confirm, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_single_mode(), GameMode::Hunt);
        assert_eq!(
            menu.handle(MenuNav::Confirm, &mut settings),
            MenuAction::StartSinglePlayer(GameMode::Hunt)
        );
    }

    #[test]
    fn single_player_mode_select_offers_the_gta_open_city() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        menu.handle(MenuNav::Confirm, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_single_mode(), GameMode::Gta);
        assert_eq!(
            menu.handle(MenuNav::Confirm, &mut settings),
            MenuAction::StartSinglePlayer(GameMode::Gta)
        );

        // Digit 3 launches the open city directly.
        let mut menu = SplashMenu::new();
        menu.handle(MenuNav::Confirm, &mut settings);
        assert_eq!(
            menu.handle(MenuNav::Digit(3), &mut settings),
            MenuAction::StartSinglePlayer(GameMode::Gta)
        );
    }

    #[test]
    fn confirm_multiplayer_returns_network_action() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        menu.handle(MenuNav::Down, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        let action = menu.handle(MenuNav::Confirm, &mut settings);
        assert_eq!(action, MenuAction::OpenMultiplayer);
    }

    #[test]
    fn digit_shortcuts_select_and_activate_entries() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        // The MAP row is a launch row ("START LOADS IT"): its digit starts the
        // currently selected single-player mode, which then boots the chosen
        // city through the `--map` relaunch path.
        assert_eq!(
            menu.handle(MenuNav::Digit(2), &mut settings),
            MenuAction::StartSinglePlayer(GameMode::BombDefusal)
        );
        assert_eq!(menu.selected_item(), SplashItem::Map);

        assert_eq!(
            menu.handle(MenuNav::Digit(3), &mut settings),
            MenuAction::None
        );
        assert_eq!(menu.selected_item(), SplashItem::Character);

        assert_eq!(
            menu.handle(MenuNav::Digit(4), &mut settings),
            MenuAction::OpenMultiplayer
        );
        assert_eq!(menu.selected_item(), SplashItem::Multiplayer);

        assert_eq!(
            menu.handle(MenuNav::Digit(5), &mut settings),
            MenuAction::OpenSettings
        );
        assert_eq!(menu.screen(), SplashScreen::Settings);

        assert_eq!(
            menu.handle(MenuNav::Digit(9), &mut settings),
            MenuAction::None
        );
    }

    #[test]
    fn settings_page_opens_and_returns_to_splash() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        menu.handle(MenuNav::Down, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(
            menu.handle(MenuNav::Confirm, &mut settings),
            MenuAction::OpenSettings
        );
        assert_eq!(menu.screen(), SplashScreen::Settings);
        assert_eq!(menu.selected_setting(), SettingsItem::Quality);

        assert_eq!(
            menu.handle(MenuNav::Confirm, &mut settings),
            MenuAction::CloseSettings
        );
        assert_eq!(menu.screen(), SplashScreen::Main);
        assert_eq!(menu.selected_item(), SplashItem::Settings);
    }

    #[test]
    fn settings_cursor_wraps() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        menu.handle(MenuNav::Down, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        menu.handle(MenuNav::Down, &mut settings);
        menu.handle(MenuNav::Confirm, &mut settings);

        for expected in [
            SettingsItem::UiScale,
            SettingsItem::TimeOfDay,
            SettingsItem::Snowfall,
            SettingsItem::Fxaa,
            SettingsItem::AutoDaylight,
        ] {
            menu.handle(MenuNav::Down, &mut settings);
            assert_eq!(menu.selected_setting(), expected);
        }

        menu.handle(MenuNav::Up, &mut settings);
        assert_eq!(menu.selected_setting(), SettingsItem::Fxaa);
    }

    #[test]
    fn ui_scale_row_cycles_auto_and_fixed_presets() {
        let mut settings = SettingsValues::default();
        assert_eq!(settings.value_text(SettingsItem::UiScale), "AUTO");
        settings.adjust(SettingsItem::UiScale, 1);
        assert_eq!(settings.ui_scale, Some(0.75));
        assert_eq!(settings.value_text(SettingsItem::UiScale), "0.75X");
        settings.adjust(SettingsItem::UiScale, 1);
        assert_eq!(settings.ui_scale, Some(1.0));
        settings.adjust(SettingsItem::UiScale, 1);
        assert_eq!(settings.ui_scale, Some(1.25));
        settings.adjust(SettingsItem::UiScale, 1);
        assert_eq!(settings.ui_scale, Some(1.5));
        settings.adjust(SettingsItem::UiScale, 1);
        assert_eq!(settings.ui_scale, None, "wraps back to auto");
        settings.adjust(SettingsItem::UiScale, -1);
        assert_eq!(settings.ui_scale, Some(1.5), "wraps backwards too");

        // Reset restores auto.
        settings.reset();
        assert_eq!(settings.ui_scale, None);
    }

    #[test]
    fn time_of_day_wraps_at_midnight() {
        let mut settings =
            SettingsValues::from_scene(23.5, 0.75, true, false, QualityPreset::Standard);
        settings.adjust(SettingsItem::TimeOfDay, 1);
        assert!((settings.time_of_day - 0.0).abs() < 1e-6);

        settings.adjust(SettingsItem::TimeOfDay, -1);
        assert!((settings.time_of_day - 23.5).abs() < 1e-6);
    }

    #[test]
    fn snowfall_cycles_through_presets() {
        let mut settings =
            SettingsValues::from_scene(12.0, 0.75, true, false, QualityPreset::Standard);
        assert_eq!(settings.value_text(SettingsItem::Snowfall), "75%");
        settings.adjust(SettingsItem::Snowfall, 1);
        assert_eq!(settings.snow_intensity, 1.0);
        settings.adjust(SettingsItem::Snowfall, 1);
        assert_eq!(settings.snow_intensity, 0.0);
        settings.adjust(SettingsItem::Snowfall, -1);
        assert_eq!(settings.snow_intensity, 1.0);
    }

    #[test]
    fn boolean_settings_toggle() {
        let mut settings = SettingsValues::default();
        assert!(settings.fxaa_enabled);
        settings.adjust(SettingsItem::Fxaa, 1);
        assert!(!settings.fxaa_enabled);
        settings.adjust(SettingsItem::Fxaa, -1);
        assert!(settings.fxaa_enabled);

        assert!(!settings.auto_daylight);
        settings.adjust(SettingsItem::AutoDaylight, 1);
        assert!(settings.auto_daylight);
        assert_eq!(settings.value_text(SettingsItem::AutoDaylight), "ON");
    }

    #[test]
    fn reset_restores_defaults() {
        let mut settings = SettingsValues::from_scene(3.0, 0.0, false, true, QualityPreset::Ultra);
        settings.reset();
        assert_eq!(settings, SettingsValues::default());
    }

    #[test]
    fn escape_on_splash_requests_quit() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();
        assert_eq!(menu.handle(MenuNav::Back, &mut settings), MenuAction::Quit);
    }

    #[test]
    fn closed_menu_ignores_input() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();
        menu.close();
        assert!(!menu.is_open());
        assert_eq!(
            menu.handle(MenuNav::Confirm, &mut settings),
            MenuAction::None
        );
        assert_eq!(menu.screen(), SplashScreen::Main);
    }

    #[test]
    fn time_of_day_text_is_formatted() {
        let settings = SettingsValues::from_scene(13.5, 0.75, true, false, QualityPreset::Standard);
        assert_eq!(settings.value_text(SettingsItem::TimeOfDay), "13:30");
        let settings = SettingsValues::from_scene(9.25, 0.75, true, false, QualityPreset::Standard);
        assert_eq!(settings.value_text(SettingsItem::TimeOfDay), "09:15");
    }

    #[test]
    fn splash_quality_row_cycles_presets_and_syncs_fxaa() {
        let mut settings = SettingsValues::default();
        assert_eq!(settings.value_text(SettingsItem::Quality), "STANDARD");

        settings.adjust(SettingsItem::Quality, -1);
        assert_eq!(settings.quality, QualityPreset::Performance);
        assert!(!settings.fxaa_enabled);
        assert_eq!(settings.value_text(SettingsItem::Quality), "PERFORMANCE");

        settings.adjust(SettingsItem::Quality, 1);
        assert_eq!(settings.quality, QualityPreset::Standard);
        assert!(settings.fxaa_enabled);

        settings.adjust(SettingsItem::Quality, 1);
        assert_eq!(settings.quality, QualityPreset::Ultra);
    }

    #[test]
    fn pause_menu_quality_row_changes_preset_live() {
        let mut pause = PauseMenu::new();
        let mut settings = SettingsValues::default();
        assert_eq!(pause.selected_item(), PauseItem::Quality);

        assert_eq!(
            pause.handle(MenuNav::Right, &mut settings),
            PauseAction::None
        );
        assert_eq!(settings.quality, QualityPreset::Ultra);
        pause.handle(MenuNav::Left, &mut settings);
        assert_eq!(settings.quality, QualityPreset::Standard);

        pause.handle(MenuNav::Down, &mut settings);
        assert_eq!(pause.selected_item(), PauseItem::Resume);
        assert_eq!(
            pause.handle(MenuNav::Confirm, &mut settings),
            PauseAction::Resume
        );
        assert_eq!(
            pause.handle(MenuNav::Back, &mut settings),
            PauseAction::Resume
        );

        pause.reset();
        assert_eq!(pause.selected_item(), PauseItem::Quality);
    }

    #[test]
    fn pause_menu_accepts_f4_cycle_through_settings() {
        let mut settings = SettingsValues::default();
        // The in-game F4 hotkey uses the same deterministic cycle helper.
        settings.quality = settings.quality.next();
        assert_eq!(settings.quality, QualityPreset::Ultra);
        settings.quality = settings.quality.next();
        assert_eq!(settings.quality, QualityPreset::Performance);
        settings.quality = settings.quality.next();
        assert_eq!(settings.quality, QualityPreset::Standard);
    }

    #[test]
    fn pause_menu_exposes_resume_main_menu_and_exit_actions() {
        let mut pause = PauseMenu::new();
        let mut settings = SettingsValues::default();

        pause.handle(MenuNav::Down, &mut settings);
        assert_eq!(
            pause.handle(MenuNav::Confirm, &mut settings),
            PauseAction::Resume
        );
        pause.handle(MenuNav::Down, &mut settings);
        assert_eq!(pause.selected_item(), PauseItem::MainMenu);
        assert_eq!(
            pause.handle(MenuNav::Confirm, &mut settings),
            PauseAction::MainMenu
        );
        pause.handle(MenuNav::Down, &mut settings);
        assert_eq!(pause.selected_item(), PauseItem::ExitGame);
        assert_eq!(pause.handle(MenuNav::Confirm, &mut settings), PauseAction::Quit);
    }
}
