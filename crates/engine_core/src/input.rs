use std::collections::HashSet;
use winit::event::{ElementState, MouseButton};
use winit::keyboard::KeyCode;

/// Tracks raw keyboard and mouse input across frames.
#[derive(Default)]
pub struct InputState {
    held_keys: HashSet<KeyCode>,
    just_pressed_keys: HashSet<KeyCode>,
    held_mouse: HashSet<MouseButton>,
    just_pressed_mouse: HashSet<MouseButton>,
    pub mouse_delta: (f32, f32),
    pub scroll_delta: f32,
    pub cursor_locked: bool,
}

impl InputState {
    pub fn on_key(&mut self, code: KeyCode, state: ElementState) {
        match state {
            ElementState::Pressed => {
                if self.held_keys.insert(code) {
                    self.just_pressed_keys.insert(code);
                }
            }
            ElementState::Released => {
                self.held_keys.remove(&code);
            }
        }
    }

    pub fn on_mouse_button(&mut self, button: MouseButton, state: ElementState) {
        match state {
            ElementState::Pressed => {
                if self.held_mouse.insert(button) {
                    self.just_pressed_mouse.insert(button);
                }
            }
            ElementState::Released => {
                self.held_mouse.remove(&button);
            }
        }
    }

    pub fn on_mouse_motion(&mut self, dx: f64, dy: f64) {
        if self.cursor_locked {
            self.mouse_delta.0 += dx as f32;
            self.mouse_delta.1 += dy as f32;
        }
    }

    pub fn on_scroll(&mut self, delta: f32) {
        self.scroll_delta += delta;
    }

    pub fn is_key_down(&self, code: KeyCode) -> bool {
        self.held_keys.contains(&code)
    }

    pub fn was_key_pressed(&self, code: KeyCode) -> bool {
        self.just_pressed_keys.contains(&code)
    }

    pub fn is_mouse_down(&self, button: MouseButton) -> bool {
        self.held_mouse.contains(&button)
    }

    pub fn was_mouse_pressed(&self, button: MouseButton) -> bool {
        self.just_pressed_mouse.contains(&button)
    }

    /// Clears per-frame transient deltas after simulation consumption.
    pub fn end_frame(&mut self) {
        self.just_pressed_keys.clear();
        self.just_pressed_mouse.clear();
        self.mouse_delta = (0.0, 0.0);
        self.scroll_delta = 0.0;
    }
}
