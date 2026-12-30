use crate::world::{ColliderTag, HybridPhysicsWorld, to_rapier};
use glam::Vec3;
use rapier3d::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct RayHit {
    pub pos: Vec3,
    pub normal: Vec3,
    pub distance: f32,
    pub collider: ColliderHandle,
    pub tag: ColliderTag,
}

/// Casts a ray against the hybrid physics world, optionally ignoring one collider.
pub fn cast_ray(
    world: &HybridPhysicsWorld,
    origin: Vec3,
    dir: Vec3,
    max_dist: f32,
    ignore_debris: bool,
) -> Option<RayHit> {
    let d = dir.normalize_or_zero();
    if d.length_squared() < 0.5 {
        return None;
    }
    let ray = Ray::new(to_rapier(origin), to_rapier(d));
    let mut filter = QueryFilter::default();
    let pred = |_: ColliderHandle, c: &Collider| -> bool {
        if ignore_debris {
            let tag = ColliderTag::unpack(c.user_data);
            tag.kind != crate::world::ColliderKind::DynamicDebris
        } else {
            true
        }
    };
    filter = filter.predicate(&pred);

    let qp = world.inner.broad_phase.as_query_pipeline(
        world.inner.narrow_phase.query_dispatcher(),
        &world.inner.bodies,
        &world.inner.colliders,
        filter,
    );

    let (handle, hit) = qp.cast_ray_and_get_normal(&ray, max_dist, true)?;
    let col = world.inner.colliders.get(handle)?;
    Some(RayHit {
        pos: origin + d * hit.time_of_impact,
        normal: Vec3::new(hit.normal.x, hit.normal.y, hit.normal.z),
        distance: hit.time_of_impact,
        collider: handle,
        tag: ColliderTag::unpack(col.user_data),
    })
}

/// Casts a ray against world geometry only (ignoring debris and bot hitboxes).
pub fn cast_ray_world(
    world: &HybridPhysicsWorld,
    origin: Vec3,
    dir: Vec3,
    max_dist: f32,
) -> Option<RayHit> {
    let d = dir.normalize_or_zero();
    if d.length_squared() < 0.5 {
        return None;
    }
    let ray = Ray::new(to_rapier(origin), to_rapier(d));
    let pred = |_: ColliderHandle, c: &Collider| -> bool {
        let kind = ColliderTag::unpack(c.user_data).kind;
        !matches!(
            kind,
            crate::world::ColliderKind::DynamicDebris
                | crate::world::ColliderKind::BotBody
                | crate::world::ColliderKind::BotHead
        )
    };
    let filter = QueryFilter::default().predicate(&pred);
    let qp = world.inner.broad_phase.as_query_pipeline(
        world.inner.narrow_phase.query_dispatcher(),
        &world.inner.bodies,
        &world.inner.colliders,
        filter,
    );
    let (handle, hit) = qp.cast_ray_and_get_normal(&ray, max_dist, true)?;
    let col = world.inner.colliders.get(handle)?;
    Some(RayHit {
        pos: origin + d * hit.time_of_impact,
        normal: Vec3::new(hit.normal.x, hit.normal.y, hit.normal.z),
        distance: hit.time_of_impact,
        collider: handle,
        tag: ColliderTag::unpack(col.user_data),
    })
}

/// Casts a ray against world & destructible geometry while skipping vehicles,
/// debris, and character hitboxes. Used by vehicle bumper impact probes so the
/// ray can start safely inside the car hull without self-colliding.
pub fn cast_ray_skip_vehicles(
    world: &HybridPhysicsWorld,
    origin: Vec3,
    dir: Vec3,
    max_dist: f32,
) -> Option<RayHit> {
    let d = dir.normalize_or_zero();
    if d.length_squared() < 0.5 {
        return None;
    }
    let ray = Ray::new(to_rapier(origin), to_rapier(d));
    let pred = |_: ColliderHandle, c: &Collider| -> bool {
        let kind = ColliderTag::unpack(c.user_data).kind;
        !matches!(
            kind,
            crate::world::ColliderKind::Vehicle
                | crate::world::ColliderKind::DynamicDebris
                | crate::world::ColliderKind::BotBody
                | crate::world::ColliderKind::BotHead
        )
    };
    let filter = QueryFilter::default().predicate(&pred);
    let qp = world.inner.broad_phase.as_query_pipeline(
        world.inner.narrow_phase.query_dispatcher(),
        &world.inner.bodies,
        &world.inner.colliders,
        filter,
    );
    let (handle, hit) = qp.cast_ray_and_get_normal(&ray, max_dist, true)?;
    let col = world.inner.colliders.get(handle)?;
    Some(RayHit {
        pos: origin + d * hit.time_of_impact,
        normal: Vec3::new(hit.normal.x, hit.normal.y, hit.normal.z),
        distance: hit.time_of_impact,
        collider: handle,
        tag: ColliderTag::unpack(col.user_data),
    })
}

/// Downward suspension probe for a raycast vehicle wheel.
///
/// The ray starts at the wheel hub/mount and ignores every collider attached to
/// `ignore_body` (the vehicle's own hull), so the wheel can never rest on its own
/// chassis. Debris is ignored as well: a scrap of shrapnel must not lift a 2-ton
/// car. Static world geometry, buildings, props and other vehicles all count.
pub fn cast_vehicle_wheel_ray(
    world: &HybridPhysicsWorld,
    origin: Vec3,
    dir: Vec3,
    max_dist: f32,
    ignore_body: RigidBodyHandle,
) -> Option<RayHit> {
    let d = dir.normalize_or_zero();
    if d.length_squared() < 0.5 {
        return None;
    }
    let ray = Ray::new(to_rapier(origin), to_rapier(d));
    let pred = |_: ColliderHandle, c: &Collider| -> bool {
        !matches!(
            ColliderTag::unpack(c.user_data).kind,
            crate::world::ColliderKind::DynamicDebris
                | crate::world::ColliderKind::BotBody
                | crate::world::ColliderKind::BotHead
        )
    };
    let filter = QueryFilter::default()
        .exclude_rigid_body(ignore_body)
        .predicate(&pred);
    let qp = world.inner.broad_phase.as_query_pipeline(
        world.inner.narrow_phase.query_dispatcher(),
        &world.inner.bodies,
        &world.inner.colliders,
        filter,
    );
    let (handle, hit) = qp.cast_ray_and_get_normal(&ray, max_dist, true)?;
    let col = world.inner.colliders.get(handle)?;
    Some(RayHit {
        pos: origin + d * hit.time_of_impact,
        normal: Vec3::new(hit.normal.x, hit.normal.y, hit.normal.z),
        distance: hit.time_of_impact,
        collider: handle,
        tag: ColliderTag::unpack(col.user_data),
    })
}
