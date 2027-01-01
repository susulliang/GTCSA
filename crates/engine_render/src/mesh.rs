use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3, Vec4};
use std::path::Path;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub tangent: [f32; 4],
}

impl Vertex {
    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

#[derive(Clone)]
pub struct CpuMesh {
    pub verts: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// Width (unit space) of the rounded shading-normal band along box edges. At a 20 m
/// facade the highlight rolls over roughly the last 0.7 m of the wall, which reads as
/// a chamfered precast concrete edge without changing the collision silhouette.
pub const BOX_EDGE_BEVEL: f32 = 0.035;

/// Signed-distance gradient of a rounded box, evaluated at a point that sits on the
/// plain box surface. Away from the edges this is the exact face normal; inside the
/// `bevel` band it fans out toward the neighbouring faces, which produces the averaged
/// chamfer highlight on 90° corners without any extra geometry.
pub fn rounded_box_normal(p: Vec3, half: f32, bevel: f32) -> Vec3 {
    let r = bevel.clamp(1e-4, half * 0.45);
    let core = Vec3::splat(half - r);
    let outside = (p.abs() - core).max(Vec3::ZERO);
    if outside.length_squared() > 1e-10 {
        (Vec3::new(p.x.signum(), p.y.signum(), p.z.signum()) * outside).normalize()
    } else {
        p.normalize_or_zero()
    }
}

pub struct GpuMesh {
    pub vertex_buf: wgpu::Buffer,
    pub index_buf: wgpu::Buffer,
    pub index_count: u32,
    pub bound_center: Vec3,
    pub bound_radius: f32,
    pub double_sided: bool,
}

impl GpuMesh {
    pub fn empty(device: &wgpu::Device, label: &str) -> Self {
        let mut m = Self::from_raw(
            device,
            label,
            &[Vertex {
                pos: [0.0; 3],
                normal: [0.0, 1.0, 0.0],
                uv: [0.0; 2],
                tangent: [1.0, 0.0, 0.0, 1.0],
            }],
            &[0, 0, 0],
        );
        m.bound_center = Vec3::ZERO;
        m.bound_radius = 0.0;
        m
    }

    pub fn from_cpu(device: &wgpu::Device, label: &str, cpu: &CpuMesh) -> Self {
        if cpu.verts.is_empty() || cpu.indices.is_empty() {
            return Self::empty(device, label);
        }
        Self::from_raw(device, label, &cpu.verts, &cpu.indices)
    }

    pub fn from_raw(device: &wgpu::Device, label: &str, verts: &[Vertex], indices: &[u32]) -> Self {
        Self::from_raw_usage(device, label, verts, indices, wgpu::BufferUsages::VERTEX)
    }

    pub fn from_raw_dynamic(
        device: &wgpu::Device,
        label: &str,
        verts: &[Vertex],
        indices: &[u32],
    ) -> Self {
        Self::from_raw_usage(
            device,
            label,
            verts,
            indices,
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        )
    }

    /// Overwrites the vertex buffer of a mesh created with [`Self::from_raw_dynamic`].
    pub fn write_vertices(&self, queue: &wgpu::Queue, verts: &[Vertex]) {
        if verts.is_empty() {
            return;
        }
        queue.write_buffer(&self.vertex_buf, 0, bytemuck::cast_slice(verts));
    }

    fn from_raw_usage(
        device: &wgpu::Device,
        label: &str,
        verts: &[Vertex],
        indices: &[u32],
        vb_usage: wgpu::BufferUsages,
    ) -> Self {
        let mut bmin = Vec3::splat(f32::MAX);
        let mut bmax = Vec3::splat(f32::MIN);
        for v in verts {
            let p = Vec3::from(v.pos);
            bmin = bmin.min(p);
            bmax = bmax.max(p);
        }
        let (bound_center, bound_radius) = if verts.is_empty() {
            (Vec3::ZERO, 0.0)
        } else {
            let c = (bmin + bmax) * 0.5;
            let r = (bmax - c).length();
            (c, r)
        };
        let vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label}_vb")),
            contents: bytemuck::cast_slice(verts),
            usage: vb_usage,
        });
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label}_ib")),
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            vertex_buf,
            index_buf,
            index_count: indices.len() as u32,
            bound_center,
            bound_radius,
            double_sided: false,
        }
    }

    /// Creates a UV-tiled unit box centered at origin with half-extents (0.5, 0.5, 0.5).
    pub fn unit_box_cpu(uv_scale: Vec2) -> CpuMesh {
        let faces: [([f32; 3], [f32; 3], [f32; 4], [[f32; 3]; 4]); 6] = [
            (
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 1.0],
                [
                    [-0.5, -0.5, 0.5],
                    [0.5, -0.5, 0.5],
                    [0.5, 0.5, 0.5],
                    [-0.5, 0.5, 0.5],
                ],
            ),
            (
                [0.0, 0.0, -1.0],
                [-1.0, 0.0, 0.0],
                [-1.0, 0.0, 0.0, 1.0],
                [
                    [0.5, -0.5, -0.5],
                    [-0.5, -0.5, -0.5],
                    [-0.5, 0.5, -0.5],
                    [0.5, 0.5, -0.5],
                ],
            ),
            (
                [1.0, 0.0, 0.0],
                [0.0, 0.0, -1.0],
                [0.0, 0.0, -1.0, 1.0],
                [
                    [0.5, -0.5, 0.5],
                    [0.5, -0.5, -0.5],
                    [0.5, 0.5, -0.5],
                    [0.5, 0.5, 0.5],
                ],
            ),
            (
                [-1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, 1.0, 1.0],
                [
                    [-0.5, -0.5, -0.5],
                    [-0.5, -0.5, 0.5],
                    [-0.5, 0.5, 0.5],
                    [-0.5, 0.5, -0.5],
                ],
            ),
            (
                [0.0, 1.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 1.0],
                [
                    [-0.5, 0.5, 0.5],
                    [0.5, 0.5, 0.5],
                    [0.5, 0.5, -0.5],
                    [-0.5, 0.5, -0.5],
                ],
            ),
            (
                [0.0, -1.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 1.0],
                [
                    [-0.5, -0.5, -0.5],
                    [0.5, -0.5, -0.5],
                    [0.5, -0.5, 0.5],
                    [-0.5, -0.5, 0.5],
                ],
            ),
        ];
        let uvs = [
            [0.0, 1.0],
            [uv_scale.x, 1.0],
            [uv_scale.x, 1.0 - uv_scale.y],
            [0.0, 1.0 - uv_scale.y],
        ];
        let mut verts = Vec::with_capacity(24);
        let mut idx = Vec::with_capacity(36);
        for (fi, (n, _t, tan, pts)) in faces.iter().enumerate() {
            let base = (fi * 4) as u32;
            for (vi, p) in pts.iter().enumerate() {
                verts.push(Vertex {
                    pos: *p,
                    normal: *n,
                    uv: uvs[vi],
                    tangent: *tan,
                });
            }
            idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        CpuMesh {
            verts,
            indices: idx,
        }
    }

    /// Creates a UV-tiled gridded unit box (`segs = [nx, ny, nz]`) so large architectural walls refine locally.
    /// Shading normals carry a rounded/beveled edge band (`BOX_EDGE_BEVEL`): the silhouette stays a plain
    /// box (no cracks, no extra triangles) but sun and neon now graze concrete corners with a specular
    /// highlight instead of a hard 90° cut.
    pub fn subdivided_box_cpu(uv_scale: Vec2, segs: [usize; 3]) -> CpuMesh {
        Self::subdivided_box_cpu_beveled(uv_scale, segs, BOX_EDGE_BEVEL)
    }

    /// Same as [`Self::subdivided_box_cpu`] with an explicit edge-normal band width in unit space.
    pub fn subdivided_box_cpu_beveled(uv_scale: Vec2, segs: [usize; 3], bevel: f32) -> CpuMesh {
        let [nx, ny, nz] = [segs[0].max(1), segs[1].max(1), segs[2].max(1)];
        let faces: [(Vec3, Vec3, Vec3, usize, usize); 6] = [
            (Vec3::Z, Vec3::X, Vec3::Y, nx, ny),
            (-Vec3::Z, -Vec3::X, Vec3::Y, nx, ny),
            (Vec3::X, -Vec3::Z, Vec3::Y, nz, ny),
            (-Vec3::X, Vec3::Z, Vec3::Y, nz, ny),
            (Vec3::Y, Vec3::X, -Vec3::Z, nx, nz),
            (-Vec3::Y, Vec3::X, Vec3::Z, nx, nz),
        ];
        let mut verts = Vec::new();
        let mut idx = Vec::new();
        for (n, u_ax, v_ax, su, sv) in faces {
            let base = verts.len() as u32;
            let tan = u_ax.extend(1.0).to_array();
            for iy in 0..=sv {
                let fy = iy as f32 / sv as f32;
                for ix in 0..=su {
                    let fx = ix as f32 / su as f32;
                    let p = n * 0.5 + u_ax * (fx - 0.5) + v_ax * (fy - 0.5);
                    verts.push(Vertex {
                        pos: p.to_array(),
                        normal: rounded_box_normal(p, 0.5, bevel).to_array(),
                        uv: [fx * uv_scale.x, 1.0 - fy * uv_scale.y],
                        tangent: tan,
                    });
                }
            }
            let row = (su + 1) as u32;
            for iy in 0..sv as u32 {
                for ix in 0..su as u32 {
                    let a = base + iy * row + ix;
                    let b = a + 1;
                    let d = a + row;
                    let c = d + 1;
                    idx.extend_from_slice(&[a, b, c, a, c, d]);
                }
            }
        }
        CpuMesh {
            verts,
            indices: idx,
        }
    }

    /// Generates a watertight chamfered/beveled unit box (`[-0.5, 0.5]^3`) for smooth rounded building pods & curbs.
    pub fn chamfered_box_cpu(uv_scale: Vec2, bevel: f32) -> CpuMesh {
        let b = bevel.clamp(0.02, 0.20);
        let h = 0.5 - b;
        // 6 faces * 4 inset corners = 24 outer corners; plus 12 edge bevel quads + 8 corner triangles
        let face_defs: [(Vec3, Vec3, Vec3); 6] = [
            (Vec3::Z, Vec3::X, Vec3::Y),
            (-Vec3::Z, -Vec3::X, Vec3::Y),
            (Vec3::X, -Vec3::Z, Vec3::Y),
            (-Vec3::X, Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::X, -Vec3::Z),
            (-Vec3::Y, Vec3::X, Vec3::Z),
        ];
        let mut verts = Vec::with_capacity(96);
        let mut idx = Vec::with_capacity(144);

        // 6 flat core quads
        for &(n, rx, ry) in &face_defs {
            let base = verts.len() as u32;
            let pts = [
                n * 0.5 - rx * h - ry * h,
                n * 0.5 + rx * h - ry * h,
                n * 0.5 + rx * h + ry * h,
                n * 0.5 - rx * h + ry * h,
            ];
            let uvs = [
                [0.0, uv_scale.y],
                [uv_scale.x, uv_scale.y],
                [uv_scale.x, 0.0],
                [0.0, 0.0],
            ];
            for (k, p) in pts.iter().enumerate() {
                verts.push(Vertex {
                    pos: p.to_array(),
                    normal: n.to_array(),
                    uv: uvs[k],
                    tangent: rx.extend(1.0).to_array(),
                });
            }
            idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }

        let mut push_tri_smooth = |p0: Vec3, p1: Vec3, p2: Vec3, n0: Vec3, n1: Vec3, n2: Vec3| {
            let base = verts.len() as u32;
            for (p, n) in [(p0, n0), (p1, n1), (p2, n2)] {
                let u = (p.x + p.z + 1.0) * 0.5 * uv_scale.x;
                let v = (0.5 - p.y) * uv_scale.y;
                let t = Vec3::Y.cross(n);
                let tan = if t.length_squared() > 1e-4 {
                    t.normalize()
                } else {
                    Vec3::X
                };
                verts.push(Vertex {
                    pos: p.to_array(),
                    normal: n.normalize_or_zero().to_array(),
                    uv: [u, v],
                    tangent: tan.extend(1.0).to_array(),
                });
            }
            idx.extend_from_slice(&[base, base + 1, base + 2]);
        };

        // 12 beveled edges
        let clamp_n = |p: Vec3| -> Vec3 {
            let inner = p.clamp(Vec3::splat(-h), Vec3::splat(h));
            (p - inner).normalize_or_zero()
        };
        let edges: [(Vec3, Vec3, Vec3); 12] = [
            // 4 vertical edges
            (Vec3::new(0.5, 0.0, h), Vec3::new(h, 0.0, 0.5), Vec3::Y),
            (Vec3::new(-h, 0.0, 0.5), Vec3::new(-0.5, 0.0, h), Vec3::Y),
            (Vec3::new(-0.5, 0.0, -h), Vec3::new(-h, 0.0, -0.5), Vec3::Y),
            (Vec3::new(h, 0.0, -0.5), Vec3::new(0.5, 0.0, -h), Vec3::Y),
            // 4 top horizontal edges
            (Vec3::new(0.0, 0.5, h), Vec3::new(0.0, h, 0.5), Vec3::X),
            (Vec3::new(0.0, h, -0.5), Vec3::new(0.0, 0.5, -h), Vec3::X),
            (Vec3::new(0.5, h, 0.0), Vec3::new(h, 0.5, 0.0), Vec3::Z),
            (Vec3::new(-h, 0.5, 0.0), Vec3::new(-0.5, h, 0.0), Vec3::Z),
            // 4 bottom horizontal edges
            (Vec3::new(0.0, -h, 0.5), Vec3::new(0.0, -0.5, h), Vec3::X),
            (Vec3::new(0.0, -0.5, -h), Vec3::new(0.0, -h, -0.5), Vec3::X),
            (Vec3::new(h, -0.5, 0.0), Vec3::new(0.5, -h, 0.0), Vec3::Z),
            (Vec3::new(-0.5, -h, 0.0), Vec3::new(-h, -0.5, 0.0), Vec3::Z),
        ];
        for (a, b_pt, axis) in edges {
            let p0 = a - axis * h;
            let p1 = a + axis * h;
            let p2 = b_pt + axis * h;
            let p3 = b_pt - axis * h;
            let n_a = clamp_n(a);
            let n_b = clamp_n(b_pt);
            // Orient winding outward
            let tri_n = (p1 - p0).cross(p2 - p0);
            if tri_n.dot(n_a + n_b) >= 0.0 {
                push_tri_smooth(p0, p1, p2, n_a, n_a, n_b);
                push_tri_smooth(p0, p2, p3, n_a, n_b, n_b);
            } else {
                push_tri_smooth(p0, p2, p1, n_a, n_b, n_a);
                push_tri_smooth(p0, p3, p2, n_a, n_b, n_b);
            }
        }

        // 8 corner bevel triangles
        for &sx in &[-1.0f32, 1.0] {
            for &sy in &[-1.0f32, 1.0] {
                for &sz in &[-1.0f32, 1.0] {
                    let px = Vec3::new(0.5 * sx, h * sy, h * sz);
                    let py = Vec3::new(h * sx, 0.5 * sy, h * sz);
                    let pz = Vec3::new(h * sx, h * sy, 0.5 * sz);
                    let out_dir = Vec3::new(sx, sy, sz).normalize();
                    let tri_n = (py - px).cross(pz - px);
                    if tri_n.dot(out_dir) >= 0.0 {
                        push_tri_smooth(px, py, pz, clamp_n(px), clamp_n(py), clamp_n(pz));
                    } else {
                        push_tri_smooth(px, pz, py, clamp_n(px), clamp_n(pz), clamp_n(py));
                    }
                }
            }
        }
        CpuMesh {
            verts,
            indices: idx,
        }
    }

    /// Generates a smooth closed unit cylinder (`radius = 0.5, height = 1.0` along Y) for tubular rails, pipes & manholes.
    pub fn unit_cylinder_cpu(segs: u32) -> CpuMesh {
        let s = segs.max(6);
        let mut verts = Vec::new();
        let mut idx = Vec::new();
        for i in 0..s {
            let a0 = (i as f32 / s as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / s as f32) * std::f32::consts::TAU;
            let n0 = Vec3::new(a0.cos(), 0.0, a0.sin());
            let n1 = Vec3::new(a1.cos(), 0.0, a1.sin());
            let p0_b = Vec3::new(n0.x * 0.5, -0.5, n0.z * 0.5);
            let p0_t = Vec3::new(n0.x * 0.5, 0.5, n0.z * 0.5);
            let p1_b = Vec3::new(n1.x * 0.5, -0.5, n1.z * 0.5);
            let p1_t = Vec3::new(n1.x * 0.5, 0.5, n1.z * 0.5);
            let b = verts.len() as u32;
            let t0 = Vec3::new(-n0.z, 0.0, n0.x).extend(1.0).to_array();
            let t1 = Vec3::new(-n1.z, 0.0, n1.x).extend(1.0).to_array();
            let u0 = i as f32 / s as f32;
            let u1 = (i + 1) as f32 / s as f32;
            verts.push(Vertex {
                pos: p0_b.to_array(),
                normal: n0.to_array(),
                uv: [u0, 1.0],
                tangent: t0,
            });
            verts.push(Vertex {
                pos: p1_b.to_array(),
                normal: n1.to_array(),
                uv: [u1, 1.0],
                tangent: t1,
            });
            verts.push(Vertex {
                pos: p1_t.to_array(),
                normal: n1.to_array(),
                uv: [u1, 0.0],
                tangent: t1,
            });
            verts.push(Vertex {
                pos: p0_t.to_array(),
                normal: n0.to_array(),
                uv: [u0, 0.0],
                tangent: t0,
            });
            idx.extend_from_slice(&[b, b + 2, b + 1, b, b + 3, b + 2]);

            // Top & bottom caps (disk UV mapped 0..1 for manhole grates)
            let tb = verts.len() as u32;
            for pt in [Vec3::new(0.0, 0.5, 0.0), p1_t, p0_t] {
                verts.push(Vertex {
                    pos: pt.to_array(),
                    normal: [0.0, 1.0, 0.0],
                    uv: [pt.x + 0.5, pt.z + 0.5],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                });
            }
            idx.extend_from_slice(&[tb, tb + 1, tb + 2]);

            let bb = verts.len() as u32;
            for pt in [Vec3::new(0.0, -0.5, 0.0), p0_b, p1_b] {
                verts.push(Vertex {
                    pos: pt.to_array(),
                    normal: [0.0, -1.0, 0.0],
                    uv: [pt.x + 0.5, pt.z + 0.5],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                });
            }
            idx.extend_from_slice(&[bb, bb + 1, bb + 2]);
        }
        CpuMesh {
            verts,
            indices: idx,
        }
    }

    /// Generates a refined 16-sided domed cafe umbrella canopy with scalloped valance skirt, top finial & underside ribs (`radius = 0.5`).
    pub fn umbrella_canopy_cpu(segs: u32) -> CpuMesh {
        let s = segs.max(12);
        let mut verts = Vec::new();
        let mut idx = Vec::new();

        // Dome rings from top cap (y=0.45) curving out to eave (r=0.50, y=-0.26)
        let rings: [(f32, f32, f32); 4] = [
            (0.03, 0.46, 0.05),
            (0.20, 0.34, 0.35),
            (0.38, 0.11, 0.70),
            (0.50, -0.24, 1.0),
        ];

        let mut push_tri_ds =
            |a: Vec3, b: Vec3, c: Vec3, uva: [f32; 2], uvb: [f32; 2], uvc: [f32; 2]| {
                let n = (b - a).cross(c - a).normalize_or_zero();
                let tan = (b - a).normalize_or_zero().extend(1.0).to_array();
                let b0 = verts.len() as u32;
                for (pt, uv) in [(a, uva), (b, uvb), (c, uvc)] {
                    verts.push(Vertex {
                        pos: pt.to_array(),
                        normal: n.to_array(),
                        uv,
                        tangent: tan,
                    });
                }
                idx.extend_from_slice(&[b0, b0 + 1, b0 + 2]);
                let n_bot = -n;
                let b1 = verts.len() as u32;
                for (pt, uv) in [(a, uva), (c, uvc), (b, uvb)] {
                    verts.push(Vertex {
                        pos: pt.to_array(),
                        normal: n_bot.to_array(),
                        uv,
                        tangent: tan,
                    });
                }
                idx.extend_from_slice(&[b1, b1 + 1, b1 + 2]);
            };

        let apex = Vec3::new(0.0, 0.50, 0.0);
        for i in 0..s {
            let u0 = i as f32 / s as f32;
            let u1 = (i + 1) as f32 / s as f32;
            let a0 = u0 * std::f32::consts::TAU;
            let a1 = u1 * std::f32::consts::TAU;
            let dir0 = Vec3::new(a0.cos(), 0.0, a0.sin());
            let dir1 = Vec3::new(a1.cos(), 0.0, a1.sin());

            // Top finial cap
            let r0p0 = Vec3::new(dir0.x * rings[0].0, rings[0].1, dir0.z * rings[0].0);
            let r0p1 = Vec3::new(dir1.x * rings[0].0, rings[0].1, dir1.z * rings[0].0);
            push_tri_ds(
                apex,
                r0p1,
                r0p0,
                [0.5, 0.0],
                [u1, rings[0].2],
                [u0, rings[0].2],
            );

            // Curved dome panels
            for w in 0..3 {
                let (ra, ya, va) = rings[w];
                let (rb, yb, vb) = rings[w + 1];
                let p00 = Vec3::new(dir0.x * ra, ya, dir0.z * ra);
                let p10 = Vec3::new(dir1.x * ra, ya, dir1.z * ra);
                let p01 = Vec3::new(dir0.x * rb, yb, dir0.z * rb);
                let p11 = Vec3::new(dir1.x * rb, yb, dir1.z * rb);
                push_tri_ds(p00, p10, p11, [u0, va], [u1, va], [u1, vb]);
                push_tri_ds(p00, p11, p01, [u0, va], [u1, vb], [u0, vb]);
            }

            // Hanging scalloped valance skirt
            let ev0 = Vec3::new(dir0.x * 0.50, -0.24, dir0.z * 0.50);
            let ev1 = Vec3::new(dir1.x * 0.50, -0.24, dir1.z * 0.50);
            let dip0 = if i % 2 == 0 { -0.46 } else { -0.39 };
            let dip1 = if (i + 1) % 2 == 0 { -0.46 } else { -0.39 };
            let sk0 = Vec3::new(dir0.x * 0.505, dip0, dir0.z * 0.505);
            let sk1 = Vec3::new(dir1.x * 0.505, dip1, dir1.z * 0.505);
            push_tri_ds(ev0, ev1, sk1, [u0, 0.85], [u1, 0.85], [u1, 1.0]);
            push_tri_ds(ev0, sk1, sk0, [u0, 0.85], [u1, 1.0], [u0, 1.0]);
        }
        CpuMesh {
            verts,
            indices: idx,
        }
    }

    /// Generates a unit 1x1 quad on the XY plane (`z = 0`, facing `+Z`).
    pub fn unit_quad_xy_cpu() -> CpuMesh {
        let n = [0.0, 0.0, 1.0];
        let tan = [1.0, 0.0, 0.0, 1.0];
        let verts = vec![
            Vertex {
                pos: [-0.5, -0.5, 0.0],
                normal: n,
                uv: [0.0, 1.0],
                tangent: tan,
            },
            Vertex {
                pos: [0.5, -0.5, 0.0],
                normal: n,
                uv: [1.0, 1.0],
                tangent: tan,
            },
            Vertex {
                pos: [0.5, 0.5, 0.0],
                normal: n,
                uv: [1.0, 0.0],
                tangent: tan,
            },
            Vertex {
                pos: [-0.5, 0.5, 0.0],
                normal: n,
                uv: [0.0, 0.0],
                tangent: tan,
            },
        ];
        CpuMesh {
            verts,
            indices: vec![0, 1, 2, 0, 2, 3],
        }
    }

    pub fn unit_quad_xy(device: &wgpu::Device, double_sided: bool) -> Self {
        let cpu = Self::unit_quad_xy_cpu();
        let mut m = Self::from_raw(device, "unit_quad_xy", &cpu.verts, &cpu.indices);
        m.double_sided = double_sided;
        m
    }

    pub fn unit_box(device: &wgpu::Device, uv_scale: Vec2) -> Self {
        let cpu = Self::unit_box_cpu(uv_scale);
        Self::from_raw(device, "unit_box", &cpu.verts, &cpu.indices)
    }

    pub fn unit_sphere(device: &wgpu::Device, stacks: u32, slices: u32) -> Self {
        let mut verts = Vec::new();
        let mut idx = Vec::new();
        for i in 0..=stacks {
            let v = i as f32 / stacks as f32;
            let phi = v * std::f32::consts::PI;
            for j in 0..=slices {
                let u = j as f32 / slices as f32;
                let theta = u * std::f32::consts::TAU;
                let n = Vec3::new(phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin());
                let tan = Vec4::new(-theta.sin(), 0.0, theta.cos(), 1.0);
                verts.push(Vertex {
                    pos: (n * 0.5).to_array(),
                    normal: n.to_array(),
                    uv: [u, v],
                    tangent: tan.to_array(),
                });
            }
        }
        let stride = slices + 1;
        for i in 0..stacks {
            for j in 0..slices {
                let a = i * stride + j;
                let b = a + stride;
                idx.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
            }
        }
        Self::from_raw(device, "unit_sphere", &verts, &idx)
    }

    /// Loads and normalizes a CC0 glTF/GLB asset into CPU vertices/indices for rendering or fracturing.
    pub fn load_gltf_cpu(path: &Path, target_extent: f32) -> Option<CpuMesh> {
        let gltf = gltf::Gltf::open(path).ok()?;
        let base = path.parent();
        let buffers = gltf::import_buffers(&gltf.document, base, gltf.blob).ok()?;
        let doc = gltf.document;
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        let mut min_p = Vec3::splat(f32::MAX);
        let mut max_p = Vec3::splat(f32::MIN);

        for mesh in doc.meshes() {
            for prim in mesh.primitives() {
                let reader = prim.reader(|b| Some(&buffers[b.index()]));
                let Some(pos_iter) = reader.read_positions() else {
                    continue;
                };
                let base_v = verts.len() as u32;
                let positions: Vec<[f32; 3]> = pos_iter.collect();
                let normals: Vec<[f32; 3]> = reader
                    .read_normals()
                    .map(|n| n.collect())
                    .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
                let uvs: Vec<[f32; 2]> = reader
                    .read_tex_coords(0)
                    .map(|t| t.into_f32().collect())
                    .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
                let tangents: Vec<[f32; 4]> = reader
                    .read_tangents()
                    .map(|t| t.collect())
                    .unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 1.0]; positions.len()]);

                for i in 0..positions.len() {
                    let p = Vec3::from(positions[i]);
                    min_p = min_p.min(p);
                    max_p = max_p.max(p);
                    verts.push(Vertex {
                        pos: positions[i],
                        normal: normals[i],
                        uv: uvs[i],
                        tangent: tangents[i],
                    });
                }

                if let Some(ind_reader) = reader.read_indices() {
                    for idx in ind_reader.into_u32() {
                        indices.push(base_v + idx);
                    }
                } else {
                    for i in 0..positions.len() as u32 {
                        indices.push(base_v + i);
                    }
                }
            }
        }
        if verts.is_empty() || indices.is_empty() {
            return None;
        }
        let center = (min_p + max_p) * 0.5;
        let extent = (max_p - min_p).max_element().max(0.0001);
        let scale = target_extent / extent;
        for v in &mut verts {
            let p = (Vec3::from(v.pos) - center) * scale;
            v.pos = p.to_array();
        }
        Some(CpuMesh { verts, indices })
    }

    pub fn load_gltf_normalized(
        device: &wgpu::Device,
        path: &Path,
        target_extent: f32,
    ) -> Option<Self> {
        let cpu = Self::load_gltf_cpu(path, target_extent)?;
        Some(Self::from_cpu(device, &path.to_string_lossy(), &cpu))
    }

    pub fn load_gltf_normalized_rot(
        device: &wgpu::Device,
        path: &Path,
        target_extent: f32,
        rot: glam::Quat,
    ) -> Option<Self> {
        let mut cpu = Self::load_gltf_cpu(path, target_extent)?;
        for v in &mut cpu.verts {
            v.pos = (rot * Vec3::from(v.pos)).to_array();
            v.normal = (rot * Vec3::from(v.normal)).normalize_or_zero().to_array();
            let t = rot * Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]);
            v.tangent = [t.x, t.y, t.z, v.tangent[3]];
        }
        Some(Self::from_cpu(device, &path.to_string_lossy(), &cpu))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebrisShapeKind {
    FlatSlab,
    WoodSplinter,
    CraggyRubble,
}

/// Generates varied non-diamond procedural fracture meshes (extruded broken slabs, wood splinters, or planar-cleaved rubble).
pub fn irregular_shard_cpu(seed: u32, flat_tile: bool) -> CpuMesh {
    let kind = if flat_tile {
        DebrisShapeKind::FlatSlab
    } else if seed % 3 == 0 {
        DebrisShapeKind::WoodSplinter
    } else {
        DebrisShapeKind::CraggyRubble
    };
    procedural_debris_cpu(seed, kind)
}

pub fn procedural_debris_cpu(seed: u32, kind: DebrisShapeKind) -> CpuMesh {
    let mut s = seed.wrapping_mul(747796405).wrapping_add(2891336453);
    let mut next_f = || -> f32 {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        ((s >> 8) as f32) / ((1u32 << 24) as f32)
    };

    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let mut push_tri = |a: Vec3, b: Vec3, c: Vec3| {
        let n = (b - a).cross(c - a).normalize_or_zero();
        if n.length_squared() < 1e-6 {
            return;
        }
        let tan = (b - a).normalize_or_zero().extend(1.0);
        let base = verts.len() as u32;
        for p in [a, b, c] {
            verts.push(Vertex {
                pos: p.to_array(),
                normal: n.to_array(),
                uv: [p.x * 0.8 + 0.5, p.z * 0.8 + 0.5],
                tangent: tan.to_array(),
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    };

    match kind {
        DebrisShapeKind::FlatSlab | DebrisShapeKind::WoodSplinter => {
            let is_splinter = kind == DebrisShapeKind::WoodSplinter;
            let n_sides = if is_splinter {
                5
            } else {
                5 + (seed as usize % 2)
            };
            let aspect_x = if is_splinter {
                2.2 + next_f() * 1.1
            } else {
                0.8 + next_f() * 0.7
            };
            let aspect_z = if is_splinter {
                0.35 + next_f() * 0.2
            } else {
                0.7 + next_f() * 0.6
            };
            let half_h = if is_splinter {
                0.10 + next_f() * 0.06
            } else {
                0.09 + next_f() * 0.04
            };

            let mut top_ring = Vec::with_capacity(n_sides);
            let mut bot_ring = Vec::with_capacity(n_sides);
            for i in 0..n_sides {
                let base_a = (i as f32 / n_sides as f32) * std::f32::consts::TAU;
                let angle = base_a + (next_f() - 0.5) * 0.32;
                // Notch one or two vertices inward for realistic broken tile corners
                let notch = if next_f() < 0.25 {
                    0.58
                } else {
                    0.85 + next_f() * 0.32
                };
                let x = angle.cos() * 0.45 * notch * aspect_x;
                let z = angle.sin() * 0.45 * notch * aspect_z;
                top_ring.push(Vec3::new(x, half_h * (0.9 + next_f() * 0.2), z));
                bot_ring.push(Vec3::new(
                    x * (0.88 + next_f() * 0.24),
                    -half_h * (0.9 + next_f() * 0.2),
                    z * (0.88 + next_f() * 0.24),
                ));
            }
            let top_c = Vec3::new((next_f() - 0.5) * 0.06, half_h, (next_f() - 0.5) * 0.06);
            let bot_c = Vec3::new((next_f() - 0.5) * 0.06, -half_h, (next_f() - 0.5) * 0.06);
            for i in 0..n_sides {
                let j = (i + 1) % n_sides;
                push_tri(top_c, top_ring[j], top_ring[i]);
                push_tri(bot_c, bot_ring[i], bot_ring[j]);
                push_tri(top_ring[i], top_ring[j], bot_ring[j]);
                push_tri(top_ring[i], bot_ring[j], bot_ring[i]);
            }
        }
        DebrisShapeKind::CraggyRubble => {
            // Subdivided unit box perturbed with multi-frequency offsets + 2 planar cleavage cuts
            let base_box = GpuMesh::unit_box_cpu(Vec2::ONE);
            let cut_n1 = Vec3::new(next_f() - 0.5, 0.7, next_f() - 0.5).normalize();
            let cut_d1 = 0.24 + next_f() * 0.14;
            let cut_n2 = Vec3::new(next_f() - 0.5, -0.4, next_f() - 0.5).normalize();
            let cut_d2 = 0.22 + next_f() * 0.14;
            let squash = Vec3::new(
                0.75 + next_f() * 0.55,
                0.55 + next_f() * 0.45,
                0.75 + next_f() * 0.55,
            );

            let perturb = |p: Vec3| -> Vec3 {
                let h =
                    ((p.x * 13.7 + p.y * 27.1 + p.z * 41.3 + seed as f32).sin() * 0.5 + 0.5) * 0.22;
                let mut v = p * squash * (0.82 + h);
                let p1 = v.dot(cut_n1);
                if p1 > cut_d1 {
                    v -= cut_n1 * (p1 - cut_d1);
                }
                let p2 = v.dot(cut_n2);
                if p2 > cut_d2 {
                    v -= cut_n2 * (p2 - cut_d2);
                }
                v
            };

            for tri in base_box.indices.chunks_exact(3) {
                let a = perturb(Vec3::from(base_box.verts[tri[0] as usize].pos));
                let b = perturb(Vec3::from(base_box.verts[tri[1] as usize].pos));
                let c = perturb(Vec3::from(base_box.verts[tri[2] as usize].pos));
                push_tri(a, b, c);
            }
        }
    }
    CpuMesh { verts, indices }
}

/// Slices a source mesh into irregular 3D Voronoi cell fragments preserving original triangles, UVs, and normals.
/// Also caps open interior faces back toward each fragment's local centroid for solid-looking broken pieces.
pub fn fracture_cpu_mesh(src: &CpuMesh, grid: [usize; 3]) -> Vec<(CpuMesh, Vec3, Vec3)> {
    let mut min_p = Vec3::splat(f32::MAX);
    let mut max_p = Vec3::splat(f32::MIN);
    for v in &src.verts {
        let p = Vec3::from(v.pos);
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }
    let size = (max_p - min_p).max(Vec3::splat(0.01));
    let total = (grid[0] * grid[1] * grid[2]).max(4);

    // Deterministic jittered Voronoi seed points inside bounding volume
    let mut s = (total as u32).wrapping_mul(1597334677);
    let mut next_f = || -> f32 {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        ((s >> 8) as f32) / ((1u32 << 24) as f32)
    };
    let mut seeds = Vec::with_capacity(total);
    for gz in 0..grid[2] {
        for gy in 0..grid[1] {
            for gx in 0..grid[0] {
                let fx = (gx as f32 + 0.18 + next_f() * 0.64) / grid[0] as f32;
                let fy = (gy as f32 + 0.18 + next_f() * 0.64) / grid[1] as f32;
                let fz = (gz as f32 + 0.18 + next_f() * 0.64) / grid[2] as f32;
                seeds.push(min_p + Vec3::new(fx, fy, fz) * size);
            }
        }
    }

    let mut buckets: Vec<(Vec<Vertex>, Vec<u32>, Vec3, Vec3)> = (0..seeds.len())
        .map(|_| {
            (
                Vec::new(),
                Vec::new(),
                Vec3::splat(f32::MAX),
                Vec3::splat(f32::MIN),
            )
        })
        .collect();

    for tri in src.indices.chunks_exact(3) {
        let v0 = src.verts[tri[0] as usize];
        let v1 = src.verts[tri[1] as usize];
        let v2 = src.verts[tri[2] as usize];
        let c = (Vec3::from(v0.pos) + Vec3::from(v1.pos) + Vec3::from(v2.pos)) / 3.0;
        let mut best_idx = 0;
        let mut best_d2 = f32::MAX;
        for (si, &seed) in seeds.iter().enumerate() {
            let d2 = c.distance_squared(seed);
            if d2 < best_d2 {
                best_d2 = d2;
                best_idx = si;
            }
        }
        let b = &mut buckets[best_idx];
        let base = b.0.len() as u32;
        for v in [v0, v1, v2] {
            let p = Vec3::from(v.pos);
            b.2 = b.2.min(p);
            b.3 = b.3.max(p);
            b.0.push(v);
        }
        b.1.extend_from_slice(&[base, base + 1, base + 2]);
    }

    let mut pieces = Vec::new();
    for (mut verts, mut indices, bmin, bmax) in buckets {
        if indices.is_empty() {
            continue;
        }
        let center = (bmin + bmax) * 0.5;
        let half = ((bmax - bmin) * 0.5).max(Vec3::splat(0.06));
        for v in &mut verts {
            let p = Vec3::from(v.pos) - center;
            v.pos = p.to_array();
        }
        // Seal EVERY open Voronoi fracture boundary edge back to a jittered inner core point
        // so broken-apart pieces show solid interior cross-section planes instead of hollow shells.
        let mut q_of: Vec<[i32; 3]> = Vec::with_capacity(verts.len());
        for v in &verts {
            q_of.push([
                (v.pos[0] * 1000.0).round() as i32,
                (v.pos[1] * 1000.0).round() as i32,
                (v.pos[2] * 1000.0).round() as i32,
            ]);
        }
        use std::collections::HashSet;
        let mut half_edges: HashSet<([i32; 3], [i32; 3])> = HashSet::with_capacity(indices.len());
        let outer_tri_count = indices.len() / 3;
        for ti in 0..outer_tri_count {
            let a = indices[ti * 3] as usize;
            let b = indices[ti * 3 + 1] as usize;
            let c = indices[ti * 3 + 2] as usize;
            half_edges.insert((q_of[a], q_of[b]));
            half_edges.insert((q_of[b], q_of[c]));
            half_edges.insert((q_of[c], q_of[a]));
        }

        let inner = Vec3::ZERO;
        for ti in 0..outer_tri_count {
            let tri = [
                indices[ti * 3] as usize,
                indices[ti * 3 + 1] as usize,
                indices[ti * 3 + 2] as usize,
            ];
            for e in 0..3 {
                let ia = tri[e];
                let ib = tri[(e + 1) % 3];
                if half_edges.contains(&(q_of[ib], q_of[ia])) {
                    continue; // shared interior mesh edge
                }
                let pa = Vec3::from(verts[ia].pos);
                let pb = Vec3::from(verts[ib].pos);
                // Winding (pb, pa, inner) shares edge pb->pa opposite pa->pb and faces outward from piece centroid
                let mut n = (pa - pb).cross(inner - pb);
                let area2 = n.length();
                if area2 < 1e-6 {
                    continue;
                }
                n /= area2;
                let tan = (pa - pb).normalize_or_zero().extend(1.0);
                let base = verts.len() as u32;
                for p in [pb, pa, inner] {
                    // Planar projection UVs along major cut axis so interior material texture tiles cleanly
                    let uv = if n.y.abs() > 0.7 {
                        [p.x * 0.9 + 0.5, p.z * 0.9 + 0.5]
                    } else if n.x.abs() > n.z.abs() {
                        [p.z * 0.9 + 0.5, p.y * 0.9 + 0.5]
                    } else {
                        [p.x * 0.9 + 0.5, p.y * 0.9 + 0.5]
                    };
                    verts.push(Vertex {
                        pos: p.to_array(),
                        normal: n.to_array(),
                        uv,
                        tangent: tan.to_array(),
                    });
                }
                indices.extend_from_slice(&[base, base + 1, base + 2]);
            }
        }
        pieces.push((CpuMesh { verts, indices }, center, half));
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fracture_preserves_original_triangles() {
        let src = GpuMesh::unit_box_cpu(Vec2::ONE);
        let total_tris = src.indices.len() / 3;
        let pieces = fracture_cpu_mesh(&src, [2, 2, 2]);
        assert!(!pieces.is_empty());
        let sliced_tris: usize = pieces.iter().map(|(m, _, _)| m.indices.len() / 3).sum();
        assert!(sliced_tris >= total_tris);
    }

    #[test]
    fn subdivided_box_normals_stay_flat_in_the_face_center() {
        let m = GpuMesh::subdivided_box_cpu(Vec2::ONE, [2, 2, 2]);
        for v in &m.verts {
            let n = Vec3::from(v.normal);
            assert!((n.length() - 1.0).abs() < 1e-3, "normal not unit: {n:?}");
            let p = Vec3::from(v.pos);
            // Face centres have exactly one axis at ±0.5 and the other two at 0.
            if p.x.abs() < 1e-6 && p.y.abs() < 1e-6 && (p.z.abs() - 0.5).abs() < 1e-6 {
                assert!(
                    (n.z.abs() - 1.0).abs() < 1e-3,
                    "face centre normal tilted: {n:?}"
                );
            }
        }
    }

    #[test]
    fn rounded_box_normal_bends_toward_edges() {
        let flat = rounded_box_normal(Vec3::new(0.5, 0.0, 0.0), 0.5, BOX_EDGE_BEVEL);
        assert!((flat.x - 1.0).abs() < 1e-4);
        let edge = rounded_box_normal(Vec3::new(0.5, 0.5, 0.0), 0.5, BOX_EDGE_BEVEL);
        assert!(edge.x > 0.6 && edge.x < 0.8 && (edge.x - edge.y).abs() < 1e-4);
        let corner = rounded_box_normal(Vec3::splat(0.5), 0.5, BOX_EDGE_BEVEL);
        assert!((corner.x - corner.y).abs() < 1e-4 && (corner.y - corner.z).abs() < 1e-4);
        assert!((corner.length() - 1.0).abs() < 1e-4);
    }
}
