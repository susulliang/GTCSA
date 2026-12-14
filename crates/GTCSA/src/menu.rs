//! Pre-game splash menu: Single Player / Multiplayer / Settings.
//!
//! All navigation and settings behaviour is kept in pure, deterministic
//! functions so it can be unit-tested without a window, GPU, or network.

/// Top-level entries offered by the splash menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplashItem {
    SinglePlayer,
    Multiplayer,
    Settings,
}

impl SplashItem {
    pub const ALL: [SplashItem; 3] = [Self::SinglePlayer, Self::Multiplayer, Self::Settings];

    pub fn label(self) -> &'static str {
        match self {
            Self::SinglePlayer => "SINGLE PLAYER",
            Self::Multiplayer => "MULTIPLAYER",
            Self::Settings => "SETTINGS",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::SinglePlayer => "OFFLINE MATCH VS TACTICAL BOTS",
            Self::Multiplayer => "JOIN A 4-DIGIT SFU LOBBY",
            Self::Settings => "WEATHER, SNOW AND POST-PROCESSING",
        }
    }
}

/// Which page of the pre-game flow is currently visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplashScreen {
    Main,
    Settings,
}

/// What the application should do after a menu key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    None,
    StartSinglePlayer,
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
    pub time_of_day: f32,
    pub snow_intensity: f32,
    pub fxaa_enabled: bool,
    pub auto_daylight: bool,
}

pub const SNOW_PRESETS: [f32; 5] = [0.0, 0.25, 0.45, 0.75, 1.0];
pub const TIME_STEP_HOURS: f32 = 0.5;

impl Default for SettingsValues {
    fn default() -> Self {
        Self {
            time_of_day: 13.5,
            snow_intensity: 0.75,
            fxaa_enabled: true,
            auto_daylight: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsItem {
    TimeOfDay,
    Snowfall,
    Fxaa,
    AutoDaylight,
}

impl SettingsItem {
    pub const ALL: [SettingsItem; 4] = [
        Self::TimeOfDay,
        Self::Snowfall,
        Self::Fxaa,
        Self::AutoDaylight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::TimeOfDay => "TIME OF DAY",
            Self::Snowfall => "SNOWFALL",
            Self::Fxaa => "FXAA",
            Self::AutoDaylight => "AUTO DAYLIGHT",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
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
    ) -> Self {
        Self {
            time_of_day: time_of_day.rem_euclid(24.0),
            snow_intensity,
            fxaa_enabled,
            auto_daylight,
        }
    }

    pub fn value_text(&self, item: SettingsItem) -> String {
        match item {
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
    settings_index: usize,
}

impl Default for SplashMenu {
    fn default() -> Self {
        Self {
            open: true,
            screen: SplashScreen::Main,
            splash_index: 0,
            settings_index: 0,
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

    pub fn screen(&self) -> SplashScreen {
        self.screen
    }

    pub fn splash_index(&self) -> usize {
        self.splash_index
    }

    pub fn settings_index(&self) -> usize {
        self.settings_index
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
            MenuNav::Confirm => self.activate(),
            MenuNav::Back => MenuAction::Quit,
            _ => MenuAction::None,
        }
    }

    fn activate(&mut self) -> MenuAction {
        match self.selected_item() {
            SplashItem::SinglePlayer => MenuAction::StartSinglePlayer,
            SplashItem::Multiplayer => MenuAction::OpenMultiplayer,
            SplashItem::Settings => {
                self.screen = SplashScreen::Settings;
                self.settings_index = 0;
                MenuAction::OpenSettings
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_cursor_wraps_both_directions() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        assert_eq!(menu.selected_item(), SplashItem::SinglePlayer);
        menu.handle(MenuNav::Up, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::Settings);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::SinglePlayer);
        menu.handle(MenuNav::Down, &mut settings);
        assert_eq!(menu.selected_item(), SplashItem::Multiplayer);
    }

    #[test]
    fn confirm_single_player_returns_start_action() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        let action = menu.handle(MenuNav::Confirm, &mut settings);
        assert_eq!(action, MenuAction::StartSinglePlayer);
        assert_eq!(menu.screen(), SplashScreen::Main);
    }

    #[test]
    fn confirm_multiplayer_returns_network_action() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        menu.handle(MenuNav::Down, &mut settings);
        let action = menu.handle(MenuNav::Confirm, &mut settings);
        assert_eq!(action, MenuAction::OpenMultiplayer);
    }

    #[test]
    fn digit_shortcuts_select_and_activate_entries() {
        let mut menu = SplashMenu::new();
        let mut settings = SettingsValues::default();

        assert_eq!(
            menu.handle(MenuNav::Digit(2), &mut settings),
            MenuAction::OpenMultiplayer
        );
        assert_eq!(menu.selected_item(), SplashItem::Multiplayer);

        assert_eq!(
            menu.handle(MenuNav::Digit(3), &mut settings),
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
        assert_eq!(
            menu.handle(MenuNav::Confirm, &mut settings),
            MenuAction::OpenSettings
        );
        assert_eq!(menu.screen(), SplashScreen::Settings);
        assert_eq!(menu.selected_setting(), SettingsItem::TimeOfDay);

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
        menu.handle(MenuNav::Confirm, &mut settings);

        for expected in [
            SettingsItem::Snowfall,
            SettingsItem::Fxaa,
            SettingsItem::AutoDaylight,
            SettingsItem::TimeOfDay,
        ] {
            menu.handle(MenuNav::Down, &mut settings);
            assert_eq!(menu.selected_setting(), expected);
        }

        menu.handle(MenuNav::Up, &mut settings);
        assert_eq!(menu.selected_setting(), SettingsItem::AutoDaylight);
    }

    #[test]
    fn time_of_day_wraps_at_midnight() {
        let mut settings = SettingsValues::from_scene(23.5, 0.75, true, false);
        settings.adjust(SettingsItem::TimeOfDay, 1);
        assert!((settings.time_of_day - 0.0).abs() < 1e-6);

        settings.adjust(SettingsItem::TimeOfDay, -1);
        assert!((settings.time_of_day - 23.5).abs() < 1e-6);
    }

    #[test]
    fn snowfall_cycles_through_presets() {
        let mut settings = SettingsValues::from_scene(12.0, 0.75, true, false);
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
        let mut settings = SettingsValues::from_scene(3.0, 0.0, false, true);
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
        let settings = SettingsValues::from_scene(13.5, 0.75, true, false);
        assert_eq!(settings.value_text(SettingsItem::TimeOfDay), "13:30");
        let settings = SettingsValues::from_scene(9.25, 0.75, true, false);
        assert_eq!(settings.value_text(SettingsItem::TimeOfDay), "09:15");
    }
}
