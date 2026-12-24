//! The globe as an SVG drawing, made on the CPU.
//!
//! Every point is placed and projected the way the vertex stages of hexify's
//! inst/wgsl/globe.wgsl place it (fold_point(), construction_point(),
//! to_clip()). The opaque meshes (kind 0) fill a depth buffer at the image's
//! pixels in drawing order, as they fill the graphics card's; a triangle or
//! a piece of line is kept where it passes that depth test. The kept
//! triangles of a layer are joined, per colour, into the outline of their
//! union, so that a layer is one path per colour with no seams between its
//! triangles, and the kept pieces of a layer's lines are joined into
//! polylines. The ISEA grid found per pixel (kind 2) has no outline to draw;
//! the scene gives its cells as a mesh (kind 1) and its borders as lines
//! (kind 3) instead.

use crate::{HgLayer, HgScene};
use std::collections::HashMap;
use std::fmt::Write;

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}
fn mix(a: V3, b: V3, t: f64) -> V3 {
    add(mul(a, 1.0 - t), mul(b, t))
}
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Little-endian 32-bit floats.
fn f32s(bytes: &[u8]) -> Vec<f64> {
    bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64).collect()
}

fn u32s(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// The Camera uniform of globe.wgsl.
struct Camera {
    right: V3,
    up: V3,
    back: V3,
    eye: V3,
    perspective: bool,
    frame: [f64; 4],
    viewport: [f64; 4],
    light: V3,
    fold: f64,
    stage: [f64; 4],
    centres: Vec<V3>,
}

impl Camera {
    fn read(bytes: &[u8]) -> Result<Camera, String> {
        if bytes.len() != 448 {
            return Err("the camera uniform is 112 floats".to_string());
        }
        let f = f32s(bytes);
        let v3 = |o: usize| [f[o], f[o + 1], f[o + 2]];
        let v4 = |o: usize| [f[o], f[o + 1], f[o + 2], f[o + 3]];
        Ok(Camera {
            right: v3(0),
            up: v3(4),
            back: v3(8),
            eye: v3(12),
            perspective: f[15] > 0.5,
            frame: v4(16),
            viewport: v4(20),
            light: v3(24),
            fold: f[27],
            stage: v4(28),
            centres: (0..20).map(|k| v3(32 + 4 * k)).collect(),
        })
    }

    /// fold_point() without the lift.
    fn place(&self, solid: V3, sphere: V3, face: usize) -> V3 {
        if self.stage[1] > 0.5 {
            self.construction_point(solid, sphere, face)
        } else {
            mix(solid, sphere, self.fold)
        }
    }

    /// construction_point(): the point of a vertex on face `f` at step
    /// stage.x of Lambert's construction.
    fn construction_point(&self, solid: V3, s: V3, f: usize) -> V3 {
        let t = self.stage[0];
        let r1 = self.stage[2];
        let c = self.centres[f.min(19)];
        let n = mul(solid, self.stage[3] / r1);
        let r = length(sub(s, c));
        let off = sub(s, mul(c, dot(s, c)));
        let len = length(off);
        let d = if len > 0.0 { mul(off, 1.0 / len) } else { [0.0; 3] };
        let half_z = (0.5 * r).atan2((1.0 - 0.25 * r * r).max(0.0).sqrt());
        let b = sub(n, c);
        let turn = dot(cross(d, b), c).atan2(dot(d, b));
        let across = cross(c, d);
        if self.stage[1] > 1.5 {
            let u = (t / 3.0).clamp(0.0, 1.0);
            let (st, ct) = (u * turn).sin_cos();
            let (sd, cd) = ((1.0 - u) * half_z).sin_cos();
            let dir = add(mul(d, ct), mul(across, st));
            let rho = lerp(r, r1 * length(b), u);
            return add(mul(c, lerp(1.0, r1, u)), mul(sub(mul(dir, cd), mul(c, sd)), rho));
        }
        if t <= 1.0 {
            let (sn, cs) = ((1.0 - t.max(0.0)) * half_z).sin_cos();
            return add(c, mul(sub(mul(d, cs), mul(c, sn)), r));
        }
        if t <= 2.0 {
            let u = t - 1.0;
            let (st, ct) = (u * turn).sin_cos();
            return add(c, mul(add(mul(d, ct), mul(across, st)), lerp(r, length(b), u)));
        }
        mul(n, lerp(1.0, r1, (t - 2.0).min(1.0)))
    }

    /// roundness(): 1 on the sphere, 0 on flat faces.
    fn roundness(&self) -> f64 {
        if self.stage[1] < 0.5 {
            self.fold
        } else if self.stage[1] > 1.5 {
            1.0 - (self.stage[0] / 3.0).clamp(0.0, 1.0)
        } else {
            1.0 - self.stage[0].clamp(0.0, 1.0)
        }
    }

    /// to_clip(), divided through: the point in image pixels from the top
    /// left and its depth, or None behind a perspective camera.
    fn project(&self, p: V3) -> Option<Screen> {
        let (vw, vh) = (self.viewport[0], self.viewport[1]);
        let side = vw.min(vh);
        let kx = side / vw / self.frame[2];
        let ky = side / vh / self.frame[2];
        let (x, y, z, w, per_unit) = if self.perspective {
            let rel = sub(p, self.eye);
            let z = -dot(rel, self.back);
            let x = (self.frame[3] * dot(rel, self.right) - self.frame[0] * z) * kx;
            let y = (self.frame[3] * dot(rel, self.up) - self.frame[1] * z) * ky;
            let (near, far) = (self.viewport[2], self.viewport[3]);
            (x, y, far * (z - near) / (far - near), z, far * near / ((far - near) * z * z))
        } else {
            let x = (dot(p, self.right) - self.frame[0]) * kx;
            let y = (dot(p, self.up) - self.frame[1]) * ky;
            (x, y, 0.5 - 0.25 * dot(p, self.back), 1.0, 0.25)
        };
        if w <= 0.0 {
            return None;
        }
        Some(Screen { x: (x / w + 1.0) * 0.5 * vw, y: (1.0 - y / w) * 0.5 * vh, z: z / w, per_unit })
    }
}

/// A point on the image: pixels from the top left, its depth as the depth
/// test reads it, and how much that depth changes per sphere radius
/// towards the camera there.
#[derive(Clone, Copy)]
struct Screen {
    x: f64,
    y: f64,
    z: f64,
    per_unit: f64,
}

impl Screen {
    fn lerp(a: Screen, b: Screen, t: f64) -> Screen {
        Screen { x: lerp(a.x, b.x, t), y: lerp(a.y, b.y, t), z: lerp(a.z, b.z, t), per_unit: lerp(a.per_unit, b.per_unit, t) }
    }
}

/// How far behind the surface, in sphere radii, a point still passes the
/// depth test. The surface is read from flat triangles, which near the rim
/// of the sphere or across a crease of the solid lie up to a few thousandths
/// of a radius off the surface a pixel away; the front and back of the
/// globe are farther apart than this everywhere but within a hundredth of a
/// pixel of the rim.
const DEPTH_SLACK: f64 = 0.01;

/// Points of a ring or line within this many pixels of the straight run
/// through their neighbours are dropped; coordinates are written to a tenth
/// of a pixel.
const THIN_PX: f64 = 0.1;

/// The opaque meshes drawn so far: at the centre of every pixel, the depth
/// of the nearest triangle there and that triangle's depth as a plane over
/// the image, which reads its depth between pixel centres.
struct Depth {
    w: usize,
    h: usize,
    z: Vec<f64>,
    owner: Vec<u32>,
    planes: Vec<[f64; 3]>,
}

const NO_TRIANGLE: u32 = u32::MAX;

impl Depth {
    fn new(w: u32, h: u32) -> Result<Depth, String> {
        let too_large = || "the image is too large for a depth at every one of its pixels".to_string();
        let n = (w as usize).checked_mul(h as usize).ok_or_else(too_large)?;
        let mut z: Vec<f64> = Vec::new();
        let mut owner: Vec<u32> = Vec::new();
        z.try_reserve_exact(n).map_err(|_| too_large())?;
        owner.try_reserve_exact(n).map_err(|_| too_large())?;
        z.resize(n, f64::INFINITY);
        owner.resize(n, NO_TRIANGLE);
        Ok(Depth { w: w as usize, h: h as usize, z, owner, planes: Vec::new() })
    }

    fn fill(&mut self, a: Screen, b: Screen, c: Screen) {
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-12 {
            return;
        }
        // z = gx x + gy y + z0 through the three corners.
        let gx = ((b.z - a.z) * (c.y - a.y) - (c.z - a.z) * (b.y - a.y)) / area;
        let gy = ((c.z - a.z) * (b.x - a.x) - (b.z - a.z) * (c.x - a.x)) / area;
        let plane = self.planes.len() as u32;
        self.planes.push([gx, gy, a.z - gx * a.x - gy * a.y]);
        let x0 = (a.x.min(b.x).min(c.x) - 0.5).ceil().max(0.0) as usize;
        let y0 = (a.y.min(b.y).min(c.y) - 0.5).ceil().max(0.0) as usize;
        let x1 = (a.x.max(b.x).max(c.x) - 0.5).floor().min(self.w as f64 - 1.0);
        let y1 = (a.y.max(b.y).max(c.y) - 0.5).floor().min(self.h as f64 - 1.0);
        if x1 < 0.0 || y1 < 0.0 {
            return;
        }
        for py in y0..=(y1 as usize) {
            let sy = py as f64 + 0.5;
            for px in x0..=(x1 as usize) {
                let sx = px as f64 + 0.5;
                let wa = ((b.x - sx) * (c.y - sy) - (b.y - sy) * (c.x - sx)) / area;
                let wb = ((c.x - sx) * (a.y - sy) - (c.y - sy) * (a.x - sx)) / area;
                let wc = 1.0 - wa - wb;
                if wa < 0.0 || wb < 0.0 || wc < 0.0 {
                    continue;
                }
                let z = wa * a.z + wb * b.z + wc * c.z;
                let k = py * self.w + px;
                if z < self.z[k] {
                    self.z[k] = z;
                    self.owner[k] = plane;
                }
            }
        }
    }

    /// Whether a point passes the depth test. The surface's depth at the
    /// point is read from the planes of the triangles nearest at the four
    /// pixel centres around it, the farthest of them, give or take
    /// DEPTH_SLACK. Where no opaque mesh was drawn, nothing hides the point.
    fn passes(&self, s: Screen) -> bool {
        let x0 = (s.x - 0.5).floor() as i64;
        let y0 = (s.y - 0.5).floor() as i64;
        let mut far = f64::NEG_INFINITY;
        for py in y0..=(y0 + 1) {
            for px in x0..=(x0 + 1) {
                if px < 0 || py < 0 || px >= self.w as i64 || py >= self.h as i64 {
                    continue;
                }
                let owner = self.owner[py as usize * self.w + px as usize];
                if owner == NO_TRIANGLE {
                    continue;
                }
                let p = self.planes[owner as usize];
                far = far.max(p[0] * s.x + p[1] * s.y + p[2]);
            }
        }
        !far.is_finite() || s.z <= far + DEPTH_SLACK * s.per_unit
    }
}

/// A layer's uniform: colour, then lift, line width, shaded, coloured by
/// value, then the cell width lines fade by.
struct Style {
    color: [f64; 4],
    lift: f64,
    width: f64,
    shaded: bool,
    ramped: bool,
    fade: f64,
}

impl Style {
    fn read(bytes: &[u8]) -> Result<Style, String> {
        let f = f32s(bytes);
        if f.len() < 9 {
            return Err("a layer's uniform is 12 floats".to_string());
        }
        Ok(Style {
            color: [f[0], f[1], f[2], f[3]],
            lift: f[4],
            width: f[5],
            shaded: f[6] > 0.5,
            ramped: f[7] > 0.5,
            fade: f[8],
        })
    }
}

/// A colour as 8-bit RGBA.
fn rgba8(c: [f64; 4]) -> [u8; 4] {
    let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [q(c[0]), q(c[1]), q(c[2]), q(c[3])]
}

fn paint(c: [u8; 4], what: &str) -> String {
    let mut s = format!("{}=\"#{:02x}{:02x}{:02x}\"", what, c[0], c[1], c[2]);
    if c[3] < 255 {
        let _ = write!(s, " {}-opacity=\"{}\"", what, num(c[3] as f64 / 255.0, 3));
    }
    s
}

/// A number with at most `digits` decimals, without trailing zeros.
fn num(v: f64, digits: usize) -> String {
    let s = format!("{:.*}", digits, v);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" {
        "0".to_string()
    } else {
        s
    }
}

fn xy(out: &mut String, cmd: char, p: (f64, f64)) {
    let _ = write!(out, "{}{} {}", cmd, num(p.0, 1), num(p.1, 1));
}

/// The points dropped since the last one kept, `a`, as what they ask of the
/// next point kept: the farthest of them from `a`, and the directions from
/// `a` that pass within the tolerance of every one of them, as angles from
/// `base`, the direction of the first of them farther than the tolerance.
struct Dropped {
    reach: f64,
    base: Option<f64>,
    lo: f64,
    hi: f64,
}

/// An angle brought into -pi to pi.
fn wrap(angle: f64) -> f64 {
    let t = std::f64::consts::TAU;
    angle - t * (angle / t).round()
}

impl Dropped {
    fn new() -> Dropped {
        Dropped { reach: 0.0, base: None, lo: 0.0, hi: 0.0 }
    }

    fn add(&mut self, a: (f64, f64), p: (f64, f64), tol: f64) {
        let (dx, dy) = (p.0 - a.0, p.1 - a.1);
        let d = (dx * dx + dy * dy).sqrt();
        self.reach = self.reach.max(d);
        if d <= tol {
            return;
        }
        let (angle, half) = (dy.atan2(dx), (tol / d).asin());
        match self.base {
            None => {
                self.base = Some(angle);
                self.lo = -half;
                self.hi = half;
            }
            Some(base) => {
                let rel = wrap(angle - base);
                self.lo = self.lo.max(rel - half);
                self.hi = self.hi.min(rel + half);
            }
        }
    }

    /// Whether every dropped point lies within `tol` of the straight run
    /// from `a` to `b`.
    fn along(&self, a: (f64, f64), b: (f64, f64), tol: f64) -> bool {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let d = (dx * dx + dy * dy).sqrt();
        if d <= tol {
            return self.reach <= tol;
        }
        if self.reach > d + tol {
            return false;
        }
        match self.base {
            None => true,
            Some(base) => {
                let rel = wrap(dy.atan2(dx) - base);
                self.lo <= rel && rel <= self.hi
            }
        }
    }
}

/// Drops points of a ring or polyline, each within `tol` pixels of the
/// straight run between the points kept on either side of it.
fn thin(points: &[(f64, f64)], closed: bool, tol: f64) -> Vec<(f64, f64)> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    let n = points.len();
    out.push(points[0]);
    let mut dropped = Dropped::new();
    for i in 1..n {
        let p = points[i];
        if !closed && i == n - 1 {
            out.push(p);
            break;
        }
        let a = *out.last().unwrap();
        let b = if i + 1 < n { points[i + 1] } else { out[0] };
        dropped.add(a, p, tol);
        if !dropped.along(a, b, tol) {
            out.push(p);
            dropped = Dropped::new();
        }
    }
    out
}

/// Positions and faces of a layer's mesh vertices or line points: seven
/// floats each, solid, sphere, face.
fn vertex(f: &[f64], k: usize) -> Result<(V3, V3, usize), String> {
    let o = 7 * k;
    if o + 7 > f.len() {
        return Err("a layer points past its positions".to_string());
    }
    Ok(([f[o], f[o + 1], f[o + 2]], [f[o + 3], f[o + 4], f[o + 5]], f[o + 6].max(0.0) as usize))
}

/// The triangles of one colour, as vertex ids shared across the layer, kept
/// in the order their colour first appears.
struct Fill {
    color: [u8; 4],
    tris: Vec<[usize; 3]>,
}

/// The outline of a union of triangles: their edges with every edge that
/// meets its reverse removed, chained into rings. The triangles are turned
/// one way on screen first, so that the winding number of the rings is, at
/// every point, the number of triangles covering it, and the nonzero rule
/// fills their union.
fn outline(tris: &[[usize; 3]], at: &[(f64, f64)]) -> Vec<Vec<(f64, f64)>> {
    let mut edges: HashMap<(usize, usize), i64> = HashMap::new();
    for t in tris {
        let (a, b, c) = (at[t[0]], at[t[1]], at[t[2]]);
        let turn = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        let t = if turn < 0.0 { [t[0], t[2], t[1]] } else { *t };
        for k in 0..3 {
            let (u, v) = (t[k], t[(k + 1) % 3]);
            if u == v {
                continue;
            }
            match edges.get_mut(&(v, u)) {
                Some(n) if *n > 0 => *n -= 1,
                _ => *edges.entry((u, v)).or_insert(0) += 1,
            }
        }
    }
    let mut next: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut keys: Vec<(usize, usize)> = edges.iter().filter(|(_, n)| **n > 0).map(|(e, _)| *e).collect();
    keys.sort_unstable();
    for (u, v) in keys {
        for _ in 0..edges[&(u, v)] {
            next.entry(u).or_default().push(v);
        }
    }
    let mut starts: Vec<usize> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut rings = Vec::new();
    for s in starts {
        while next.get(&s).map(|v| !v.is_empty()).unwrap_or(false) {
            let mut ring = vec![at[s]];
            let mut u = s;
            loop {
                let v = match next.get_mut(&u).and_then(|v| v.pop()) {
                    Some(v) => v,
                    None => break,
                };
                if v == s {
                    break;
                }
                ring.push(at[v]);
                u = v;
            }
            if ring.len() >= 3 {
                rings.push(ring);
            }
        }
    }
    rings
}

fn mesh_paths(out: &mut String, cam: &Camera, depth: &mut Depth, layer: &HgLayer, style: &Style) -> Result<(), String> {
    let pos = f32s(layer.pos.bytes());
    let index = u32s(layer.index.bytes());
    let count = layer.count as usize;
    if count > index.len() {
        return Err("a layer draws more indices than it holds".to_string());
    }
    let item = u32s(layer.item.bytes());
    let values = f32s(layer.values.bytes());
    let ramp = f32s(layer.ramp.bytes());
    let n_ramp = ramp.len() / 4;

    // Every vertex placed once; vertices at one place share an id, so that
    // the meshes of neighbouring faces join.
    let n_vertex = pos.len() / 7;
    let mut placed: Vec<Option<(V3, Option<Screen>)>> = vec![None; n_vertex];
    let mut ids: Vec<usize> = vec![usize::MAX; n_vertex];
    let mut at: Vec<(f64, f64)> = Vec::new();
    let mut weld: HashMap<[i64; 3], usize> = HashMap::new();
    let mut place = |k: usize| -> Result<(V3, Option<Screen>, usize), String> {
        if k >= n_vertex {
            return Err("a layer's index points past its vertices".to_string());
        }
        if placed[k].is_none() {
            let (solid, sphere, face) = vertex(&pos, k)?;
            let p = mul(cam.place(solid, sphere, face), 1.0 + style.lift);
            let s = cam.project(p);
            let key = [(p[0] * 1e6).round() as i64, (p[1] * 1e6).round() as i64, (p[2] * 1e6).round() as i64];
            ids[k] = *weld.entry(key).or_insert_with(|| {
                at.push(s.map(|s| (s.x, s.y)).unwrap_or((0.0, 0.0)));
                at.len() - 1
            });
            placed[k] = Some((p, s));
        }
        let (p, s) = placed[k].unwrap();
        Ok((p, s, ids[k]))
    };

    let mut tris: Vec<([V3; 3], [Screen; 3], [usize; 3], usize)> = Vec::with_capacity(count / 3);
    for t in index[..count].chunks_exact(3) {
        let (pa, sa, ia) = place(t[0] as usize)?;
        let (pb, sb, ib) = place(t[1] as usize)?;
        let (pc, sc, ic) = place(t[2] as usize)?;
        if let (Some(sa), Some(sb), Some(sc)) = (sa, sb, sc) {
            tris.push(([pa, pb, pc], [sa, sb, sc], [ia, ib, ic], t[0] as usize));
        }
    }
    drop(place);
    if layer.kind == 0 {
        for (_, s, _, _) in &tris {
            depth.fill(s[0], s[1], s[2]);
        }
    }

    let round = cam.roundness();
    let mut fills: Vec<Fill> = Vec::new();
    let mut slot: HashMap<[u8; 4], usize> = HashMap::new();
    for (p, s, ids, first) in &tris {
        let centre = Screen {
            x: (s[0].x + s[1].x + s[2].x) / 3.0,
            y: (s[0].y + s[1].y + s[2].y) / 3.0,
            z: (s[0].z + s[1].z + s[2].z) / 3.0,
            per_unit: (s[0].per_unit + s[1].per_unit + s[2].per_unit) / 3.0,
        };
        if !depth.passes(centre) {
            continue;
        }
        let mut color = style.color;
        if style.ramped && n_ramp > 0 {
            let v = item.get(*first).and_then(|i| values.get(*i as usize)).copied().unwrap_or(-1.0);
            if v >= 0.0 {
                let k = ((v * (n_ramp - 1) as f64).round() as usize).min(n_ramp - 1);
                color = [ramp[4 * k], ramp[4 * k + 1], ramp[4 * k + 2], ramp[4 * k + 3]];
            }
        }
        if style.shaded {
            let mut n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            let l = length(n);
            if l > 0.0 {
                n = mul(n, 1.0 / l);
                if dot(n, add(add(p[0], p[1]), p[2])) < 0.0 {
                    n = mul(n, -1.0);
                }
                let shade = 0.80 + 0.20 * dot(n, cam.light).max(0.0);
                let k = lerp(shade, 1.0, round);
                color = [color[0] * k, color[1] * k, color[2] * k, color[3]];
            }
        }
        let c = rgba8(color);
        if c[3] == 0 {
            continue;
        }
        let k = *slot.entry(c).or_insert_with(|| {
            fills.push(Fill { color: c, tris: Vec::new() });
            fills.len() - 1
        });
        fills[k].tris.push(*ids);
    }

    for f in &fills {
        let rings = outline(&f.tris, &at);
        if rings.is_empty() {
            continue;
        }
        let mut d = String::new();
        for ring in rings {
            let ring = thin(&ring, true, THIN_PX);
            if ring.len() < 3 {
                continue;
            }
            xy(&mut d, 'M', ring[0]);
            for &p in &ring[1..] {
                xy(&mut d, 'L', p);
            }
            d.push('Z');
        }
        if !d.is_empty() {
            let _ = writeln!(out, "<path d=\"{}\" {}/>", d, paint(f.color, "fill"));
        }
    }
    Ok(())
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The visible part of the piece of line from `a` to `b`, as fractions of
/// it: the depth test is read along the line on screen, and a change of
/// side is found by halving.
fn visible_span(depth: &Depth, a: Screen, b: Screen) -> Option<(f64, f64)> {
    let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
    let steps = (len / 2.0).ceil().max(1.0) as usize;
    let seen: Vec<bool> = (0..=steps).map(|k| depth.passes(Screen::lerp(a, b, k as f64 / steps as f64))).collect();
    let first = seen.iter().position(|&v| v)?;
    let last = seen.iter().rposition(|&v| v)?;
    let edge = |lo: usize, hi: usize, inside_at_lo: bool| {
        let (mut l, mut h) = (lo as f64 / steps as f64, hi as f64 / steps as f64);
        for _ in 0..12 {
            let m = 0.5 * (l + h);
            if depth.passes(Screen::lerp(a, b, m)) == inside_at_lo {
                l = m;
            } else {
                h = m;
            }
        }
        if inside_at_lo { l } else { h }
    };
    let t0 = if first == 0 { 0.0 } else { edge(first - 1, first, false) };
    let t1 = if last == steps { 1.0 } else { edge(last, last + 1, true) };
    Some((t0, t1))
}

fn line_paths(out: &mut String, cam: &Camera, depth: &Depth, layer: &HgLayer, style: &Style) -> Result<(), String> {
    let pts = f32s(layer.points.bytes());
    let segment = u32s(layer.segment.bytes());
    let count = layer.count as usize;
    if count > segment.len() {
        return Err("a layer draws more segments than it holds".to_string());
    }
    if style.width <= 0.0 || style.color[3] <= 0.0 {
        return Ok(());
    }
    let point = |k: usize| -> Result<(V3, Option<Screen>), String> {
        let (solid, sphere, face) = vertex(&pts, k)?;
        let p = mul(cam.place(solid, sphere, face), 1.0 + style.lift);
        Ok((p, cam.project(p)))
    };

    // Polylines per opacity, a segment continuing the last one where it
    // starts at the point that one ended on.
    let mut groups: Vec<(u8, Vec<Vec<(f64, f64)>>)> = Vec::new();
    let mut last: Option<(usize, u8)> = None;
    for &start in &segment[..count] {
        let start = start as usize;
        let (pa, sa) = point(start)?;
        let (pb, sb) = point(start + 1)?;
        let (sa, sb) = match (sa, sb) {
            (Some(a), Some(b)) => (a, b),
            _ => {
                last = None;
                continue;
            }
        };
        let mut alpha = style.color[3];
        let world = length(sub(pb, pa));
        if style.fade > 0.0 && world > 0.0 {
            let len = ((sb.x - sa.x).powi(2) + (sb.y - sa.y).powi(2)).sqrt();
            alpha *= smoothstep(3.0, 10.0, len / world * style.fade);
        }
        // Opacity in steps of 1/16, so that lines fading alike share a path.
        let a8 = ((alpha.clamp(0.0, 1.0) * 16.0).round() * 255.0 / 16.0).round() as u8;
        let (t0, t1) = match visible_span(depth, sa, sb) {
            Some(span) if a8 > 0 => span,
            _ => {
                last = None;
                continue;
            }
        };
        let p0 = Screen::lerp(sa, sb, t0);
        let p1 = Screen::lerp(sa, sb, t1);
        let g = match groups.iter().position(|(o, _)| *o == a8) {
            Some(g) => g,
            None => {
                groups.push((a8, Vec::new()));
                groups.len() - 1
            }
        };
        let joins = t0 == 0.0 && last == Some((start, a8));
        if joins {
            groups[g].1.last_mut().unwrap().push((p1.x, p1.y));
        } else {
            groups[g].1.push(vec![(p0.x, p0.y), (p1.x, p1.y)]);
        }
        last = if t1 == 1.0 { Some((start + 1, a8)) } else { None };
    }

    let c = rgba8(style.color);
    for (a8, lines) in groups {
        let mut d = String::new();
        for line in lines {
            let line = thin(&line, false, THIN_PX);
            xy(&mut d, 'M', line[0]);
            for &p in &line[1..] {
                xy(&mut d, 'L', p);
            }
        }
        let _ = writeln!(
            out,
            "<path d=\"{}\" fill=\"none\" {} stroke-width=\"{}\" stroke-linecap=\"square\" stroke-linejoin=\"round\"/>",
            d,
            paint([c[0], c[1], c[2], a8], "stroke"),
            num(style.width, 3)
        );
    }
    Ok(())
}

/// The scene as the text of an SVG file.
pub fn render_svg(scene: &HgScene, layers: &[HgLayer]) -> Result<Vec<u8>, String> {
    let (w, h) = (scene.width, scene.height);
    if w == 0 || h == 0 {
        return Err("the image needs a positive width and height".to_string());
    }
    let cam = Camera::read(scene.camera.bytes())?;
    let mut depth = Depth::new(w, h)?;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">"
    );
    let bg = f32s(scene.background.bytes());
    if bg.len() == 4 && bg[3] > 0.0 {
        let _ = writeln!(out, "<rect width=\"{w}\" height=\"{h}\" {}/>", paint(rgba8([bg[0], bg[1], bg[2], bg[3]]), "fill"));
    }
    for (i, layer) in layers.iter().enumerate() {
        let style = Style::read(layer.uniform.bytes())?;
        match layer.kind {
            0 | 1 => mesh_paths(&mut out, &cam, &mut depth, layer, &style)?,
            2 => {
                return Err(format!(
                    "layer {} is an ISEA grid found per pixel on the graphics card; an SVG takes \
                     its cells as a mesh (kind 1) and their borders as lines (kind 3)",
                    i + 1
                ))
            }
            3 => line_paths(&mut out, &cam, &depth, layer, &style)?,
            k => return Err(format!("unknown layer kind {}", k)),
        }
    }
    out.push_str("</svg>\n");
    Ok(out.into_bytes())
}
