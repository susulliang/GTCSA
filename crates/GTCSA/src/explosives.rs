use crate::ballistics::BallisticsSystem;
use crate::bots::Bot;
use crate::map_de_snow::MapAssets;
use crate::player::{HitmarkerState, LocalPlayer};
use engine_audio::{AudioSystem, SoundId};
use engine_core::{Aabb, MaterialKind};
use engine_physics::world::{ColliderKind, ColliderTag};
use engine_physics::{DestructionSystem, HybridPhysicsWorld, RigidBodyHandle, cast_ray};
use engine_render::gi::DynamicGiSystem;
use engine_render::volumetrics::VolumetricSystem;
use engine_render::{DrawCmd, LocalLightGpu};
use glam::{Mat4, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrenadeKind {
    He,
    Smoke,
    Flash,
}

pub struct ThrownGrenade {
    pub kind: GrenadeKind,
    pub body: RigidBodyHandle,
    pub fuse: f32,
}

pub struct PlantedC4 {
    pub pos: Vec3,
    pub timer: f32,
    pub beep_accum: f32,
}

pub struct ExplosivesSystem {
    pub grenades: Vec<ThrownGrenade>,
    pub flash_lights: Vec<(Vec3, f32)>,
    pub planted_c4: Option<PlantedC4>,
}

impl ExplosivesSystem {
    pub fn new() -> Self {
        Self {
            grenades: Vec::new(),
            flash_lights: Vec::new(),
            planted_c4: None,
        }
    }

    pub fn throw(
        &mut self,
        world: &mut HybridPhysicsWorld,
        kind: GrenadeKind,
        origin: Vec3,
        dir: Vec3,
    ) {
        let vel = dir.normalize() * 17.5 + Vec3::Y * 3.8;
        let (body, _) = world.add_dynamic_sphere(
            origin,
            0.12,
            vel,
            0.48,
            ColliderTag {
                kind: ColliderKind::DynamicDebris,
                id: 0,
                material: MaterialKind::Metal,
            },
        );
        let fuse = match kind {
            GrenadeKind::He => 1.7,
            GrenadeKind::Smoke => 1.3,
            GrenadeKind::Flash => 1.4,
        };
        self.grenades.push(ThrownGrenade { kind, body, fuse });
    }

    pub fn plant_c4(&mut self, pos: Vec3) {
        if self.planted_c4.is_none() {
            self.planted_c4 = Some(PlantedC4 {
                pos,
                timer: 18.0,
                beep_accum: 0.0,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        world: &mut HybridPhysicsWorld,
        destruction: &mut DestructionSystem,
        volumetrics: &mut VolumetricSystem,
        gi: &mut DynamicGiSystem,
        ballistics: &mut BallisticsSystem,
        audio: &mut AudioSystem,
        player: &mut LocalPlayer,
        bots: &mut [Bot],
        occluders: &[Aabb],
        killfeed: &mut Vec<(String, f32)>,
        dt: f32,
    ) -> bool {
        for fl in &mut self.flash_lights {
            fl.1 -= dt;
        }
        self.flash_lights.retain(|f| f.1 > 0.0);

        let mut i = 0;
        while i < self.grenades.len() {
            self.grenades[i].fuse -= dt;
            if self.grenades[i].fuse <= 0.0 {
                let g = self.grenades.swap_remove(i);
                let pos = world
                    .body_transform(g.body)
                    .map(|(p, _)| p)
                    .unwrap_or(Vec3::ZERO);
                world.remove_body(g.body);

                match g.kind {
                    GrenadeKind::He => {
                        detonate_blast(
                            pos,
                            8.5,
                            115.0,
                            world,
                            destruction,
                            volumetrics,
                            gi,
                            ballistics,
                            audio,
                            player,
                            bots,
                            killfeed,
                        );
                        self.flash_lights.push((pos + Vec3::Y * 0.4, 0.35));
                    }
                    GrenadeKind::Smoke => {
                        volumetrics.deploy_smoke(pos, 16.0, occluders);
                        audio.play_3d(SoundId::SmokeHiss, pos, -2.0);
                    }
                    GrenadeKind::Flash => {
                        detonate_flash(pos, world, audio, player);
                        self.flash_lights.push((pos + Vec3::Y * 0.3, 0.15));
                    }
                }
            } else {
                i += 1;
            }
        }

        let mut c4_exploded = false;
        if let Some(c4) = &mut self.planted_c4 {
            c4.timer -= dt;
            c4.beep_accum += dt;
            let interval = (c4.timer / 18.0 * 0.9 + 0.12).clamp(0.12, 1.0);
            if c4.beep_accum >= interval {
                c4.beep_accum = 0.0;
                audio.play_3d(SoundId::HitmarkerBody, c4.pos, -6.0);
            }
            if c4.timer <= 0.0 {
                let pos = c4.pos;
                self.planted_c4 = None;
                c4_exploded = true;
                detonate_blast(
                    pos,
                    14.0,
                    220.0,
                    world,
                    destruction,
                    volumetrics,
                    gi,
                    ballistics,
                    audio,
                    player,
                    bots,
                    killfeed,
                );
                self.flash_lights.push((pos + Vec3::Y * 0.8, 0.65));
            }
        }
        c4_exploded
    }

    pub fn append_lights(&self, out: &mut Vec<LocalLightGpu>) {
        for (pos, ttl) in &self.flash_lights {
            out.push(LocalLightGpu {
                pos_radius: [pos.x, pos.y, pos.z, 18.0],
                color_int: [1.0, 0.55, 0.18, 12.0 * (ttl / 0.35).min(1.5)],
            });
        }
        if let Some(c4) = &self.planted_c4 {
            let blink = if (c4.timer * 6.0).sin() > 0.0 {
                2.5
            } else {
                0.2
            };
            out.push(LocalLightGpu {
                pos_radius: [c4.pos.x, c4.pos.y + 0.2, c4.pos.z, 4.0],
                color_int: [1.0, 0.12, 0.08, blink],
            });
        }
    }

    pub fn append_draws(
        &self,
        assets: &MapAssets,
        world: &HybridPhysicsWorld,
        out: &mut Vec<DrawCmd>,
    ) {
        for g in &self.grenades {
            if let Some((_, mat)) = world.body_transform(g.body) {
                let (mesh_id, material_id) = match g.kind {
                    GrenadeKind::He => (assets.frag_mesh, assets.mat_frag),
                    GrenadeKind::Smoke => (assets.smoke_mesh, assets.mat_smoke),
                    GrenadeKind::Flash => (assets.flash_mesh, assets.mat_flash),
                };
                out.push(DrawCmd {
                    mesh_id,
                    material_id,
                    model: mat,
                    tint: Vec3::ONE,
                    snow_weight: 0.0,
                    cast_shadow: true,
                });
            }
        }
        if let Some(c4) = &self.planted_c4 {
            out.push(DrawCmd {
                mesh_id: assets.c4_mesh,
                material_id: assets.mat_c4,
                model: Mat4::from_translation(c4.pos + Vec3::Y * 0.12),
                tint: Vec3::ONE,
                snow_weight: 0.0,
                cast_shadow: true,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn detonate_blast(
    center: Vec3,
    radius: f32,
    max_dmg: f32,
    world: &mut HybridPhysicsWorld,
    destruction: &mut DestructionSystem,
    volumetrics: &mut VolumetricSystem,
    gi: &mut DynamicGiSystem,
    ballistics: &mut BallisticsSystem,
    audio: &mut AudioSystem,
    player: &mut LocalPlayer,
    bots: &mut [Bot],
    killfeed: &mut Vec<(String, f32)>,
) {
    audio.play_3d(SoundId::Explosion, center, 4.0);
    {
        let ear_dist = (player.controller.eye_pos() - center).length();
        if ear_dist < 28.0 {
            audio.trigger_tinnitus((1.0 - ear_dist / 28.0) * 4.0 + 0.5);
        }
    }
    ballistics.spawn_sparks(center + Vec3::Y * 0.2, Vec3::new(2.2, 1.1, 0.3), 24);
    destruction.apply_explosion(world, center, radius * 0.75, max_dmg * 1.1);
    gi.invalidate_sphere(center, radius);
    volumetrics.carve_segment(
        center - Vec3::Y * 1.5,
        center + Vec3::Y * 2.5,
        radius * 0.55,
    );

    // Damage bots with line-of-sight shrapnel occlusion
    for bot in bots.iter_mut() {
        if !bot.alive {
            continue;
        }
        let target = bot.pos + Vec3::Y * 1.0;
        let to_b = target - center;
        let dist = to_b.length();
        if dist < radius {
            let blocked = cast_ray(
                world,
                center + Vec3::Y * 0.2,
                to_b.normalize_or_zero(),
                dist - 0.35,
                true,
            )
            .map(|h| h.tag.kind == ColliderKind::StaticWorld)
            .unwrap_or(false);
            if !blocked {
                let dmg = max_dmg * (1.0 - dist / radius);
                bot.hp -= dmg;
                bot.flinch_timer = 0.25;
                let killed = bot.hp <= 0.0;
                let blast_dir = (bot.pos + Vec3::Y * 0.9 - center).normalize_or_zero();
                bot.apply_hit_dismemberment(
                    world,
                    destruction,
                    bot.pos + Vec3::Y * 0.9,
                    blast_dir,
                    false,
                    killed,
                );
                if killed {
                    bot.alive = false;
                    bot.sync_colliders(world);
                    player.kills += 1;
                    player.money = (player.money + 300).min(16000);
                    killfeed.push((format!("YOU [HE] {}", bot.name), 5.0));
                }
                player.hitmarker = Some(HitmarkerState {
                    timer: 0.28,
                    headshot: false,
                    armored: bot.armor > 0.0,
                    killed,
                });
                audio.play_2d(SoundId::HitmarkerBody, -2.0);
            }
        }
    }

    // Player camera shake & falloff blast damage
    let p_dist = (player.controller.eye_pos() - center).length();
    if p_dist < radius * 1.5 {
        player.screen_shake =
            (player.screen_shake + (1.0 - p_dist / (radius * 1.5)) * 0.9).min(1.0);
    }
    if p_dist < radius {
        let to_p = (player.controller.eye_pos() - center).normalize_or_zero();
        let blocked = cast_ray(world, center + Vec3::Y * 0.2, to_p, p_dist - 0.35, true)
            .map(|h| h.tag.kind == ColliderKind::StaticWorld)
            .unwrap_or(false);
        if !blocked {
            player.take_damage(max_dmg * 0.65 * (1.0 - p_dist / radius), center);
        }
    }
}

fn detonate_flash(
    center: Vec3,
    world: &HybridPhysicsWorld,
    audio: &mut AudioSystem,
    player: &mut LocalPlayer,
) {
    let eye = player.controller.eye_pos();
    let to_flash = center - eye;
    let dist = to_flash.length();
    if dist < 24.0 {
        let blocked =
            cast_ray(world, eye, to_flash.normalize_or_zero(), dist - 0.25, true).is_some();
        if !blocked {
            let look_dot = player
                .forward()
                .dot(to_flash.normalize_or_zero())
                .clamp(0.0, 1.0);
            let intensity = ((1.0 - dist / 24.0) * (0.25 + 0.75 * look_dot)).clamp(0.0, 1.0);
            player.flash_alpha = (player.flash_alpha + intensity).min(1.0);
            if intensity > 0.3 {
                audio.play_2d(SoundId::FlashRing, -3.0);
                audio.trigger_tinnitus(2.5 + intensity * 2.0);
            }
        }
    }
}
