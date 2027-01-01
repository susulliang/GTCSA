//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

impl GameApp {
    /// Opens the flat editor against the committed city documents.
    pub(crate) fn open_editor(&mut self) -> Result<(), String> {
        let Some(renderer) = self.renderer.as_mut() else {
            return Err("renderer is not ready".into());
        };
        let paths = crate::editor::runtime::EditorPaths::resolve(self.editor_output.clone());
        let cohorts = crate::editor::runtime::cohort_sources();
        let mut editor = crate::editor::runtime::EditorRuntime::load_with_selector(
            paths,
            &cohorts,
            Some(&self.district_selector),
        )?;

        // The flat path has its own material list; one neutral material plus a
        // per-draw tint covers every proxy colour without touching the game's
        // PBR materials.
        if self.editor_mesh == usize::MAX {
            let device = &renderer.ctx.device;
            if let Some(flat) = renderer.flat.as_mut() {
                self.editor_material =
                    flat.add_material(device, engine_render::FlatMaterial::default());
            }
            let mesh = engine_render::GpuMesh::unit_box(device, glam::Vec2::splat(2.0));
            self.editor_mesh = renderer.add_mesh(mesh);
        }
        renderer.request_flat_editor(true);

        if let Some(focus) = self.editor_focus.clone() {
            editor.focus_on(&focus);
        } else if let Some((pos, yaw, pitch)) = self.cam_override {
            editor.camera.pos = pos;
            editor.camera.yaw = yaw;
            editor.camera.pitch = pitch;
        }
        println!(
            "[editor] opened {} entities revision={} patch={} mesh={} material={}",
            editor.world.entities().count(),
            editor.world.revision,
            editor.paths.patch.display(),
            self.editor_mesh,
            self.editor_material,
        );
        if let Some(reason) = &editor.patch_rejected {
            println!("[editor] WARN {reason}");
        }
        self.editor = Some(editor);
        self.toggle_cursor_lock(true);
        Ok(())
    }

    /// Leaves the editor without discarding unsaved in-memory edits.
    /// Opens the Chongqing CBD textured Hammer-style editor against live `chongqing_cbd` map files.
    pub(crate) fn open_cq_editor(&mut self) -> Result<(), String> {
        let Some(renderer) = self.renderer.as_mut() else {
            return Err("renderer is not ready".into());
        };
        let mut editor = crate::editor::cq_editor::CqEditorRuntime::load()?;
        if self.editor_mesh == usize::MAX {
            let device = &renderer.ctx.device;
            if let Some(flat) = renderer.flat.as_mut() {
                self.editor_material =
                    flat.add_material(device, engine_render::FlatMaterial::default());
            }
            let mesh = engine_render::GpuMesh::unit_box(device, glam::Vec2::splat(2.0));
            self.editor_mesh = renderer.add_mesh(mesh);
        }
        // Keep the real PBR textured CQ buildings and ground rendered!
        renderer.request_flat_editor(false);
        self.audio.radio_pause();
        if let Some((pos, yaw, pitch)) = self.cam_override {
            editor.camera.pos = pos;
            editor.camera.yaw = yaw;
            editor.camera.pitch = pitch;
        }
        println!(
            "[editor-cq] opened {} entities (textured Hammer mode, music muted) overrides={} lots={} gen_rs={}",
            editor.entities.len(),
            editor.overrides_path.display(),
            editor.lots_path.display(),
            editor.gen_rs_path.display(),
        );
        self.cq_editor = Some(editor);
        self.cq_editor_rmb = false;
        // Free cursor by default for Hammer-style toolbar & direct map clicking.
        self.toggle_cursor_lock(false);
        Ok(())
    }

    pub(crate) fn close_editor(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.request_flat_editor(false);
        }
        if let Some(editor) = self.editor.as_mut() {
            editor.active = false;
        }
        if let Some(editor) = self.cq_editor.as_mut() {
            editor.active = false;
        }
        self.cq_editor_rmb = false;
        self.cq_editor_pan = false;
        self.cq_drag_handle = None;
        self.toggle_cursor_lock(true);
        println!("[editor] closed (HDR game path restored)");
    }

    pub(crate) fn editor_is_active(&self) -> bool {
        self.editor.as_ref().is_some_and(|editor| editor.active)
            || self.cq_editor.as_ref().is_some_and(|editor| editor.active)
    }

    /// F1: enters the editor when `--editor` launched the process, otherwise
    /// keeps the documented in-game sky hotkey.
    pub(crate) fn editor_toggle(&mut self) {
        if self.editor_is_active() {
            self.close_editor();
            return;
        }
        if self.cq_editor.is_some() {
            if let Some(editor) = self.cq_editor.as_mut() {
                editor.active = true;
            }
            if let Some(renderer) = self.renderer.as_mut() {
                renderer.request_flat_editor(false);
            }
            if !self.audio.radio_paused() {
                self.audio.radio_toggle_pause();
            }
            self.cq_editor_rmb = false;
            self.toggle_cursor_lock(false);
            return;
        }
        if self.cq_editor_requested {
            if let Err(err) = self.open_cq_editor() {
                eprintln!("[editor-cq] cannot open: {err}");
            }
            return;
        }
        if self.editor.is_some() {
            if let Some(editor) = self.editor.as_mut() {
                editor.active = true;
            }
            if let Some(renderer) = self.renderer.as_mut() {
                renderer.request_flat_editor(true);
            }
            self.toggle_cursor_lock(true);
            return;
        }
        if !self.editor_requested {
            return;
        }
        if let Err(err) = self.open_editor() {
            eprintln!("[editor] cannot open: {err}");
        }
    }

    pub(crate) fn draw_editor_frame(&mut self, frame_dt: f32) -> bool {
        if self.cq_editor.as_ref().is_some_and(|e| e.active) {
            return self.draw_cq_editor_frame(frame_dt);
        }
        let (Some(renderer), Some(editor)) = (self.renderer.as_mut(), self.editor.as_mut()) else {
            return false;
        };
        if !editor.active {
            return false;
        }
        let dt = frame_dt.clamp(0.0, 0.1);
        let (dx, dy) = self.input.mouse_delta;
        if dx != 0.0 || dy != 0.0 {
            editor.camera.look(dx, dy);
        }
        let axis = |positive: bool, negative: bool| {
            if positive {
                1.0
            } else if negative {
                -1.0
            } else {
                0.0
            }
        };
        let forward = axis(
            self.input.is_key_down(KeyCode::KeyW),
            self.input.is_key_down(KeyCode::KeyS),
        );
        let right = axis(
            self.input.is_key_down(KeyCode::KeyD),
            self.input.is_key_down(KeyCode::KeyA),
        );
        let up = axis(
            self.input.is_key_down(KeyCode::Space),
            self.input.is_key_down(KeyCode::KeyC),
        );
        let fast = self.input.is_key_down(KeyCode::ShiftLeft)
            || self.input.is_key_down(KeyCode::ShiftRight);
        editor.camera.fly(forward, right, up, dt, fast);

        let (w, h) = renderer.render_size();
        let aspect = w as f32 / h.max(1) as f32;
        let (view, proj) = editor.camera.view_proj(aspect);
        let cam = CameraParams {
            pos: editor.camera.pos,
            view,
            proj,
        };
        let draws = editor.draws(self.editor_mesh, self.editor_material);
        renderer.set_flat_overlays(editor.overlays());

        // Inspector HUD: the flat path owns the frame, and the F pass draws the
        // same 2D HUD after it.
        renderer.hud.clear();
        let layout = UiLayout::new(w, h, renderer.ctx.dpi_scale, self.settings.ui_scale);
        let lines = editor.hud_lines();
        let px = layout.px(13.0);
        let line_h = (px * 1.45).round();
        let panel_x = layout.px(10.0);
        let panel_y = layout.px(10.0);
        let padding = layout.px(10.0);
        let panel_w = (w as f32 - panel_x * 2.0).min(layout.px(900.0));
        // Wrap to the panel instead of letting long help lines run off-screen.
        let max_chars = (((panel_w - padding * 2.0) / (px * 0.62)).floor() as usize).max(32);
        let mut wrapped: Vec<String> = Vec::new();
        for line in &lines {
            wrapped.extend(wrap_editor_line(line, max_chars));
        }
        let panel_h = line_h * wrapped.len() as f32 + layout.px(16.0);
        renderer
            .hud
            .push_rect(panel_x, panel_y, panel_w, panel_h, [0.03, 0.04, 0.05, 0.82]);
        for (index, line) in wrapped.iter().enumerate() {
            let color = if index == 0 {
                [1.0, 0.82, 0.35, 1.0]
            } else if line.starts_with("status:") {
                [0.55, 0.9, 1.0, 1.0]
            } else {
                [0.86, 0.9, 0.94, 1.0]
            };
            renderer.hud.push_text(
                panel_x + padding,
                panel_y + layout.px(8.0) + index as f32 * line_h,
                px,
                line,
                color,
            );
        }
        // Crosshair for the screen-centre picking ray.
        let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5);
        renderer
            .hud
            .push_rect(cx - 6.0, cy - 0.75, 12.0, 1.5, [1.0, 0.85, 0.3, 0.9]);
        renderer
            .hud
            .push_rect(cx - 0.75, cy - 6.0, 1.5, 12.0, [1.0, 0.85, 0.3, 0.9]);

        let frame = FrameParams {
            time: self.timestep.total_sim_time,
            dt: frame_dt,
            flash_alpha: 0.0,
            damage_vignette: 0.0,
            indoor_factor: 0.0,
            bullet_time: 0.0,
            player_shadow: None,
            fx: FrameFx::default(),
        };
        if let Some(path) = self.screenshot_path.clone() {
            self.warmup_frames += 1;
            if self.warmup_frames >= 3 {
                renderer.capture_frame_png(
                    &cam,
                    &frame,
                    &[],
                    &[],
                    &draws,
                    &[],
                    std::path::Path::new(&path),
                );
                println!(
                    "[editor-capture] entities={} draws={} selection={:?} revision={}",
                    editor.world.entities().count(),
                    draws.len(),
                    editor.selection,
                    editor.world.revision,
                );
                return true;
            }
        }
        renderer.render_frame(&cam, &frame, &[], &[], &draws, &[]);
        self.last_draw_counts = (renderer.stats.world_draws, renderer.stats.visible_draws);
        false
    }

    pub(crate) fn apply_cq_toolbar_action(
        &mut self,
        action: crate::editor::cq_editor::ToolbarAction,
    ) {
        use crate::editor::cq_editor::ToolbarAction;
        if matches!(action, ToolbarAction::ExitToGame) {
            self.close_editor();
            return;
        }
        let Some(editor) = self.cq_editor.as_mut() else {
            return;
        };
        let step = editor.snap_meters.max(1.0);
        match action {
            ToolbarAction::ToolSelect => editor.set_select_tool(),
            ToolbarAction::ToolKind(k) => editor.set_place_kind(k),
            ToolbarAction::PrevPreset => editor.cycle_palette_prev(),
            ToolbarAction::NextPreset => editor.cycle_palette(),
            ToolbarAction::ToggleSnap => {
                if editor.snap_meters > 0.0 {
                    editor.snap_meters = 0.0;
                    editor.snap_yaw = 0.0;
                    editor.poke_status("snap OFF");
                } else {
                    editor.snap_meters = crate::editor::runtime::SNAP_METERS;
                    editor.snap_yaw = crate::editor::runtime::SNAP_YAW;
                    editor.poke_status("snap 0.5 m / 15 deg");
                }
            }
            ToolbarAction::ToggleOrtho => {
                editor.camera.ortho = !editor.camera.ortho;
                editor.poke_status(if editor.camera.ortho {
                    "top-down ortho view"
                } else {
                    "perspective fly view"
                });
            }
            ToolbarAction::Undo => {
                editor.undo();
            }
            ToolbarAction::Redo => {
                editor.redo();
            }
            ToolbarAction::Save => match editor.save_all() {
                Ok(msg) => println!("[editor-cq] {msg}"),
                Err(err) => {
                    eprintln!("[editor-cq] save failed: {err}");
                    editor.poke_status(format!("save FAILED: {err}"));
                }
            },
            ToolbarAction::ExitToGame => {}
            ToolbarAction::NudgeXNeg => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(-right * step);
            }
            ToolbarAction::NudgeXPos => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(right * step);
            }
            ToolbarAction::NudgeYUp => {
                editor.nudge_selected(Vec3::Y * step);
            }
            ToolbarAction::NudgeYDown => {
                editor.nudge_selected(Vec3::NEG_Y * step);
            }
            ToolbarAction::RotNeg => {
                editor.rotate_selected(-crate::editor::runtime::SNAP_YAW);
            }
            ToolbarAction::RotPos => {
                editor.rotate_selected(crate::editor::runtime::SNAP_YAW);
            }
            ToolbarAction::ScaleUp => {
                editor.scale_selected(1.15);
            }
            ToolbarAction::ScaleDown => {
                editor.scale_selected(1.0 / 1.15);
            }
            ToolbarAction::Delete => {
                editor.delete_selected();
            }
        }
    }

    pub(crate) fn draw_cq_editor_frame(&mut self, frame_dt: f32) -> bool {
        let (Some(renderer), Some(editor)) = (self.renderer.as_mut(), self.cq_editor.as_mut())
        else {
            return false;
        };
        if !editor.active {
            return false;
        }
        let dt = frame_dt.clamp(0.0, 0.1);
        // Hammer-style camera: hold RMB to mouselook!
        if self.cq_editor_rmb {
            let (dx, dy) = self.input.mouse_delta;
            if dx != 0.0 || dy != 0.0 {
                editor.camera.look(dx, dy);
            }
        }
        let axis = |positive: bool, negative: bool| {
            if positive {
                1.0
            } else if negative {
                -1.0
            } else {
                0.0
            }
        };
        let forward = axis(
            self.input.is_key_down(KeyCode::KeyW),
            self.input.is_key_down(KeyCode::KeyS),
        );
        let right = axis(
            self.input.is_key_down(KeyCode::KeyD),
            self.input.is_key_down(KeyCode::KeyA),
        );
        let up = axis(
            self.input.is_key_down(KeyCode::Space) || self.input.is_key_down(KeyCode::KeyE),
            self.input.is_key_down(KeyCode::KeyC) || self.input.is_key_down(KeyCode::KeyQ),
        );
        let fast = self.input.is_key_down(KeyCode::ShiftLeft)
            || self.input.is_key_down(KeyCode::ShiftRight);
        editor.camera.fly(forward, right, up, dt, fast);

        let (w, h) = renderer.render_size();
        let aspect = w as f32 / h.max(1) as f32;
        let (view, proj) = editor.camera.view_proj(aspect);
        let cam = CameraParams {
            pos: editor.camera.pos,
            view,
            proj,
        };

        // Render the REAL textured CQ world (buildings, roads, ground, facades, monument, Hongyadong)!
        let mut world_draws = Vec::with_capacity(2048);
        if let Some(map) = self.map.as_ref() {
            map.append_world_draws(&self.destruction, &self.physics, &mut world_draws);
        }
        if let Some(city) = &self.city_map {
            city.append_world_draws(&mut world_draws);
        }
        // Layer crisp colored marker overlays for placed props, spawns, ground sculpts, heroes
        world_draws.extend(editor.textured_overlay_draws(self.editor_mesh, self.editor_material));

        // Transform the REAL textured 3D building/landmark meshes LIVE when an entity moves/rotates!
        let moved: Vec<(Vec3, f32, Vec3, Vec3, f32, Mat4)> = editor
            .entities
            .values()
            .filter(|e| {
                (e.pos - e.orig_pos).length_squared() > 1e-4 || (e.yaw - e.orig_yaw).abs() > 1e-4
            })
            .map(|e| {
                let d_yaw = e.yaw - e.orig_yaw;
                let t_delta = Mat4::from_translation(e.pos)
                    * Mat4::from_rotation_y(d_yaw)
                    * Mat4::from_translation(-e.orig_pos);
                (e.orig_pos, e.orig_yaw, e.orig_size, e.pos, e.yaw, t_delta)
            })
            .collect();
        if !moved.is_empty() {
            for draw in &mut world_draws {
                if draw.mesh_id == self.editor_mesh {
                    continue;
                }
                let Some(mesh) = renderer.meshes.get(draw.mesh_id) else {
                    continue;
                };
                // Skip huge city ground/road slabs — only move actual building & landmark pieces.
                if mesh.bound_radius > 95.0 {
                    continue;
                }
                let bc = mesh.bound_center;
                for (orig_pos, orig_yaw, orig_size, _, _, t_delta) in &moved {
                    let (sy, cy) = orig_yaw.sin_cos();
                    let rx = Vec3::new(cy, 0.0, sy);
                    let rz = Vec3::new(-sy, 0.0, cy);
                    let rel = bc - *orig_pos;
                    let lx = rel.dot(rx).abs();
                    let lz = rel.dot(rz).abs();
                    let pad = 6.0;
                    if lx <= orig_size.x.max(4.0) * 0.5 + pad
                        && lz <= orig_size.z.max(4.0) * 0.5 + pad
                        && rel.y >= -12.0
                        && rel.y <= orig_size.y.max(8.0) + 18.0
                    {
                        draw.model = *t_delta * draw.model;
                        break;
                    }
                }
            }
        }

        // Build Hammer-style clickable top toolbar & bottom inspector bar
        renderer.hud.clear();
        let layout = UiLayout::new(w, h, renderer.ctx.dpi_scale, self.settings.ui_scale);
        let px = |v: f32| layout.px(v);
        let font_px = px(12.5);
        let sx = w as f32 / renderer.ctx.size.0.max(1) as f32;
        let sy = h as f32 / renderer.ctx.size.1.max(1) as f32;
        let (mx, my) = (self.cursor_px.0 * sx, self.cursor_px.1 * sy);

        // Highlight hovered or actively dragged gizmo handle!
        let active_handle = self
            .cq_drag_handle
            .or_else(|| editor.hit_gizmo_handle((mx, my), w as f32, h as f32));

        // Draw crisp 3D selection gizmo (outer wireframe box + RGB 3-axis mover + X/Y circular rotators)
        // FIRST so top/bottom toolbar panels stay cleanly layered on top of it!
        if let Some(ent) = editor.selected() {
            let vp = proj * view;
            let project = |wp: Vec3| -> Option<(f32, f32)> {
                let clip = vp * glam::Vec4::new(wp.x, wp.y, wp.z, 1.0);
                if clip.w <= 0.1 {
                    return None;
                }
                let ndc = clip.truncate() / clip.w;
                Some((
                    (ndc.x * 0.5 + 0.5) * w as f32,
                    (0.5 - ndc.y * 0.5) * h as f32,
                ))
            };
            let draw_seg = |hud: &mut engine_render::hud::Hud2d,
                            a: Vec3,
                            b: Vec3,
                            thick: f32,
                            col: [f32; 4]| {
                if let (Some((x0, y0)), Some((x1, y1))) = (project(a), project(b)) {
                    hud.push_line(x0, y0, x1, y1, thick, col);
                }
            };

            // 1. Outer oriented wireframe bounding box (12 edges)
            let c = crate::editor::cq_editor::CqEditorRuntime::obb_corners(ent);
            let wire_col = [1.0, 0.88, 0.16, 0.96];
            let edges: [(usize, usize); 12] = [
                (0, 1),
                (1, 2),
                (2, 3),
                (3, 0),
                (4, 5),
                (5, 6),
                (6, 7),
                (7, 4),
                (0, 4),
                (1, 5),
                (2, 6),
                (3, 7),
            ];
            for (i0, i1) in edges {
                draw_seg(&mut renderer.hud, c[i0], c[i1], px(2.0), wire_col);
            }

            // 2. RGB 3-axis mover arrows originating at entity center
            let gizmo_origin = (c[0] + c[6]) * 0.5;
            let dist = (gizmo_origin - editor.camera.pos).length().max(10.0);
            let axis_len = (dist * 0.18).clamp(8.0, 32.0);
            let head_len = axis_len * 0.22;
            let head_w = axis_len * 0.08;
            let hi = [1.0, 0.96, 0.42, 1.0];
            let axes = [
                (
                    Vec3::X,
                    Vec3::Y,
                    [1.0, 0.22, 0.20, 1.0],
                    "X",
                    crate::editor::cq_editor::GizmoHandle::MoveX,
                ),
                (
                    Vec3::Y,
                    Vec3::X,
                    [0.22, 0.96, 0.36, 1.0],
                    "Y",
                    crate::editor::cq_editor::GizmoHandle::MoveY,
                ),
                (
                    Vec3::Z,
                    Vec3::Y,
                    [0.24, 0.58, 1.0, 1.0],
                    "Z",
                    crate::editor::cq_editor::GizmoHandle::MoveZ,
                ),
            ];
            for (dir, perp, base_col, lbl, handle) in axes {
                let hot = active_handle == Some(handle);
                let col = if hot { hi } else { base_col };
                let th = if hot { px(5.0) } else { px(3.4) };
                let tip = gizmo_origin + dir * axis_len;
                draw_seg(&mut renderer.hud, gizmo_origin, tip, th, col);
                let back = tip - dir * head_len;
                draw_seg(&mut renderer.hud, tip, back + perp * head_w, th * 0.8, col);
                draw_seg(&mut renderer.hud, tip, back - perp * head_w, th * 0.8, col);
                if let Some((lx, ly)) = project(tip + dir * (axis_len * 0.14)) {
                    renderer
                        .hud
                        .push_text(lx - px(4.0), ly - px(6.0), px(12.5), lbl, col);
                }
            }

            // 3. Circular rotator rings on X (YZ plane, red) and Y (XZ plane, green) axes only
            let ring_r = axis_len * 0.72;
            let segs = 36usize;
            let rx_hot = active_handle == Some(crate::editor::cq_editor::GizmoHandle::RotX);
            let ry_hot = active_handle == Some(crate::editor::cq_editor::GizmoHandle::RotY);
            let rx_col = if rx_hot { hi } else { [1.0, 0.25, 0.22, 0.85] };
            let ry_col = if ry_hot { hi } else { [0.22, 0.96, 0.36, 0.95] };
            let rx_th = if rx_hot { px(4.0) } else { px(2.2) };
            let ry_th = if ry_hot { px(4.4) } else { px(2.6) };
            for i in 0..segs {
                let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
                let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
                let (s0, c0) = a0.sin_cos();
                let (s1, c1) = a1.sin_cos();
                // X-axis circular rotator (YZ plane)
                let x0 = gizmo_origin + Vec3::new(0.0, s0 * ring_r, c0 * ring_r);
                let x1 = gizmo_origin + Vec3::new(0.0, s1 * ring_r, c1 * ring_r);
                draw_seg(&mut renderer.hud, x0, x1, rx_th, rx_col);
                // Y-axis circular rotator (XZ plane / yaw)
                let y0 = gizmo_origin + Vec3::new(c0 * ring_r, 0.0, s0 * ring_r);
                let y1 = gizmo_origin + Vec3::new(c1 * ring_r, 0.0, s1 * ring_r);
                draw_seg(&mut renderer.hud, y0, y1, ry_th, ry_col);
            }
        }

        // Top toolbar background strip
        let bar_h = px(44.0);
        renderer
            .hud
            .push_rect(0.0, 0.0, w as f32, bar_h, [0.06, 0.07, 0.09, 0.92]);
        renderer
            .hud
            .push_rect(0.0, bar_h - 1.0, w as f32, 1.0, [0.35, 0.38, 0.44, 0.85]);

        let buttons = editor.toolbar_buttons(w as f32, px);
        for btn in &buttons {
            let hover = btn.hit(mx, my);
            let bg = if btn.active {
                [0.88, 0.62, 0.14, 0.96]
            } else if hover {
                [0.24, 0.28, 0.34, 0.95]
            } else {
                [0.13, 0.15, 0.19, 0.92]
            };
            let fg = if btn.active {
                [0.05, 0.05, 0.06, 1.0]
            } else {
                [0.92, 0.94, 0.96, 1.0]
            };
            renderer.hud.push_rect(btn.x, btn.y, btn.w, btn.h, bg);
            renderer
                .hud
                .push_text(btn.x + px(7.0), btn.y + px(7.0), font_px, btn.label, fg);
        }
        // Preset readout right below the top bar
        let preset_txt = format!(
            "preset: {} | RMB look | MMB/Space+LMB pan | Scroll zoom | Drag RGB arrows/rings | F5 save | F1 play",
            editor.current_preset(),
        );
        renderer
            .hud
            .push_rect(0.0, bar_h, w as f32, px(22.0), [0.05, 0.06, 0.08, 0.72]);
        renderer.hud.push_text(
            px(10.0),
            bar_h + px(4.0),
            px(11.5),
            &preset_txt,
            [0.82, 0.87, 0.94, 0.95],
        );

        // Bottom inspector bar
        let foot_h = px(66.0);
        let foot_y = h as f32 - foot_h;
        renderer
            .hud
            .push_rect(0.0, foot_y, w as f32, foot_h, [0.06, 0.07, 0.09, 0.90]);
        renderer
            .hud
            .push_rect(0.0, foot_y, w as f32, 1.0, [0.35, 0.38, 0.44, 0.85]);

        let info_line = if let Some(ent) = editor.selected() {
            format!(
                "SELECTED: {}  [{}]  {}  pos=({:.1}, {:.1}, {:.1})  yaw={:.0}deg  size=({:.1}, {:.1}, {:.1})   |   {}",
                ent.id,
                ent.kind.label(),
                ent.preset,
                ent.pos.x,
                ent.pos.y,
                ent.pos.z,
                ent.yaw.to_degrees(),
                ent.size.x,
                ent.size.y,
                ent.size.z,
                if editor.dirty { "*UNSAVED*" } else { "saved" },
            )
        } else {
            format!(
                "NO SELECTION ({} entities, {})  —  click any building/prop/spawn or pick a tool above",
                editor.entities.len(),
                if editor.dirty { "*UNSAVED*" } else { "saved" },
            )
        };
        renderer.hud.push_text(
            px(10.0),
            foot_y + px(7.0),
            px(12.0),
            &info_line,
            [1.0, 0.90, 0.45, 1.0],
        );

        let ibtns = editor.inspector_buttons(h as f32, px);
        for btn in &ibtns {
            let hover = btn.hit(mx, my);
            let is_del = matches!(btn.action, crate::editor::cq_editor::ToolbarAction::Delete);
            let bg = if is_del {
                if hover {
                    [0.85, 0.24, 0.22, 0.95]
                } else {
                    [0.52, 0.16, 0.15, 0.92]
                }
            } else if hover {
                [0.24, 0.28, 0.34, 0.95]
            } else {
                [0.14, 0.16, 0.20, 0.92]
            };
            renderer.hud.push_rect(btn.x, btn.y, btn.w, btn.h, bg);
            renderer.hud.push_text(
                btn.x + px(6.0),
                btn.y + px(6.0),
                px(11.5),
                btn.label,
                [0.94, 0.95, 0.97, 1.0],
            );
        }

        let frame = FrameParams {
            time: self.timestep.total_sim_time,
            dt: frame_dt,
            flash_alpha: 0.0,
            damage_vignette: 0.0,
            indoor_factor: 0.0,
            bullet_time: 0.0,
            player_shadow: None,
            fx: FrameFx::default(),
        };
        if let Some(path) = self.screenshot_path.clone() {
            self.warmup_frames += 1;
            if self.warmup_frames >= 6 {
                renderer.capture_frame_png(
                    &cam,
                    &frame,
                    &self.occluders_scratch,
                    &[],
                    &world_draws,
                    &[],
                    std::path::Path::new(&path),
                );
                println!(
                    "[editor-cq-capture] textured_draws={} entities={} sel={:?}",
                    world_draws.len(),
                    editor.entities.len(),
                    editor.selection,
                );
                return true;
            }
        }
        renderer.render_frame(
            &cam,
            &frame,
            &self.occluders_scratch,
            &[],
            &world_draws,
            &[],
        );
        self.last_draw_counts = (renderer.stats.world_draws, renderer.stats.visible_draws);
        false
    }

    pub(crate) fn handle_cq_editor_key(&mut self, code: KeyCode) {
        if matches!(code, KeyCode::F1 | KeyCode::Escape) && self.cq_editor_requested {
            self.close_editor();
            return;
        }
        let ctrl = self.input.is_key_down(KeyCode::ControlLeft)
            || self.input.is_key_down(KeyCode::ControlRight)
            || self.input.is_key_down(KeyCode::SuperLeft)
            || self.input.is_key_down(KeyCode::SuperRight);
        let Some(editor) = self.cq_editor.as_mut() else {
            return;
        };
        let step = editor.snap_meters.max(1.0);
        match code {
            KeyCode::KeyV => editor.set_select_tool(),
            KeyCode::Digit1 => {
                editor.set_place_kind(crate::editor::cq_editor::CqEditKind::Building)
            }
            KeyCode::Digit2 => {
                editor.set_place_kind(crate::editor::cq_editor::CqEditKind::GroundHeight)
            }
            KeyCode::Digit3 => editor.set_place_kind(crate::editor::cq_editor::CqEditKind::Prop),
            KeyCode::Digit4 => {
                editor.set_place_kind(crate::editor::cq_editor::CqEditKind::VehicleSpawn)
            }
            KeyCode::Digit5 => {
                editor.set_place_kind(crate::editor::cq_editor::CqEditKind::CharacterSpawn)
            }
            KeyCode::Digit6 => {
                editor.set_place_kind(crate::editor::cq_editor::CqEditKind::CustomHero)
            }
            KeyCode::KeyX => editor.cycle_palette(),
            KeyCode::KeyG => {
                if editor.snap_meters > 0.0 {
                    editor.snap_meters = 0.0;
                    editor.snap_yaw = 0.0;
                    editor.poke_status("grid snap OFF");
                } else {
                    editor.snap_meters = crate::editor::runtime::SNAP_METERS;
                    editor.snap_yaw = crate::editor::runtime::SNAP_YAW;
                    editor.poke_status("grid snap ON (0.5 m / 15 deg)");
                }
            }
            KeyCode::KeyO => {
                editor.camera.ortho = !editor.camera.ortho;
                editor.poke_status(if editor.camera.ortho {
                    "top-down orthographic"
                } else {
                    "perspective fly"
                });
            }
            KeyCode::Tab => {
                editor.select_next();
            }
            KeyCode::Delete | KeyCode::Backspace => {
                editor.delete_selected();
            }
            KeyCode::F5 => match editor.save_all() {
                Ok(msg) => println!("[editor-cq] {msg}"),
                Err(err) => {
                    eprintln!("[editor-cq] save failed: {err}");
                    editor.poke_status(format!("save FAILED: {err}"));
                }
            },
            KeyCode::KeyS if ctrl => match editor.save_all() {
                Ok(msg) => println!("[editor-cq] {msg}"),
                Err(err) => {
                    eprintln!("[editor-cq] save failed: {err}");
                    editor.poke_status(format!("save FAILED: {err}"));
                }
            },
            KeyCode::F6 => match crate::editor::cq_editor::CqEditorRuntime::load() {
                Ok(fresh) => {
                    *editor = fresh;
                    editor.poke_status("reloaded from disk");
                }
                Err(err) => editor.poke_status(format!("reload FAILED: {err}")),
            },
            KeyCode::KeyZ if ctrl => {
                editor.undo();
            }
            KeyCode::KeyY if ctrl => {
                editor.redo();
            }
            KeyCode::ArrowUp => {
                let forward = Vec3::new(-editor.camera.yaw.sin(), 0.0, -editor.camera.yaw.cos());
                editor.nudge_selected(forward * step);
            }
            KeyCode::ArrowDown => {
                let forward = Vec3::new(-editor.camera.yaw.sin(), 0.0, -editor.camera.yaw.cos());
                editor.nudge_selected(-forward * step);
            }
            KeyCode::ArrowRight => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(right * step);
            }
            KeyCode::ArrowLeft => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(-right * step);
            }
            KeyCode::PageUp => {
                editor.nudge_selected(Vec3::Y * step);
            }
            KeyCode::PageDown => {
                editor.nudge_selected(Vec3::NEG_Y * step);
            }
            KeyCode::BracketRight => {
                editor.rotate_selected(crate::editor::runtime::SNAP_YAW);
            }
            KeyCode::BracketLeft => {
                editor.rotate_selected(-crate::editor::runtime::SNAP_YAW);
            }
            KeyCode::Equal => {
                editor.scale_selected(1.15);
            }
            KeyCode::Minus => {
                editor.scale_selected(1.0 / 1.15);
            }
            _ => {}
        }
    }

    pub(crate) fn handle_editor_key(&mut self, code: KeyCode) {
        if self.cq_editor.as_ref().is_some_and(|e| e.active) {
            self.handle_cq_editor_key(code);
            return;
        }
        if matches!(code, KeyCode::F1 | KeyCode::Escape) && self.editor_requested {
            self.close_editor();
            return;
        }
        let aspect = self
            .renderer
            .as_ref()
            .map(|renderer| {
                let (w, h) = renderer.render_size();
                w as f32 / h.max(1) as f32
            })
            .unwrap_or(1.0);
        let ctrl = self.input.is_key_down(KeyCode::ControlLeft)
            || self.input.is_key_down(KeyCode::ControlRight);
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        match code {
            KeyCode::KeyG => {
                if editor.snap_meters > 0.0 {
                    editor.snap_meters = 0.0;
                    editor.snap_yaw = 0.0;
                } else {
                    editor.snap_meters = crate::editor::runtime::SNAP_METERS;
                    editor.snap_yaw = crate::editor::runtime::SNAP_YAW;
                }
                editor.poke_status("grid snap toggled");
            }
            KeyCode::KeyO => {
                editor.camera.ortho = !editor.camera.ortho;
                editor.poke_status(if editor.camera.ortho {
                    "top-down orthographic"
                } else {
                    "perspective fly"
                });
            }
            KeyCode::Tab => {
                editor.select_next();
            }
            KeyCode::KeyP => {
                editor.place_under_crosshair(aspect);
            }
            KeyCode::Delete | KeyCode::Backspace => {
                editor.delete_selected();
            }
            KeyCode::KeyX => editor.cycle_palette(),
            KeyCode::Digit1 => editor.set_place_kind(crate::editor::EntityKind::Building),
            KeyCode::Digit2 => editor.set_place_kind(crate::editor::EntityKind::Walkway),
            KeyCode::Digit3 => editor.set_place_kind(crate::editor::EntityKind::Roadway),
            KeyCode::Digit4 => editor.set_place_kind(crate::editor::EntityKind::ParkedCar),
            KeyCode::Digit5 => editor.set_place_kind(crate::editor::EntityKind::CohortAnchor),
            KeyCode::F5 => {
                let report = editor.save_and_regenerate();
                println!("[editor] save+regen: {}", report.lines.join(" | "));
            }
            KeyCode::F6 => {
                if let Err(err) = editor.reload() {
                    editor.poke_status(&format!("reload failed: {err}"));
                }
            }
            KeyCode::F8 => {
                let report = editor.regenerate();
                println!("[editor] regen: {}", report.lines.join(" | "));
            }
            KeyCode::KeyZ if ctrl => {
                editor.undo();
            }
            KeyCode::KeyY if ctrl => {
                editor.redo();
            }
            KeyCode::KeyW if ctrl => {
                let forward = Vec3::new(-editor.camera.yaw.sin(), 0.0, -editor.camera.yaw.cos());
                editor.nudge_selected(forward * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyS if ctrl => {
                let forward = Vec3::new(-editor.camera.yaw.sin(), 0.0, -editor.camera.yaw.cos());
                editor.nudge_selected(-forward * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyD if ctrl => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(right * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyA if ctrl => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(-right * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyE if ctrl => {
                editor.nudge_selected(Vec3::Y * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyQ if ctrl => {
                editor.nudge_selected(Vec3::NEG_Y * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyR if ctrl => {
                editor.rotate_selected(crate::editor::runtime::SNAP_YAW);
            }
            KeyCode::KeyF if ctrl => {
                editor.rotate_selected(-crate::editor::runtime::SNAP_YAW);
            }
            KeyCode::Equal if ctrl => {
                editor.scale_selected(1.1);
            }
            KeyCode::Minus if ctrl => {
                editor.scale_selected(1.0 / 1.1);
            }
            _ => {}
        }
    }
}

/// Splits one editor HUD line at spaces so it fits `max_chars`.
///
/// The help block is a single long line; without wrapping it runs past the
/// inspector panel and off the screen edge in small windows.
pub(crate) fn wrap_editor_line(line: &str, max_chars: usize) -> Vec<String> {
    if line.chars().count() <= max_chars {
        return vec![line.to_string()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    for word in line.split(' ') {
        let extra = usize::from(!current.is_empty());
        if !current.is_empty() && current.chars().count() + word.chars().count() + extra > max_chars
        {
            out.push(current);
            current = String::new();
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}
