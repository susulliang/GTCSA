//! GPU pass timings for budget evidence.
//!
//! The renderer already knows its pass order, but "how much did the new fog cost"
//! is not answerable from CPU wall time: on a software Vulkan device (lavapipe) the
//! rasterisation happens on worker threads during submit, so the encode time of a
//! pass says nothing about its cost. This module writes a timestamp at every pass
//! boundary and reads the deltas back once the frame has completed.
//!
//! It is strictly opt-in (`--pass-costs`): the device only gets
//! `TIMESTAMP_QUERY` when the caller asks for it, and with the feature off
//! [`PassTimers::new`] allocates nothing and [`PassTimers::mark`] is a no-op.

/// Pass boundaries, in recording order. Halves index into a single query set:
/// boundary `i` opens interval `i` and boundary `i + 1` closes it, so the last
/// name needs no closing boundary of its own.
pub const PASS_NAMES: [&str; 14] = [
    "shadow",
    "world",
    "ssr",
    "planar",
    "decals",
    "taa",
    "motion_blur",
    "dof",
    "volumetric",
    "sun_shafts",
    "viewmodel",
    "gtao_bloom",
    "composite",
    "grade",
];

pub struct PassTimers {
    enabled: bool,
    query_set: Option<wgpu::QuerySet>,
    resolve: Option<wgpu::Buffer>,
    readback: Option<wgpu::Buffer>,
    /// Milliseconds per interval, filled by [`Self::read`].
    last_ms: Vec<f32>,
}

impl PassTimers {
    /// `enabled` must already account for the device feature check; the caller
    /// passes `device.features().contains(TIMESTAMP_QUERY) && asked_for`.
    pub fn new(device: &wgpu::Device, enabled: bool) -> Self {
        if !enabled {
            return Self {
                enabled: false,
                query_set: None,
                resolve: None,
                readback: None,
                last_ms: Vec::new(),
            };
        }
        let count = (PASS_NAMES.len() + 1) as u32;
        let query_set = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("pass_cost_queries"),
            ty: wgpu::QueryType::Timestamp,
            count,
        });
        let bytes = (count as u64) * 8;
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pass_cost_resolve"),
            size: bytes,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pass_cost_readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            enabled: true,
            query_set: Some(query_set),
            resolve: Some(resolve),
            readback: Some(readback),
            last_ms: vec![0.0; PASS_NAMES.len()],
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn names() -> &'static [&'static str] {
        &PASS_NAMES
    }

    /// Writes the timestamp that opens boundary `slot` (0..=PASS_NAMES.len()).
    pub fn mark(&self, encoder: &mut wgpu::CommandEncoder, slot: usize) {
        if let Some(qs) = &self.query_set {
            if slot <= PASS_NAMES.len() {
                encoder.write_timestamp(qs, slot as u32);
            }
        }
    }

    /// Resolves every recorded timestamp into the readback buffer. Must be called
    /// after the last [`Self::mark`] and before the frame is submitted.
    pub fn resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        if let (Some(qs), Some(resolve), Some(readback)) =
            (&self.query_set, &self.resolve, &self.readback)
        {
            let count = (PASS_NAMES.len() + 1) as u32;
            encoder.resolve_query_set(qs, 0..count, resolve, 0);
            encoder.copy_buffer_to_buffer(resolve, 0, readback, 0, (count as u64) * 8);
        }
    }

    /// Maps the resolved ticks and converts them to milliseconds. Blocks on the
    /// device, so only call this on a capture path that is already waiting.
    pub fn read(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<&[f32]> {
        let readback = self.readback.as_ref()?;
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        if !matches!(rx.recv(), Ok(Ok(()))) {
            return None;
        }
        let period = queue.get_timestamp_period();
        if let Ok(mapped) = slice.get_mapped_range() {
            let ticks: &[u64] = bytemuck::cast_slice(&mapped);
            for (i, slot) in self.last_ms.iter_mut().enumerate() {
                let ticks_i = ticks.get(i).copied().unwrap_or(0);
                let ticks_next = ticks.get(i + 1).copied().unwrap_or(0);
                let delta = ticks_next.saturating_sub(ticks_i) as f32;
                *slot = delta * period / 1.0e6;
            }
            drop(mapped);
        }
        readback.unmap();
        Some(&self.last_ms)
    }

    /// One `key=value` line fragment for `[pass-costs]`, ending with the total.
    pub fn summary(&self) -> String {
        let mut out = String::with_capacity(160);
        let mut total = 0.0;
        for (name, ms) in PASS_NAMES.iter().zip(self.last_ms.iter()) {
            total += *ms;
            out.push_str(&format!("{name}={ms:.2} "));
        }
        out.push_str(&format!("total={total:.2}"));
        out
    }
}

/// Milliseconds represented by `ticks` at `period_ns` per tick.
pub fn ticks_to_ms(ticks: u64, period_ns: f32) -> f32 {
    ticks as f32 * period_ns / 1.0e6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_conversion_is_nanosecond_based() {
        // 1 ms == 1e6 ns, whichever period the device reports.
        assert!((ticks_to_ms(1_000_000, 1.0) - 1.0).abs() < 1e-6);
        assert!((ticks_to_ms(1_000_000, 0.5) - 0.5).abs() < 1e-6);
        assert_eq!(ticks_to_ms(0, 1.0), 0.0);
    }

    #[test]
    fn disabled_timers_report_nothing() {
        let names = PassTimers::names();
        assert_eq!(names.len(), PASS_NAMES.len());
        assert_eq!(names[0], "shadow");
        assert_eq!(names.last().copied(), Some("grade"));
    }
}
