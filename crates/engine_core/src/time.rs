use std::time::Instant;

/// Fixed simulation clock with accumulator and frame-delta clamping.
pub struct FixedTimestep {
    pub fixed_dt: f32,
    accumulator: f32,
    last_frame: Instant,
    pub total_sim_time: f32,
    pub tick: u64,
}

impl FixedTimestep {
    pub fn new(hz: u32) -> Self {
        Self {
            fixed_dt: 1.0 / hz as f32,
            accumulator: 0.0,
            last_frame: Instant::now(),
            total_sim_time: 0.0,
            tick: 0,
        }
    }

    /// Advances wall clock and returns how many fixed ticks should run, plus remaining alpha [0..1].
    pub fn begin_frame(&mut self) -> (u32, f32) {
        let now = Instant::now();
        let raw_dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        let clamped_dt = raw_dt.min(0.1);
        self.accumulator += clamped_dt;

        let mut steps = 0u32;
        while self.accumulator >= self.fixed_dt && steps < 8 {
            self.accumulator -= self.fixed_dt;
            self.total_sim_time += self.fixed_dt;
            self.tick += 1;
            steps += 1;
        }
        let alpha = (self.accumulator / self.fixed_dt).clamp(0.0, 1.0);
        (steps, alpha)
    }
}
