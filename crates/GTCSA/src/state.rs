#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoundPhase {
    Live,
    RoundEnd,
}

pub struct MatchState {
    pub round: u32,
    pub ct_score: u32,
    pub t_score: u32,
    pub phase: RoundPhase,
    pub timer: f32,
    pub buy_menu_open: bool,
    pub auto_daylight: bool,
    pub map_name: String,
    pub status_banner: String,
    pub killfeed: Vec<(String, f32)>,
}

impl MatchState {
    pub fn new() -> Self {
        Self {
            round: 1,
            ct_score: 0,
            t_score: 0,
            phase: RoundPhase::Live,
            timer: 115.0,
            buy_menu_open: false,
            auto_daylight: true,
            map_name: if crate::city_chunks::geography_cq::active() {
                String::from("CHONGQING CBD")
            } else {
                String::from("HK CYBERPUNK")
            },
            status_banner: String::from("ELIMINATE TERRORISTS OR DEFEND SITES"),
            killfeed: Vec::new(),
        }
    }

    pub fn step_timers(&mut self, dt: f32) {
        self.timer = (self.timer - dt).max(0.0);
        for kf in &mut self.killfeed {
            kf.1 -= dt;
        }
        self.killfeed.retain(|k| k.1 > 0.0);
        if self.killfeed.len() > 5 {
            self.killfeed.drain(..self.killfeed.len() - 5);
        }
    }
}
