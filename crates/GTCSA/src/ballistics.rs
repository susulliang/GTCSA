use crate::bots::Bot;
use crate::map_de_snow::MapAssets;
use crate::net_client::NetClient;
use crate::player::{HitmarkerState, LocalPlayer, local_hit_part};
use crate::remote_players::{REMOTE_COLLIDER_ID_OFFSET, RemotePlayer};
use crate::weapons::{WeaponKind, WeaponMods};
use engine_audio::{AudioSystem, SoundId};
use engine_core::MaterialKind;
use engine_physics::world::ColliderKind;
use engine_physics::{DestructionSystem, HybridPhysicsWorld, cast_ray};
use engine_render::gi::DynamicGiSystem;
use engine_render::volumetrics::VolumetricSystem;
use engine_render::{DrawCmd, LocalLightGpu};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;

pub struct ActiveBullet {
    pub pos: Vec3,
    pub prev_pos: Vec3,
    pub trail: Vec<Vec3>,
    pub vel: Vec3,
    pub damage: f32,
    pub struct_damage: f32,
    pub carve_radius: f32,
    pub armor_pen: f32,
    pub pen_energy: f32,
    pub shooter_is_player: bool,
    pub weapon_name: &'static str,
    pub ttl: f32,
    pub whizzed: bool,
}

pub struct ImpactParticle {
    pub pos: Vec3,
    pub vel: Vec3,
    pub color: Vec3,
    pub size: f32,
    pub ttl: f32,
}

pub struct BulletHoleDecal {
    pub pos: Vec3,
    pub normal: Vec3,
    pub roll: f32,
    pub size: f32,
    pub material: MaterialKind,
    pub ttl: f32,
}

const MAX_BULLET_DECALS: usize = 160;

pub struct BallisticsSystem {
    pub bullets: Vec<ActiveBullet>,
    pub particles: Vec<ImpactParticle>,
    pub decals: Vec<BulletHoleDecal>,
    pub muzzle_lights: Vec<(Vec3, f32)>, // (pos, ttl)
    decal_seq: u32,
}

impl BallisticsSystem {
    pub fn new() -> Self {
        Self {
            bullets: Vec::new(),
            particles: Vec::new(),
            decals: Vec::new(),
            muzzle_lights: Vec::new(),
            decal_seq: 0,
        }
    }

    pub fn spawn_bullet_hole(
        &mut self,
        pos: Vec3,
        normal: Vec3,
        material: MaterialKind,
        size: f32,
    ) {
        if matches!(
            material,
            MaterialKind::Flesh | MaterialKind::Glass | MaterialKind::Snow
        ) {
            return;
        }
        let n = normal.normalize_or_zero();
        if n.length_squared() < 0.1 {
            return;
        }
        if self
            .decals
            .iter()
            .any(|d| d.pos.distance_squared(pos) < 0.025 * 0.025)
        {
            return;
        }
        if self.decals.len() >= MAX_BULLET_DECALS {
            self.decals.remove(0);
        }
        self.decal_seq = self.decal_seq.wrapping_add(1);
        let bias = 0.006 + (self.decal_seq % 8) as f32 * 0.0005;
        let roll = (self.decal_seq as f32 * 2.39996) % std::f32::consts::TAU;
        self.decals.push(BulletHoleDecal {
            pos: pos + n * bias,
            normal: n,
            roll,
            size,
            material,
            ttl: 45.0,
        });
    }

    pub fn spawn_bullet(
        &mut self,
        origin: Vec3,
        dir: Vec3,
        weapon: WeaponKind,
        shooter_is_player: bool,
    ) {
        self.spawn_bullet_mods(
            origin,
            dir,
            weapon,
            WeaponMods::default(),
            shooter_is_player,
        );
    }

    /// Boss variants hit harder than rank-and-file grunts.
    pub fn spawn_bullet_scaled(
        &mut self,
        origin: Vec3,
        dir: Vec3,
        weapon: WeaponKind,
        damage_scale: f32,
        shooter_is_player: bool,
    ) {
        self.spawn_bullet_core(
            origin,
            dir,
            weapon,
            WeaponMods::default(),
            damage_scale,
            shooter_is_player,
        );
    }

    /// Spawns a round with the firing weapon's attachments baked in: AP rounds
    /// trade raw damage for penetration, a suppressor slightly softens impact.
    pub fn spawn_bullet_mods(
        &mut self,
        origin: Vec3,
        dir: Vec3,
        weapon: WeaponKind,
        mods: WeaponMods,
        shooter_is_player: bool,
    ) {
        self.spawn_bullet_core(origin, dir, weapon, mods, 1.0, shooter_is_player);
    }

    fn spawn_bullet_core(
        &mut self,
        origin: Vec3,
        dir: Vec3,
        weapon: WeaponKind,
        mods: WeaponMods,
        damage_scale: f32,
        shooter_is_player: bool,
    ) {
        let spec = weapon.spec();
        if spec.muzzle_speed <= 0.0 {
            return;
        }
        let mut damage = spec.damage * damage_scale;
        let mut struct_damage = spec.struct_damage;
        let mut armor_pen = spec.armor_pen;
        let mut pen_energy = spec.penetration_power;
        if mods.suppressor {
            damage *= 0.94;
        }
        if mods.ap_rounds {
            armor_pen = 1.0;
            pen_energy += 0.6;
            damage *= 0.90;
            struct_damage *= 1.05;
        }
        self.bullets.push(ActiveBullet {
            pos: origin,
            prev_pos: origin,
            trail: vec![origin],
            vel: dir.normalize() * spec.muzzle_speed,
            damage,
            struct_damage,
            carve_radius: spec.carve_radius,
            armor_pen,
            pen_energy,
            shooter_is_player,
            weapon_name: spec.name,
            ttl: 2.2,
            whizzed: false,
        });
        self.muzzle_lights.push((origin + dir * 0.4, 0.06));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        physics: &mut HybridPhysicsWorld,
        destruction: &mut DestructionSystem,
        volumetrics: &mut VolumetricSystem,
        gi: &mut DynamicGiSystem,
        audio: &mut AudioSystem,
        player: &mut LocalPlayer,
        bots: &mut [Bot],
        remotes: &mut HashMap<u32, RemotePlayer>,
        net: Option<&NetClient>,
        killfeed: &mut Vec<(String, f32)>,
        dt: f32,
    ) {
        for ml in &mut self.muzzle_lights {
            ml.1 -= dt;
        }
        self.muzzle_lights.retain(|m| m.1 > 0.0);
        let mut b_hole_queue: Vec<(Vec3, Vec3, MaterialKind, f32)> = Vec::new();

        let mut i = 0;
        while i < self.bullets.len() {
            let b = &mut self.bullets[i];
            b.ttl -= dt;
            if b.ttl <= 0.0 {
                self.bullets.swap_remove(i);
                continue;
            }
            b.prev_pos = b.pos;
            b.vel.y -= 2.2 * dt; // subtle bullet drop
            b.vel *= (1.0 - 0.14 * dt).max(0.5); // aerodynamic drag
            let next_pos = b.pos + b.vel * dt;
            b.trail.push(next_pos);
            if b.trail.len() > 6 {
                b.trail.remove(0);
            }
            let seg = next_pos - b.prev_pos;
            let seg_len = seg.length();
            if seg_len < 1e-4 {
                i += 1;
                continue;
            }
            let dir = seg / seg_len;

            // Carve transient tunnel through volumetric smoke!
            volumetrics.carve_segment(b.prev_pos, next_pos, 0.45);

            // Supersonic whiz audio near player camera for enemy bullets
            if !b.shooter_is_player && !b.whizzed {
                let d_cam = b.pos.distance(player.controller.eye_pos());
                if d_cam < 3.2 {
                    b.whizzed = true;
                    audio.play_3d(SoundId::BulletWhiz, b.pos, -4.0);
                }
            }

            // Check direct hit on local player from bot bullets using the
            // localized body-part model (head/thorax/stomach/arms/legs).
            if !b.shooter_is_player && player.hp > 0.0 {
                let crouch = player.controller.crouch_t;
                if let Some(part) =
                    local_hit_part(b.prev_pos, next_pos, player.controller.pos, crouch)
                {
                    let head_center = player.controller.pos + Vec3::Y * (1.56 - crouch * 0.40);
                    let body_center = player.controller.pos + Vec3::Y * (1.05 - crouch * 0.25);
                    let is_head = part == crate::player::BodyPart::Head;
                    if is_head && player.try_helmet_ricochet(b.armor_pen) {
                        push_sparks(
                            &mut self.particles,
                            head_center,
                            Vec3::new(1.6, 1.35, 0.55),
                            10,
                        );
                        audio.play_2d(SoundId::HelmetDink, -3.0);
                        audio.trigger_tinnitus(3.0);
                        self.bullets.swap_remove(i);
                        continue;
                    }
                    let _ = player.apply_hit(b.damage * 0.45, b.prev_pos, part, b.armor_pen);
                    let spark_pos = if is_head { head_center } else { body_center };
                    push_sparks(&mut self.particles, spark_pos, Vec3::new(0.8, 0.1, 0.1), 6);
                    self.bullets.swap_remove(i);
                    continue;
                }
            }

            // Swept physics raycast against static world, destructibles, and bot hitboxes
            if let Some(hit) = cast_ray(physics, b.prev_pos, dir, seg_len, true) {
                match hit.tag.kind {
                    ColliderKind::BotHead | ColliderKind::BotBody if b.shooter_is_player => {
                        let headshot = hit.tag.kind == ColliderKind::BotHead;
                        if hit.tag.id >= REMOTE_COLLIDER_ID_OFFSET {
                            let remote_id = hit.tag.id - REMOTE_COLLIDER_ID_OFFSET;
                            if let Some(rp) = remotes.get_mut(&remote_id) {
                                if rp.hp > 0.0 {
                                    let mult = if headshot { 3.8 } else { 1.0 };
                                    let armor_red = if headshot { 0.30 } else { 0.50 };
                                    let dmg = b.damage
                                        * mult
                                        * (1.0 - armor_red * (1.0 - b.armor_pen * 0.5));
                                    rp.hp = (rp.hp - dmg).max(0.0);
                                    let killed = rp.hp <= 0.0;
                                    if killed {
                                        player.kills += 1;
                                        player.money = (player.money + 300).min(16000);
                                        killfeed.push((
                                            format!(
                                                "YOU [{}] {}{}",
                                                b.weapon_name,
                                                rp.name,
                                                if headshot { " HS!" } else { "" }
                                            ),
                                            5.0,
                                        ));
                                    }
                                    if let Some(nc) = net {
                                        nc.send_hit(remote_id, dmg, headshot, killed);
                                    }
                                    player.hitmarker = Some(HitmarkerState {
                                        timer: 0.24,
                                        headshot,
                                        armored: true,
                                        killed,
                                    });
                                    audio.play_2d(
                                        if headshot {
                                            SoundId::HitmarkerHead
                                        } else {
                                            SoundId::HitmarkerBody
                                        },
                                        -3.0,
                                    );
                                    self.spawn_sparks_hit(
                                        &hit.pos,
                                        Vec3::new(0.95, 0.12, 0.12),
                                        10,
                                    );
                                }
                            }
                            self.bullets.swap_remove(i);
                            continue;
                        }
                        if let Some(bot) = bots.get_mut(hit.tag.id as usize) {
                            if bot.alive {
                                let armored = if headshot {
                                    bot.has_helmet
                                } else {
                                    bot.armor > 0.0
                                };
                                let mult = if headshot { 3.8 } else { 1.0 };
                                let pen = if armored { b.armor_pen } else { 1.0 };
                                let dmg = b.damage * mult * pen;
                                bot.hp -= dmg;
                                bot.flinch_timer = 0.18;
                                let killed = bot.hp <= 0.0;
                                bot.apply_hit_dismemberment(
                                    physics,
                                    destruction,
                                    hit.pos,
                                    dir,
                                    headshot,
                                    killed,
                                );
                                if killed {
                                    bot.alive = false;
                                    bot.sync_colliders(physics);
                                    player.kills += 1;
                                    player.money = (player.money + 300).min(16000);
                                    killfeed.push((
                                        format!(
                                            "YOU [{}] {}{}",
                                            b.weapon_name,
                                            bot.name,
                                            if headshot { " HS!" } else { "" }
                                        ),
                                        5.0,
                                    ));
                                }
                                player.hitmarker = Some(HitmarkerState {
                                    timer: 0.24,
                                    headshot,
                                    armored,
                                    killed,
                                });
                                if headshot && armored {
                                    audio.play_2d(SoundId::HelmetDink, -2.0);
                                } else if headshot {
                                    audio.play_2d(SoundId::HitmarkerHead, -2.0);
                                } else {
                                    audio.play_2d(SoundId::HitmarkerBody, -4.0);
                                }
                                self.spawn_sparks_hit(&hit.pos, Vec3::new(0.95, 0.12, 0.12), 10);
                            }
                        }
                        self.bullets.swap_remove(i);
                        continue;
                    }
                    ColliderKind::VoxelWall => {
                        let deep_breach = b.pen_energy >= 2.3;
                        if let Some(hit_mat) = destruction.damage_voxel_wall(
                            physics,
                            hit.tag.id,
                            hit.pos,
                            hit.normal,
                            b.carve_radius,
                            b.struct_damage,
                            deep_breach,
                            dir,
                        ) {
                            gi.invalidate_sphere(hit.pos, 4.5);
                            audio.play_3d(SoundId::WoodBreak, hit.pos, -4.0);
                            push_sparks(
                                &mut self.particles,
                                hit.pos,
                                material_particle_color(hit_mat),
                                9,
                            );
                        } else {
                            let h_pos = hit.pos;
                            let h_nrm = hit.normal;
                            let h_mat = hit.tag.material;
                            push_sparks(
                                &mut self.particles,
                                h_pos,
                                material_particle_color(h_mat),
                                6,
                            );
                            let h_sz = (b.carve_radius * 0.32).clamp(0.08, 0.14);
                            b_hole_queue.push((h_pos, h_nrm, h_mat, h_sz));
                        }
                        // Lighter bullets stop in the surface/core; strong weapons punch through when energy remains
                        let cost = hit.tag.material.props().penetration_cost_per_m * 0.55;
                        if b.pen_energy > cost {
                            b.pen_energy -= cost;
                            b.damage *= 0.65;
                            b.struct_damage *= 0.72;
                            b.pos = hit.pos + dir * 0.24;
                            i += 1;
                            continue;
                        }
                        self.bullets.swap_remove(i);
                        continue;
                    }
                    ColliderKind::FracturePiece => {
                        let broke = destruction.damage_fracture_piece(
                            physics,
                            hit.tag.id,
                            hit.pos,
                            hit.normal,
                            b.struct_damage,
                            dir,
                        );
                        if broke {
                            gi.invalidate_sphere(hit.pos, 3.5);
                            audio.play_3d(
                                if hit.tag.material == MaterialKind::Glass {
                                    SoundId::GlassBreak
                                } else {
                                    SoundId::WoodBreak
                                },
                                hit.pos,
                                -2.0,
                            );
                        } else {
                            let h_sz = (b.carve_radius * 0.30).clamp(0.08, 0.13);
                            b_hole_queue.push((hit.pos, hit.normal, hit.tag.material, h_sz));
                        }
                        push_sparks(
                            &mut self.particles,
                            hit.pos,
                            material_particle_color(hit.tag.material),
                            8,
                        );
                        // Only strong rounds pierce broken/thin prop pieces
                        let cost = hit.tag.material.props().penetration_cost_per_m * 0.75;
                        if b.pen_energy > cost {
                            b.pen_energy -= cost;
                            b.damage *= 0.72;
                            b.struct_damage *= 0.75;
                            b.pos = hit.pos + dir * 0.22;
                            i += 1;
                            continue;
                        }
                        self.bullets.swap_remove(i);
                        continue;
                    }
                    ColliderKind::DestructibleCell | ColliderKind::DestructibleProp => {
                        let mat = hit.tag.material;
                        if let Some((pos, broke_mat)) =
                            destruction.damage_collider(physics, hit.tag, b.damage * 0.9, dir)
                        {
                            gi.invalidate_sphere(pos, 5.0);
                            audio.play_3d(
                                if broke_mat == MaterialKind::Glass {
                                    SoundId::GlassBreak
                                } else {
                                    SoundId::WoodBreak
                                },
                                pos,
                                -2.0,
                            );
                        }
                        let spark_col = material_particle_color(mat);
                        push_sparks(&mut self.particles, hit.pos, spark_col, 7);

                        // Wallbang penetration through wood/glass
                        let cost = mat.props().penetration_cost_per_m * 0.45;
                        if b.pen_energy > cost {
                            b.pen_energy -= cost;
                            b.damage *= 0.65;
                            b.pos = hit.pos + dir * 0.25;
                            i += 1;
                            continue;
                        }
                        self.bullets.swap_remove(i);
                        continue;
                    }
                    ColliderKind::DestructibleWorldBatch => {
                        let mat = hit.tag.material;
                        let props = mat.props();
                        if let Some(res) = destruction.damage_mesh_batch(
                            physics,
                            hit.tag.id,
                            hit.pos,
                            hit.normal,
                            b.carve_radius,
                            b.struct_damage,
                            b.pen_energy,
                            dir,
                        ) {
                            if res.breached {
                                gi.invalidate_sphere(hit.pos, 4.0);
                            }
                            if res.smashed {
                                let sfx = match res.material {
                                    MaterialKind::Glass => SoundId::GlassBreak,
                                    MaterialKind::Metal => SoundId::BulletWhiz,
                                    _ => SoundId::WoodBreak,
                                };
                                audio.play_3d(sfx, hit.pos, if res.breached { -2.5 } else { -6.5 });
                            }
                            let p_count = match res.material {
                                MaterialKind::Sand => 10,
                                MaterialKind::Metal => {
                                    if res.breached {
                                        14
                                    } else {
                                        11
                                    }
                                }
                                MaterialKind::Glass => 12,
                                _ => 8,
                            };
                            push_sparks(
                                &mut self.particles,
                                hit.pos,
                                material_particle_color(res.material),
                                p_count,
                            );
                            if !res.breached && res.material != MaterialKind::Glass {
                                let h_sz = (b.carve_radius * 0.34).clamp(0.08, 0.14);
                                b_hole_queue.push((hit.pos, hit.normal, res.material, h_sz));
                            }

                            if res.breached {
                                let cost = props.penetration_cost_per_m * 0.45;
                                if b.pen_energy > cost {
                                    b.pen_energy -= cost;
                                    b.damage *= 0.68;
                                    b.struct_damage *= 0.72;
                                    b.pos = hit.pos + dir * 0.24;
                                    i += 1;
                                    continue;
                                }
                            } else {
                                let grazing = dir.dot(hit.normal).abs();
                                if grazing < props.ricochet_cos && b.pen_energy > 0.6 {
                                    b.vel = (dir - 2.0 * dir.dot(hit.normal) * hit.normal)
                                        * (b.vel.length() * 0.72);
                                    b.pos = hit.pos + hit.normal * 0.04;
                                    b.pen_energy *= 0.4;
                                    audio.play_3d(SoundId::BulletWhiz, hit.pos, -10.0);
                                    i += 1;
                                    continue;
                                }
                            }
                        }
                        self.bullets.swap_remove(i);
                        continue;
                    }
                    _ => {
                        let mat = hit.tag.material;
                        let props = mat.props();
                        push_sparks(
                            &mut self.particles,
                            hit.pos,
                            material_particle_color(mat),
                            6,
                        );
                        let h_sz = (b.carve_radius * 0.32).clamp(0.08, 0.14);
                        b_hole_queue.push((hit.pos, hit.normal, mat, h_sz));
                        if matches!(
                            mat,
                            MaterialKind::Wood | MaterialKind::Concrete | MaterialKind::Stone
                        ) {
                            destruction.spawn_surface_chips(
                                physics,
                                hit.pos,
                                hit.normal,
                                mat,
                                0,
                                material_particle_color(mat),
                                2,
                                0.6,
                            );
                        }

                        // Ricochet at shallow grazing angle on metal/stone
                        let grazing = dir.dot(hit.normal).abs();
                        if grazing < props.ricochet_cos && b.pen_energy > 0.6 {
                            b.vel = (dir - 2.0 * dir.dot(hit.normal) * hit.normal)
                                * (b.vel.length() * 0.72);
                            b.pos = hit.pos + hit.normal * 0.04;
                            b.pen_energy *= 0.4;
                            audio.play_3d(SoundId::BulletWhiz, hit.pos, -10.0);
                            i += 1;
                            continue;
                        }
                        self.bullets.swap_remove(i);
                        continue;
                    }
                }
            }

            b.pos = next_pos;
            i += 1;
        }

        for (hp, hn, hm, hs) in b_hole_queue {
            self.spawn_bullet_hole(hp, hn, hm, hs);
        }

        // Step impact sparks & bullet hole decals
        for p in &mut self.particles {
            p.ttl -= dt;
            p.vel.y -= 14.0 * dt;
            p.pos += p.vel * dt;
        }
        self.particles.retain(|p| p.ttl > 0.0);
        for d in &mut self.decals {
            d.ttl -= dt;
        }
        self.decals.retain(|d| d.ttl > 0.0);
    }

    pub fn spawn_sparks(&mut self, pos: Vec3, color: Vec3, count: usize) {
        push_sparks(&mut self.particles, pos, color, count);
    }

    fn spawn_sparks_hit(&mut self, pos: &Vec3, color: Vec3, count: usize) {
        push_sparks(&mut self.particles, *pos, color, count);
    }

    pub fn append_lights(&self, out: &mut Vec<LocalLightGpu>) {
        for (pos, ttl) in &self.muzzle_lights {
            out.push(LocalLightGpu {
                pos_radius: [pos.x, pos.y, pos.z, 8.5],
                color_int: [1.0, 0.72, 0.32, 6.0 * (ttl / 0.06)],
            });
        }
    }

    pub fn append_draws(&self, assets: &MapAssets, cam_pos: Vec3, out: &mut Vec<DrawCmd>) {
        for b in &self.bullets {
            let dir = b.vel.normalize_or_zero();
            let tail = b.trail.first().copied().unwrap_or(b.prev_pos);
            let seg = b.pos - tail;
            let seg_len = seg.length();
            let t_dir = if seg_len > 0.05 { seg / seg_len } else { dir };
            let rot = face_normal_quat(t_dir);
            let len = seg_len.max((b.vel.length() * 0.032).clamp(0.45, 2.4));
            let mid = b.pos - t_dir * (len * 0.5);
            out.push(DrawCmd {
                mesh_id: assets.box_mesh,
                material_id: assets.mat_tracer,
                model: Mat4::from_translation(mid)
                    * Mat4::from_quat(rot)
                    * Mat4::from_scale(Vec3::new(0.022, 0.022, len)),
                tint: Vec3::new(4.8, 2.8, 0.85),
                snow_weight: -2.0,
                cast_shadow: false,
            });
            let to_cam = (cam_pos - b.pos).normalize_or_zero();
            out.push(DrawCmd {
                mesh_id: assets.spark_quad_mesh,
                material_id: assets.mat_spark_dot,
                model: Mat4::from_translation(b.pos)
                    * Mat4::from_quat(face_normal_quat(to_cam))
                    * Mat4::from_scale(Vec3::splat(0.085)),
                tint: Vec3::new(6.0, 4.0, 1.4),
                snow_weight: -2.0,
                cast_shadow: false,
            });
        }
        for p in &self.particles {
            let to_cam = (cam_pos - p.pos).normalize_or_zero();
            let rot = face_normal_quat(to_cam);
            let life = (p.ttl / 0.35).clamp(0.15, 1.0);
            let sz = p.size * (0.45 + 0.75 * life);
            out.push(DrawCmd {
                mesh_id: assets.spark_quad_mesh,
                material_id: assets.mat_spark_dot,
                model: Mat4::from_translation(p.pos)
                    * Mat4::from_quat(rot)
                    * Mat4::from_scale(Vec3::splat(sz)),
                tint: p.color * (4.8 * life),
                snow_weight: 0.0,
                cast_shadow: false,
            });
        }
        for d in &self.decals {
            let rot = face_normal_quat(d.normal) * Quat::from_rotation_z(d.roll);
            let mat_id = match d.material {
                MaterialKind::Metal => assets.mat_hole_metal,
                MaterialKind::Wood => assets.mat_hole_wood,
                _ => assets.mat_hole_concrete,
            };
            let fade = (d.ttl / 3.0).clamp(0.0, 1.0);
            out.push(DrawCmd {
                mesh_id: assets.decal_quad_mesh,
                material_id: mat_id,
                model: Mat4::from_translation(d.pos)
                    * Mat4::from_quat(rot)
                    * Mat4::from_scale(Vec3::splat(d.size * fade)),
                tint: Vec3::ONE,
                snow_weight: -1.0,
                cast_shadow: false,
            });
        }
    }
}

fn face_normal_quat(n: Vec3) -> Quat {
    let fwd = n.normalize_or_zero();
    if fwd.length_squared() < 0.1 {
        return Quat::IDENTITY;
    }
    if fwd.dot(Vec3::Z) < -0.999 {
        Quat::from_rotation_y(std::f32::consts::PI)
    } else {
        Quat::from_rotation_arc(Vec3::Z, fwd)
    }
}

fn push_sparks(particles: &mut Vec<ImpactParticle>, pos: Vec3, color: Vec3, count: usize) {
    let seed = ((pos.x * 37.0 + pos.y * 53.0 + pos.z * 71.0).abs() * 100.0) as usize;
    for k in 0..count {
        let a = (k + seed) as f32 * 2.39996;
        let spd = 2.0 + ((k * 7 + seed) % 5) as f32 * 0.72;
        let vel = Vec3::new(
            a.cos() * spd,
            1.4 + ((k + seed) % 4) as f32 * 0.85,
            a.sin() * spd,
        );
        particles.push(ImpactParticle {
            pos,
            vel,
            color,
            size: 0.024 + ((k + seed) % 3) as f32 * 0.006,
            ttl: 0.24 + ((k * 3 + seed) % 4) as f32 * 0.04,
        });
    }
}

fn material_particle_color(m: MaterialKind) -> Vec3 {
    match m {
        MaterialKind::Snow => Vec3::new(0.95, 0.98, 1.0),
        MaterialKind::Wood => Vec3::new(0.75, 0.52, 0.3),
        MaterialKind::Glass => Vec3::new(0.75, 0.95, 1.0),
        MaterialKind::Metal => Vec3::new(1.8, 1.4, 0.5),
        MaterialKind::Sand => Vec3::new(0.82, 0.72, 0.52),
        MaterialKind::Stone => Vec3::new(0.68, 0.64, 0.56),
        _ => Vec3::new(0.65, 0.62, 0.58),
    }
}
