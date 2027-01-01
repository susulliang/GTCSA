//! Domain-split `GameApp` implementation so multiple agents can edit in parallel.

mod boot;
mod city_appearance;
mod editor;
mod gta_rules;
mod gta_world;
mod helpers;
mod hotkeys;
mod modes_ui;
mod npcs;
mod police;
mod render;
mod simulation;
mod vehicles;
mod window_events;

#[cfg(test)]
pub(crate) use editor::wrap_editor_line;
pub(crate) use helpers::*;
