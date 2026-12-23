use crate::bots::Bot;
use crate::map_de_snow::MapAssets;
use crate::net_client::NetClient;
use crate::player::{HitmarkerState, LocalPlayer, local_hit_part};
use crate::remote_players::{REMOTE_COLLIDER_ID_OFFSET, RemotePlayer};
use crate::weapons::{WeaponKind, WeaponMods};
use engine_audio::{AudioSystem, SoundId};
use engine_core::{Aabb, MaterialKind};
use engine_physics::world::ColliderKind;
use engine_physics::{DestructionSystem, HybridPhysicsWorld, cast_ray};
use engine_render::gi::DynamicGiSystem;
use engine_render::volumetrics::VolumetricSystem;
use engine_render::{DrawCmd, LocalLightGpu};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;

/// Impact cue selection for bullet strikes on surfaces. The table lives here
/// (instead of inline in each `ColliderKind` arm) so the material-to-sound
/// mapping is one deterministic rule that tests can lock down without an audio
/// device. Rings are only selected by the deliberate helmet mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImpactAudioEvent {
    /// Round tore through metal plating, or hit ordinary metal without a
    /// ricochet. Must stay a dry transient, never `BulletWhiz`/`Tinnitus`.
    MetalSurface,
    /// Round skipped off a hard surface at a shallow angle.
    MetalRicochet,
    GlassBreak,
    WoodBreak,
    /// Small-arms round into a vehicle hull.
    VehicleHull,
    /// Round grazed the local player's helmet (keeps the ear ring).
    HelmetRicochet,
}

/// What one impact plays. `sounds` are mixed at the call site; the tinnitus
/// mask is owned by [`AudioSystem::trigger_tinnitus`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImpactCue {
    pub sounds: &'static [SoundId],
    pub tinnitus_secs: f32,
}

const DRY_SURFACE: ImpactCue = ImpactCue {
    sounds: &[SoundId::SurfaceImpact],
    tinnitus_secs: 0.0,
};

/// Material -> cue for one impact event.
pub const fn impact_cue(event: ImpactAudioEvent) -> ImpactCue {
    match event {
        ImpactAudioEvent::MetalSurface | ImpactAudioEvent::VehicleHull => DRY_SURFACE,
        ImpactAudioEvent::MetalRicochet => ImpactCue {
            sounds: &[SoundId::BulletWhiz],
            tinnitus_secs: 0.0,
        },
        ImpactAudioEvent::GlassBreak => ImpactCue {
            sounds: &[SoundId::GlassBreak],
            tinnitus_secs: 0.0,
        },
        ImpactAudioEvent::WoodBreak => ImpactCue {
            sounds: &[SoundId::WoodBreak],
            tinnitus_secs: 0.0,
        },
        ImpactAudioEvent::HelmetRicochet => ImpactCue {
            sounds: &[SoundId::HelmetDink],
            tinnitus_secs: 3.0,
        },
    }
}

/// Single playback path for surface impact cues, so tests exercise exactly the
/// events the game emits.
fn play_impact_audio(audio: &mut AudioSystem, event: ImpactAudioEvent, pos: Vec3, db: f32) {
    let cue = impact_cue(event);
    for id in cue.sounds {
        audio.play_3d(*id, pos, db);
    }
    if cue.tinnitus_secs > 0.0 {
        audio.trigger_tinnitus(cue.tinnitus_secs);
    }
}

fn play_impact_audio_2d(audio: &mut AudioSystem, event: ImpactAudioEvent, db: f32) {
    let cue = impact_cue(event);
    for id in cue.sounds {
        audio.play_2d(*id, db);
    }
    if cue.tinnitus_secs > 0.0 {
        audio.trigger_tinnitus(cue.tinnitus_secs);
    }
}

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
    /// 0 for small arms. Positive values detonate on the first surface instead
    /// of penetrating, which is how the v0.2.14 gunship rounds use the same
    /// demolition path as every other projectile.
    pub blast_radius: f32,
    pub blast_damage: f32,
    /// Structural portion of the radial blast, separate from actor/vehicle
    /// damage so the calibre ladder can be tuned against wall thresholds.
    pub blast_struct_damage: f32,
    /// Volumetric plume lifetime deployed at the impact.
    pub smoke_secs: f32,
    /// Tracer thickness multiplier (1.0 = rifle tracer).
    pub tracer_scale: f32,
}

/// One growing/fading additive fireball layer set. Three billboards per puff
/// keep several simultaneous impacts cheap.
pub struct FirePuff {
    pub pos: Vec3,
    pub ttl: f32,
    pub total: f32,
    pub size: f32,
}

/// A single gunship projectile spec, kept independent of the weapon enum so the
/// ballistics path can be tested without HUD or player state.
#[derive(Clone, Copy, Debug)]
pub struct GunshipRound {
    pub damage: f32,
    pub struct_damage: f32,
    pub carve_radius: f32,
    pub pen_energy: f32,
    pub muzzle_speed: f32,
    pub blast_radius: f32,
    pub blast_damage: f32,
    pub blast_struct_damage: f32,
    pub smoke_secs: f32,
    pub tracer_scale: f32,
    pub weapon_name: &'static str,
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
    /// v0.2.14 gunship blast visuals: growing fireballs and their local lights.
    pub fire_puffs: Vec<FirePuff>,
    pub blast_lights: Vec<(Vec3, f32, f32)>, // (pos, ttl, radius)
    decal_seq: u32,
}

/// Several simultaneous gunship impacts stay affordable: 12 fireballs is 36
/// additive quads and 8 local lights.
const MAX_FIRE_PUFFS: usize = 12;
const MAX_BLAST_LIGHTS: usize = 8;

impl BallisticsSystem {
    pub fn new() -> Self {
        Self {
            bullets: Vec::new(),
            particles: Vec::new(),
            decals: Vec::new(),
            muzzle_lights: Vec::new(),
            fire_puffs: Vec::new(),
            blast_lights: Vec::new(),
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
            None,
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
        self.spawn_bullet_core(origin, None, dir, weapon, mods, 1.0, shooter_is_player);
    }

    /// Spawns a round whose visual tracer starts at `tracer_origin` (the weapon
    /// muzzle tip) while the simulated/hitscan path still starts at `origin`.
    pub fn spawn_bullet_mods_from_muzzle(
        &mut self,
        origin: Vec3,
        tracer_origin: Vec3,
        dir: Vec3,
        weapon: WeaponKind,
        mods: WeaponMods,
        shooter_is_player: bool,
    ) {
        self.spawn_bullet_core(
            origin,
            Some(tracer_origin),
            dir,
            weapon,
            mods,
            1.0,
            shooter_is_player,
        );
    }

    fn spawn_bullet_core(
        &mut self,
        origin: Vec3,
        tracer_origin: Option<Vec3>,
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
        let tracer_start = tracer_origin.unwrap_or(origin);
        self.bullets.push(ActiveBullet {
            pos: origin,
            prev_pos: origin,
            trail: vec![tracer_start],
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
            blast_radius: 0.0,
            blast_damage: 0.0,
            blast_struct_damage: 0.0,
            smoke_secs: 0.0,
            tracer_scale: 1.0,
        });
        // Muzzle flash sits on the barrel end, not at the eye/camera origin.
        self.muzzle_lights.push((tracer_start + dir * 0.15, 0.06));
    }

    /// Spawns one gunship round. Small rounds behave like rifle bullets; 20 mm
    /// and up stop on the first surface and detonate through `destruction` and
    /// `vehicles` in [`Self::step`], so the blast is not a second damage path.
    pub fn spawn_gunship_round(
        &mut self,
        origin: Vec3,
        tracer_origin: Vec3,
        dir: Vec3,
        round: GunshipRound,
        shooter_is_player: bool,
    ) {
        if round.muzzle_speed <= 0.0 {
            return;
        }
        self.bullets.push(ActiveBullet {
            pos: origin,
            prev_pos: origin,
            trail: vec![tracer_origin],
            vel: dir.normalize_or_zero() * round.muzzle_speed,
            damage: round.damage,
            struct_damage: round.struct_damage,
            carve_radius: round.carve_radius,
            armor_pen: 1.0,
            pen_energy: round.pen_energy,
            shooter_is_player,
            weapon_name: round.weapon_name,
            ttl: 3.0,
            whizzed: false,
            blast_radius: round.blast_radius,
            blast_damage: round.blast_damage,
            blast_struct_damage: round.blast_struct_damage,
            smoke_secs: round.smoke_secs,
            tracer_scale: round.tracer_scale,
        });
        self.muzzle_lights.push((tracer_origin + dir * 0.25, 0.12));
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
        occluders: &[Aabb],
        dt: f32,
        vehicles: Option<&mut crate::vehicles::VehicleManager>,
    ) {
        let mut vehicles = vehicles;
        for ml in &mut self.muzzle_lights {
            ml.1 -= dt;
        }
        self.muzzle_lights.retain(|m| m.1 > 0.0);
        for puff in &mut self.fire_puffs {
            puff.ttl -= dt;
        }
        self.fire_puffs.retain(|puff| puff.ttl > 0.0);
        for light in &mut self.blast_lights {
            light.1 -= dt;
        }
        self.blast_lights.retain(|light| light.1 > 0.0);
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
                        play_impact_audio_2d(audio, ImpactAudioEvent::HelmetRicochet, -3.0);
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
                // v0.2.14 gunship rounds: 20 mm and up stop on the first
                // surface and detonate. The direct batch carve, the radial
                // structural damage, the vehicle blast and the fireball all use
                // the existing systems; only the trigger is new.
                if b.blast_radius > 0.0 {
                    let blast_radius = b.blast_radius;
                    let blast_damage = b.blast_damage;
                    let blast_struct_damage = b.blast_struct_damage;
                    let smoke_secs = b.smoke_secs;
                    let carve_radius = b.carve_radius;
                    let struct_damage = b.struct_damage;
                    let pen_energy = b.pen_energy;
                    if hit.tag.kind == ColliderKind::DestructibleWorldBatch {
                        destruction.damage_mesh_batch(
                            physics,
                            hit.tag.id,
                            hit.pos,
                            hit.normal,
                            carve_radius,
                            struct_damage,
                            pen_energy,
                            dir,
                        );
                    }
                    destruction.apply_explosion(
                        physics,
                        hit.pos,
                        blast_radius,
                        blast_struct_damage,
                    );
                    gi.invalidate_sphere(hit.pos, blast_radius * 2.2);
                    if let Some(vehicles) = vehicles.as_deref_mut() {
                        vehicles.apply_blast(
                            physics,
                            hit.pos,
                            blast_radius * 1.25,
                            blast_damage * 1.2,
                        );
                    }
                    if player.hp > 0.0 {
                        let distance = player.controller.pos.distance(hit.pos);
                        if distance < blast_radius * 1.2 {
                            let falloff = (1.0 - distance / (blast_radius * 1.2)).clamp(0.0, 1.0);
                            player.take_damage(blast_damage * 0.45 * falloff, hit.pos);
                        }
                    }
                    for bot in bots.iter_mut() {
                        if !bot.alive {
                            continue;
                        }
                        let target = bot.pos + Vec3::Y;
                        let distance = target.distance(hit.pos);
                        if distance >= blast_radius * 1.35 {
                            continue;
                        }
                        let falloff = (1.0 - distance / (blast_radius * 1.35)).clamp(0.0, 1.0);
                        bot.provoke(player.controller.pos);
                        bot.hp -= blast_damage * 0.9 * falloff;
                        bot.flinch_timer = 0.3;
                        if bot.hp <= 0.0 {
                            bot.alive = false;
                            bot.sync_colliders(physics);
                            player.kills += 1;
                            killfeed.push((format!("GUNSHIP {}", bot.name), 4.0));
                        }
                    }
                    // One plume at a time keeps the froxel volume affordable:
                    // nearby rapid impacts let the existing plume keep growing
                    // instead of resetting it every 220 ms.
                    if smoke_secs > 0.0
                        && volumetrics
                            .active_center
                            .is_none_or(|center| center.distance(hit.pos) > 12.0)
                    {
                        volumetrics.deploy_smoke(hit.pos + Vec3::Y * 0.5, smoke_secs, occluders);
                    }
                    volumetrics.carve_segment(
                        hit.pos - Vec3::Y * 0.5,
                        hit.pos + Vec3::Y * 1.4,
                        blast_radius * 0.45,
                    );
                    audio.play_3d(SoundId::Explosion, hit.pos, 2.0);
                    self.spawn_sparks(hit.pos, Vec3::new(2.8, 1.35, 0.4), 36);
                    if self.fire_puffs.len() >= MAX_FIRE_PUFFS {
                        self.fire_puffs.remove(0);
                    }
                    self.fire_puffs.push(FirePuff {
                        pos: hit.pos + hit.normal * 0.35,
                        ttl: 0.9,
                        total: 0.9,
                        size: blast_radius * 0.85,
                    });
                    if self.blast_lights.len() >= MAX_BLAST_LIGHTS {
                        self.blast_lights.remove(0);
                    }
                    self.blast_lights
                        .push((hit.pos + Vec3::Y * 0.5, 0.65, blast_radius * 3.0));
                    self.bullets.swap_remove(i);
                    continue;
                }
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
                                bot.provoke(player.controller.pos);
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
                    ColliderKind::Vehicle => {
                        // v0.2.3 drivable fleet: small arms chew the hull and
                        // leave bullet holes without piercing the chassis.
                        if let Some(vehicles) = vehicles.as_deref_mut()
                            && let Some(actor) = vehicles.actor_mut(hit.tag.id)
                        {
                            actor.apply_damage(b.damage);
                        }
                        push_sparks(&mut self.particles, hit.pos, Vec3::new(1.25, 0.72, 0.22), 7);
                        play_impact_audio(audio, ImpactAudioEvent::VehicleHull, hit.pos, -6.0);
                        let h_sz = (b.carve_radius * 0.28).clamp(0.05, 0.10);
                        b_hole_queue.push((hit.pos, hit.normal, MaterialKind::Metal, h_sz));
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
                            play_impact_audio(audio, ImpactAudioEvent::WoodBreak, hit.pos, -4.0);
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
                            let event = if hit.tag.material == MaterialKind::Glass {
                                ImpactAudioEvent::GlassBreak
                            } else {
                                ImpactAudioEvent::WoodBreak
                            };
                            play_impact_audio(audio, event, hit.pos, -2.0);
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
                            let event = if broke_mat == MaterialKind::Glass {
                                ImpactAudioEvent::GlassBreak
                            } else {
                                ImpactAudioEvent::WoodBreak
                            };
                            play_impact_audio(audio, event, pos, -2.0);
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
                        // A registered facade may carry its own surface policy;
                        // fall back to the collider tag's material.
                        let props = destruction
                            .mesh_batch_props(hit.tag.id)
                            .unwrap_or_else(|| mat.props());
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
                                // Metal panels tear with a dry transient; the
                                // old `BulletWhiz` mapping read as a whistle.
                                let event = match res.material {
                                    MaterialKind::Glass | MaterialKind::LedScreen => {
                                        ImpactAudioEvent::GlassBreak
                                    }
                                    MaterialKind::Metal => ImpactAudioEvent::MetalSurface,
                                    _ => ImpactAudioEvent::WoodBreak,
                                };
                                play_impact_audio(
                                    audio,
                                    event,
                                    hit.pos,
                                    if res.breached { -2.5 } else { -6.5 },
                                );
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
                                MaterialKind::Glass | MaterialKind::LedScreen => 12,
                                _ => 8,
                            };
                            push_sparks(
                                &mut self.particles,
                                hit.pos,
                                material_particle_color(res.material),
                                p_count,
                            );
                            if !res.breached
                                && !matches!(
                                    res.material,
                                    MaterialKind::Glass | MaterialKind::LedScreen
                                )
                            {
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
                                    play_impact_audio(
                                        audio,
                                        ImpactAudioEvent::MetalRicochet,
                                        hit.pos,
                                        -10.0,
                                    );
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
                            play_impact_audio(
                                audio,
                                ImpactAudioEvent::MetalRicochet,
                                hit.pos,
                                -10.0,
                            );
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
        for (pos, ttl, radius) in &self.blast_lights {
            out.push(LocalLightGpu {
                pos_radius: [pos.x, pos.y, pos.z, *radius],
                color_int: [1.0, 0.42, 0.12, 22.0 * (ttl / 0.65).clamp(0.0, 1.0)],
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
            let thickness = 0.011 * b.tracer_scale;
            out.push(DrawCmd {
                mesh_id: assets.box_mesh,
                material_id: assets.mat_tracer,
                model: Mat4::from_translation(mid)
                    * Mat4::from_quat(rot)
                    * Mat4::from_scale(Vec3::new(thickness, thickness, len)),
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
                    * Mat4::from_scale(Vec3::splat(0.085 * b.tracer_scale)),
                tint: Vec3::new(6.0, 4.0, 1.4),
                snow_weight: -2.0,
                cast_shadow: false,
            });
        }
        // Layered additive fireballs: three growing, fading billboards per
        // impact, so 12 simultaneous blasts cost 36 quads and no extra pass.
        for puff in &self.fire_puffs {
            let life = (puff.ttl / puff.total.max(0.001)).clamp(0.0, 1.0);
            let grow = 1.0 + (1.0 - life) * 0.85;
            for (layer, scale) in [0.55f32, 0.85, 1.15].into_iter().enumerate() {
                let size = puff.size * scale * grow;
                let to_cam = (cam_pos - puff.pos).normalize_or_zero();
                let tint =
                    Vec3::new(3.4, 1.35, 0.38) * (life * (1.0 - layer as f32 * 0.16)).max(0.0);
                out.push(DrawCmd {
                    mesh_id: assets.spark_quad_mesh,
                    material_id: assets.mat_spark_dot,
                    model: Mat4::from_translation(puff.pos + Vec3::Y * size * 0.22)
                        * Mat4::from_quat(face_normal_quat(to_cam))
                        * Mat4::from_scale(Vec3::splat(size)),
                    tint,
                    snow_weight: -2.0,
                    cast_shadow: false,
                });
            }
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
        MaterialKind::LedScreen => Vec3::new(0.55, 0.95, 1.45),
        MaterialKind::Metal => Vec3::new(1.8, 1.4, 0.5),
        MaterialKind::Sand => Vec3::new(0.82, 0.72, 0.52),
        MaterialKind::Stone => Vec3::new(0.68, 0.64, 0.56),
        _ => Vec3::new(0.65, 0.62, 0.58),
    }
}

/// Event-level audio selection tests. These never touch an output device: they
/// assert which cue the gameplay path picks, which is what regressed into the
/// perceived ringing.
#[cfg(test)]
mod tests {
    use super::*;

    fn cue_ids(event: ImpactAudioEvent) -> Vec<SoundId> {
        impact_cue(event).sounds.to_vec()
    }

    #[test]
    fn ordinary_metal_surface_hit_is_a_dry_transient() {
        let cue = impact_cue(ImpactAudioEvent::MetalSurface);
        assert_eq!(cue.sounds.to_vec(), vec![SoundId::SurfaceImpact]);
        assert_eq!(cue.tinnitus_secs, 0.0);
        assert!(!cue.sounds.contains(&SoundId::BulletWhiz));
        assert!(!cue.sounds.contains(&SoundId::Tinnitus));
        assert!(cue.sounds.iter().all(|id| !id.is_ringing_cue()));
    }

    #[test]
    fn metal_ricochet_keeps_only_the_brief_whiz() {
        let cue = impact_cue(ImpactAudioEvent::MetalRicochet);
        assert_eq!(cue.sounds.to_vec(), vec![SoundId::BulletWhiz]);
        assert_eq!(cue.tinnitus_secs, 0.0);
        assert!(!cue.sounds.iter().any(|id| id.is_ringing_cue()));
    }

    #[test]
    fn glass_and_wood_breaks_keep_their_cues() {
        assert_eq!(
            cue_ids(ImpactAudioEvent::GlassBreak),
            vec![SoundId::GlassBreak]
        );
        assert_eq!(
            cue_ids(ImpactAudioEvent::WoodBreak),
            vec![SoundId::WoodBreak]
        );
        for event in [ImpactAudioEvent::GlassBreak, ImpactAudioEvent::WoodBreak] {
            assert!(
                impact_cue(event)
                    .sounds
                    .iter()
                    .all(|id| !id.is_ringing_cue())
            );
        }
    }

    #[test]
    fn vehicle_hull_hits_do_not_ping_like_a_casing() {
        let cue = impact_cue(ImpactAudioEvent::VehicleHull);
        assert_eq!(cue.sounds.to_vec(), vec![SoundId::SurfaceImpact]);
        assert!(
            !cue.sounds.contains(&SoundId::CasingBounce),
            "the metallic casing ping must not be the hull-impact cue"
        );
        assert!(!cue.sounds.iter().any(|id| id.is_ringing_cue()));
    }

    #[test]
    fn helmet_ricochet_still_rings_as_the_positive_control() {
        let cue = impact_cue(ImpactAudioEvent::HelmetRicochet);
        assert!(cue.sounds.contains(&SoundId::HelmetDink));
        assert!(
            cue.tinnitus_secs > 0.0,
            "helmet hits must keep the ear ring"
        );
        // Flashbang feedback lives in explosives.rs and must stay a ring too.
        assert!(SoundId::FlashRing.is_ringing_cue());
        assert!(SoundId::Tinnitus.is_ringing_cue());
    }

    #[test]
    fn no_ordinary_impact_event_selects_a_ringing_cue() {
        for event in [
            ImpactAudioEvent::MetalSurface,
            ImpactAudioEvent::MetalRicochet,
            ImpactAudioEvent::GlassBreak,
            ImpactAudioEvent::WoodBreak,
            ImpactAudioEvent::VehicleHull,
        ] {
            let cue = impact_cue(event);
            assert_eq!(
                cue.tinnitus_secs, 0.0,
                "{event:?} must not trigger tinnitus"
            );
            for id in cue.sounds {
                assert!(
                    !id.is_ringing_cue(),
                    "{event:?} selected ringing cue {id:?}"
                );
                assert_ne!(*id, SoundId::Tinnitus, "{event:?} selected tinnitus");
                assert_ne!(*id, SoundId::FlashRing, "{event:?} selected flash ring");
                if *id == SoundId::BulletWhiz {
                    assert_eq!(
                        event,
                        ImpactAudioEvent::MetalRicochet,
                        "BulletWhiz is reserved for genuine ricochet"
                    );
                }
            }
        }
    }
}
