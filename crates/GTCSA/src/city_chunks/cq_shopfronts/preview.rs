use super::*;

use super::*;
use image::{Rgba, RgbaImage};

/// Eye height above the pavement the player stands on.
pub const EYE_HEIGHT_M: f32 = 1.62;

pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov_y_deg: f32,
}

impl Camera {
    fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let forward = (self.target - self.eye).normalize();
        // Right-handed camera: looking along +Z with +Y up puts +X on the
        // viewer's left, which is where the parcel is on a right-side row.
        let right = forward.cross(Vec3::Y).normalize();
        let up = right.cross(forward).normalize();
        (forward, right, up)
    }
}

fn sky(ndc_y: f32) -> Vec3 {
    let horizon = Vec3::new(0.74, 0.72, 0.67);
    let zenith = Vec3::new(0.42, 0.52, 0.62);
    let t = ((ndc_y + 1.0) * 0.5).clamp(0.0, 1.0);
    horizon.lerp(zenith, t.powf(0.7))
}

/// Renders the batches at `width x height` with `ss` x `ss` supersampling.
/// Returns the image and the number of triangles that reached the raster.
pub fn render(
    batches: &[ShopBatch],
    camera: &Camera,
    width: u32,
    height: u32,
    atlas: &RgbaImage,
    ss: u32,
) -> (RgbaImage, usize) {
    let w = width * ss;
    let h = height * ss;
    let (forward, right, up) = camera.basis();
    let tan_half = (camera.fov_y_deg.to_radians() * 0.5).tan();
    let focal = (h as f32 * 0.5) / tan_half;
    let mut colour = vec![Vec3::ZERO; (w * h) as usize];
    let mut depth = vec![f32::INFINITY; (w * h) as usize];
    for y in 0..h {
        let ndc = 1.0 - 2.0 * (y as f32 + 0.5) / h as f32;
        let row = sky(ndc);
        for x in 0..w {
            colour[(y * w + x) as usize] = row;
        }
    }
    let sun = Vec3::new(-0.42, 0.80, -0.44).normalize();
    let sun_colour = Vec3::new(1.02, 0.95, 0.84);
    let sky_ambient = Vec3::new(0.36, 0.40, 0.46);
    let ground_bounce = Vec3::new(0.30, 0.26, 0.21);
    let mut drawn = 0usize;

    for batch in batches {
        let mesh = &batch.mesh;
        for triangle in mesh.indices.chunks(3) {
            let [a, b, c] = [
                &mesh.verts[triangle[0] as usize],
                &mesh.verts[triangle[1] as usize],
                &mesh.verts[triangle[2] as usize],
            ];
            let pa = Vec3::from(a.pos);
            let pb = Vec3::from(b.pos);
            let pc = Vec3::from(c.pos);
            let normal = (Vec3::from(a.normal) + Vec3::from(b.normal) + Vec3::from(c.normal))
                .normalize_or_zero();
            let centroid = (pa + pb + pc) / 3.0;
            if normal.dot(camera.eye - centroid) <= 0.0 {
                continue;
            }
            let rel = [pa - camera.eye, pb - camera.eye, pc - camera.eye];
            let view: Vec<Vec3> = rel
                .iter()
                .map(|p| Vec3::new(p.dot(right), p.dot(up), p.dot(forward)))
                .collect();
            if view.iter().any(|p| p.z <= 0.12) {
                continue;
            }
            let screen: Vec<Vec2> = view
                .iter()
                .map(|p| {
                    Vec2::new(
                        w as f32 * 0.5 + p.x / p.z * focal,
                        h as f32 * 0.5 - p.y / p.z * focal,
                    )
                })
                .collect();
            let min_x = screen
                .iter()
                .map(|p| p.x)
                .fold(f32::MAX, f32::min)
                .floor()
                .max(0.0) as u32;
            let max_x = screen
                .iter()
                .map(|p| p.x)
                .fold(f32::MIN, f32::max)
                .ceil()
                .min(w as f32) as u32;
            let min_y = screen
                .iter()
                .map(|p| p.y)
                .fold(f32::MAX, f32::min)
                .floor()
                .max(0.0) as u32;
            let max_y = screen
                .iter()
                .map(|p| p.y)
                .fold(f32::MIN, f32::max)
                .ceil()
                .min(h as f32) as u32;
            if min_x >= max_x || min_y >= max_y {
                continue;
            }
            let area = (screen[1].x - screen[0].x) * (screen[2].y - screen[0].y)
                - (screen[2].x - screen[0].x) * (screen[1].y - screen[0].y);
            if area.abs() < 1e-6 {
                continue;
            }
            let ndl = normal.dot(sun).max(0.0);
            let ambient = sky_ambient * (0.55 + 0.45 * normal.y.max(0.0))
                + ground_bounce * (-normal.y).max(0.0) * 0.5;
            let light = ambient + sun_colour * ndl * 1.05;
            let uv = [Vec2::from(a.uv), Vec2::from(b.uv), Vec2::from(c.uv)];
            drawn += 1;
            for py in min_y..max_y {
                for px in min_x..max_x {
                    let point = Vec2::new(px as f32 + 0.5, py as f32 + 0.5);
                    let w0 = ((screen[1].x - point.x) * (screen[2].y - point.y)
                        - (screen[2].x - point.x) * (screen[1].y - point.y))
                        / area;
                    let w1 = ((screen[2].x - point.x) * (screen[0].y - point.y)
                        - (screen[0].x - point.x) * (screen[2].y - point.y))
                        / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let inv_z = w0 / view[0].z + w1 / view[1].z + w2 / view[2].z;
                    if inv_z <= 0.0 {
                        continue;
                    }
                    let z = 1.0 / inv_z;
                    let index = (py * w + px) as usize;
                    if z >= depth[index] {
                        continue;
                    }
                    depth[index] = z;
                    let u = (uv[0].x * w0 + uv[1].x * w1 + uv[2].x * w2).rem_euclid(1.0);
                    let v = (uv[0].y * w0 + uv[1].y * w1 + uv[2].y * w2).rem_euclid(1.0);
                    let tx = (u * atlas.width() as f32) as u32 % atlas.width();
                    let ty = (v * atlas.height() as f32) as u32 % atlas.height();
                    let texel = atlas.get_pixel(tx, ty);
                    let albedo = Vec3::new(
                        (texel[0] as f32 / 255.0).powf(2.2),
                        (texel[1] as f32 / 255.0).powf(2.2),
                        (texel[2] as f32 / 255.0).powf(2.2),
                    );
                    let mut lit = albedo * light;
                    let fog = 1.0 - (-(z * z) / (170.0 * 170.0)).exp();
                    lit = lit.lerp(sky(1.0 - 2.0 * (py as f32 + 0.5) / h as f32), fog * 0.6);
                    // Reinhard shoulder so sunlit stone does not clip to white.
                    colour[index] = Vec3::new(
                        lit.x / (lit.x + 0.92),
                        lit.y / (lit.y + 0.92),
                        lit.z / (lit.z + 0.92),
                    );
                }
            }
        }
    }

    let mut out = RgbaImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let mut sum = Vec3::ZERO;
            for sy in 0..ss {
                for sx in 0..ss {
                    sum += colour[((y * ss + sy) * w + (x * ss + sx)) as usize];
                }
            }
            let value = sum / (ss * ss) as f32;
            let encode =
                |channel: f32| (channel.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
            out.put_pixel(
                x,
                y,
                Rgba([encode(value.x), encode(value.y), encode(value.z), 255]),
            );
        }
    }
    (out, drawn)
}
