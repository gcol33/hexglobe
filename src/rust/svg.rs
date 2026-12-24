//! The globe as an SVG drawing, made on the CPU.
//!
//! Every point is placed and projected the way the vertex stages of hexify's
//! inst/wgsl/globe.wgsl place it (fold_point(), construction_point(),
//! to_clip()), and cut to the depths and the image the graphics card keeps.
//! The opaque meshes (kind 0) fill a depth buffer over the image in drawing
//! order, as they fill the graphics card's; a triangle or a piece of line is
//! kept where it passes that depth test. The kept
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
pub(crate) fn f32s(bytes: &[u8]) -> Vec<f64> {
    bytes.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c) as f64).collect()
}

fn u32s(bytes: &[u8]) -> Vec<u32> {
    bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}

/// A point in clip space, as to_clip() gives it.
type Clip = [f64; 4];

/// A half-space of clip space: the points whose coordinates, weighted by
/// these four, sum to zero or more.
type Plane = [f64; 4];

fn side(plane: &Plane, c: &Clip) -> f64 {
    plane[0] * c[0] + plane[1] * c[1] + plane[2] * c[2] + plane[3] * c[3]
}

/// A point of the scene and where to_clip() puts it. to_clip() is linear in
/// the point, so a point between two of them lies between them in both.
#[derive(Clone, Copy)]
struct Point {
    world: V3,
    clip: Clip,
}

impl Point {
    fn lerp(a: Point, b: Point, t: f64) -> Point {
        let mut clip = [0.0; 4];
        for (k, c) in clip.iter_mut().enumerate() {
            *c = a.clip[k] * (1.0 - t) + b.clip[k] * t;
        }
        Point { world: mix(a.world, b.world, t), clip }
    }

    fn finite(&self) -> bool {
        self.clip.iter().all(|v| v.is_finite())
    }

    /// Whether the point is ahead of the camera and inside every plane.
    fn inside(&self, planes: &[Plane]) -> bool {
        self.clip[3] > 0.0 && planes.iter().all(|p| side(p, &self.clip) >= 0.0)
    }
}

/// The part of a convex polygon inside every plane. A corner made on an
/// edge is found from the edge's end inside the plane towards the one
/// outside, so that two polygons sharing the edge are cut at the same point.
fn clip_polygon(mut poly: Vec<Point>, planes: &[Plane]) -> Vec<Point> {
    for plane in planes {
        let d: Vec<f64> = poly.iter().map(|p| side(plane, &p.clip)).collect();
        if d.iter().all(|&v| v >= 0.0) {
            continue;
        }
        let n = poly.len();
        let mut cut = Vec::with_capacity(n + 1);
        for i in 0..n {
            let j = (i + 1) % n;
            if d[i] >= 0.0 {
                cut.push(poly[i]);
            }
            if (d[i] >= 0.0) != (d[j] >= 0.0) {
                let (a, b) = if d[i] >= 0.0 { (i, j) } else { (j, i) };
                cut.push(Point::lerp(poly[a], poly[b], d[a] / (d[a] - d[b])));
            }
        }
        poly = cut;
    }
    poly
}

/// The part of the segment from `a` to `b` inside every plane, as fractions
/// of it.
fn clip_segment(a: &Point, b: &Point, planes: &[Plane]) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for plane in planes {
        let (da, db) = (side(plane, &a.clip), side(plane, &b.clip));
        if da < 0.0 && db < 0.0 {
            return None;
        }
        if da < 0.0 {
            t0 = t0.max(da / (da - db));
        } else if db < 0.0 {
            t1 = t1.min(da / (da - db));
        }
    }
    if t0 < t1 {
        Some((t0, t1))
    } else {
        None
    }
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

    /// to_clip().
    fn clip(&self, p: V3) -> Clip {
        let (vw, vh) = (self.viewport[0], self.viewport[1]);
        let side = vw.min(vh);
        let kx = side / vw / self.frame[2];
        let ky = side / vh / self.frame[2];
        if self.perspective {
            let rel = sub(p, self.eye);
            let z = -dot(rel, self.back);
            let x = (self.frame[3] * dot(rel, self.right) - self.frame[0] * z) * kx;
            let y = (self.frame[3] * dot(rel, self.up) - self.frame[1] * z) * ky;
            let (near, far) = (self.viewport[2], self.viewport[3]);
            [x, y, far * (z - near) / (far - near), z]
        } else {
            let x = (dot(p, self.right) - self.frame[0]) * kx;
            let y = (dot(p, self.up) - self.frame[1]) * ky;
            [x, y, 0.5 - 0.25 * dot(p, self.back), 1.0]
        }
    }

    fn point(&self, world: V3) -> Point {
        Point { world, clip: self.clip(world) }
    }

    /// A clip-space point ahead of the camera, divided through: the point in
    /// image pixels from the top left and its depth.
    fn screen(&self, c: Clip) -> Screen {
        let (vw, vh) = (self.viewport[0], self.viewport[1]);
        let w = c[3];
        let per_unit = if self.perspective {
            let (near, far) = (self.viewport[2], self.viewport[3]);
            far * near / ((far - near) * w * w)
        } else {
            0.25
        };
        Screen { x: (c[0] / w + 1.0) * 0.5 * vw, y: (1.0 - c[1] / w) * 0.5 * vh, z: c[2] / w, per_unit }
    }

    /// What the graphics card keeps of clip space, the depths from the near
    /// to the far plane and the image, the image here widened by `margin`
    /// pixels on every side.
    fn kept(&self, margin: f64) -> [Plane; 6] {
        let mx = 1.0 + 2.0 * margin / self.viewport[0];
        let my = 1.0 + 2.0 * margin / self.viewport[1];
        [
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, -1.0, 1.0],
            [1.0, 0.0, 0.0, mx],
            [-1.0, 0.0, 0.0, mx],
            [0.0, 1.0, 0.0, my],
            [0.0, -1.0, 0.0, my],
        ]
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

/// The opaque meshes drawn so far, over a grid of cells on the image: at
/// the centre of every cell, the depth of the nearest triangle there and
/// that triangle's depth as a plane over the image, which reads its depth
/// between cell centres. A cell is a pixel up to DEPTH_CELLS pixels; a
/// larger image is covered by that many cells of several pixels each, so
/// that the grid's memory does not grow with the size a drawing is
/// written at.
struct Depth {
    w: usize,
    h: usize,
    /// Cells per pixel across and down.
    sx: f64,
    sy: f64,
    z: Vec<f64>,
    owner: Vec<u32>,
    planes: Vec<[f64; 3]>,
}

const NO_TRIANGLE: u32 = u32::MAX;

/// The most cells of the depth grid: an image of 4096 by 4096 pixels.
const DEPTH_CELLS: usize = 1 << 24;

impl Depth {
    /// The grid of a `w` by `h` image. Its cells are made when the first
    /// opaque mesh is drawn; until then nothing is hidden.
    fn new(w: u32, h: u32) -> Depth {
        let (iw, ih) = (w as f64, h as f64);
        let k = (DEPTH_CELLS as f64 / (iw * ih)).sqrt().min(1.0);
        let gw = ((iw * k) as usize).clamp(1, (w as usize).min(DEPTH_CELLS));
        let gh = (DEPTH_CELLS / gw).clamp(1, h as usize);
        Depth { w: gw, h: gh, sx: gw as f64 / iw, sy: gh as f64 / ih, z: Vec::new(), owner: Vec::new(), planes: Vec::new() }
    }

    fn cells(&mut self) -> Result<(), String> {
        if !self.z.is_empty() {
            return Ok(());
        }
        let too_large = || "no memory for the depths of the opaque meshes".to_string();
        let n = self.w * self.h;
        self.z.try_reserve_exact(n).map_err(|_| too_large())?;
        self.owner.try_reserve_exact(n).map_err(|_| too_large())?;
        self.z.resize(n, f64::INFINITY);
        self.owner.resize(n, NO_TRIANGLE);
        Ok(())
    }

    fn fill(&mut self, a: Screen, b: Screen, c: Screen) -> Result<(), String> {
        self.cells()?;
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-12 {
            return Ok(());
        }
        // z = gx x + gy y + z0 through the three corners, in pixels.
        let gx = ((b.z - a.z) * (c.y - a.y) - (c.z - a.z) * (b.y - a.y)) / area;
        let gy = ((c.z - a.z) * (b.x - a.x) - (b.z - a.z) * (c.x - a.x)) / area;
        let plane = self.planes.len() as u32;
        self.planes.push([gx, gy, a.z - gx * a.x - gy * a.y]);
        // The corners in cells, where the triangle is read at cell centres.
        let cell = |s: Screen| Screen { x: s.x * self.sx, y: s.y * self.sy, ..s };
        let (a, b, c) = (cell(a), cell(b), cell(c));
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area == 0.0 {
            return Ok(());
        }
        let x0 = (a.x.min(b.x).min(c.x) - 0.5).ceil().max(0.0) as usize;
        let y0 = (a.y.min(b.y).min(c.y) - 0.5).ceil().max(0.0) as usize;
        let x1 = (a.x.max(b.x).max(c.x) - 0.5).floor().min(self.w as f64 - 1.0);
        let y1 = (a.y.max(b.y).max(c.y) - 0.5).floor().min(self.h as f64 - 1.0);
        if x1 < 0.0 || y1 < 0.0 {
            return Ok(());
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
        Ok(())
    }

    /// How far apart two points of the image are, in cells.
    fn cells_between(&self, a: Screen, b: Screen) -> f64 {
        ((b.x - a.x) * self.sx).hypot((b.y - a.y) * self.sy)
    }

    /// Whether a point passes the depth test. The surface's depth at the
    /// point is read from the planes of the triangles nearest at the four
    /// cell centres around it, the farthest of them, give or take
    /// DEPTH_SLACK. Where no opaque mesh was drawn, nothing hides the point.
    fn passes(&self, s: Screen) -> bool {
        if self.z.is_empty() {
            return true;
        }
        let x0 = (s.x * self.sx - 0.5).floor() as i64;
        let y0 = (s.y * self.sy - 0.5).floor() as i64;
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

impl Style {
    /// A line as a stroke: its width in pixels and how much of its colour's
    /// opacity it keeps. fs_line covers a pixel by half the line's width and
    /// half a pixel, less the pixel's distance from the line, and at most
    /// wholly. A line of a pixel or more is covered wholly along its middle
    /// and by half at half its width either side: a stroke of its width. A
    /// thinner one is covered by 0.5 width + 0.5 at most, on the line, and
    /// by nothing that many pixels either side: a stroke 0.5 width + 0.5
    /// wide at that opacity, which lays down as much colour.
    fn stroke(&self) -> (f64, f64) {
        if self.width >= 1.0 {
            (self.width, 1.0)
        } else {
            let cover = 0.5 * self.width + 0.5;
            (cover, cover)
        }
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
    /// from `a` to `b`: one no farther from `a` than `b` is, in a direction
    /// within the tolerance, lies beside the run and not past its end.
    fn along(&self, a: (f64, f64), b: (f64, f64), tol: f64) -> bool {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let d = (dx * dx + dy * dy).sqrt();
        if d <= tol {
            return self.reach <= tol;
        }
        if self.reach > d {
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

/// The points a layer's triangles meet at. Points at one place share an id,
/// so that the meshes of neighbouring faces, and the pieces of triangles cut
/// along one edge, join.
struct Weld {
    ids: HashMap<[i64; 3], usize>,
    at: Vec<(f64, f64)>,
}

impl Weld {
    fn new() -> Weld {
        Weld { ids: HashMap::new(), at: Vec::new() }
    }

    /// A point on the image and its id.
    fn see(&mut self, cam: &Camera, p: &Point) -> (Screen, usize) {
        let s = cam.screen(p.clip);
        let key = p.world.map(|v| (v * 1e6).round() as i64);
        let at = &mut self.at;
        let id = *self.ids.entry(key).or_insert_with(|| {
            at.push((s.x, s.y));
            at.len() - 1
        });
        (s, id)
    }
}

/// A triangle kept of a mesh: the corners of the triangle of the mesh it is
/// a piece of, its own corners on the image and their ids, and the first
/// vertex of the mesh's triangle, which carries its item.
struct Piece {
    world: [V3; 3],
    screen: [Screen; 3],
    ids: [usize; 3],
    first: usize,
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
            while let Some(v) = next.get_mut(&u).and_then(|v| v.pop()) {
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

    // Every vertex placed once, and seen once where it is kept whole.
    let n_vertex = pos.len() / 7;
    let mut placed: Vec<Option<Point>> = vec![None; n_vertex];
    let mut place = |k: usize| -> Result<Point, String> {
        if k >= n_vertex {
            return Err("a layer's index points past its vertices".to_string());
        }
        if placed[k].is_none() {
            let (solid, sphere, face) = vertex(&pos, k)?;
            placed[k] = Some(cam.point(mul(cam.place(solid, sphere, face), 1.0 + style.lift)));
        }
        Ok(placed[k].unwrap())
    };
    let mut seen: Vec<Option<(Screen, usize)>> = vec![None; n_vertex];
    let mut weld = Weld::new();

    // The triangles cut to what the graphics card keeps of them, the piece
    // left of each as a fan of triangles.
    let planes = cam.kept(0.0);
    let mut pieces: Vec<Piece> = Vec::with_capacity(count / 3);
    for t in index[..count].as_chunks::<3>().0 {
        let k = t.map(|k| k as usize);
        let corners = [place(k[0])?, place(k[1])?, place(k[2])?];
        if !corners.iter().all(Point::finite) {
            continue;
        }
        let kept: Vec<(Screen, usize)> = if corners.iter().all(|c| c.inside(&planes)) {
            (0..3).map(|i| *seen[k[i]].get_or_insert_with(|| weld.see(cam, &corners[i]))).collect()
        } else {
            let cut = clip_polygon(corners.to_vec(), &planes);
            if cut.len() < 3 || cut.iter().any(|p| p.clip[3] <= 0.0) {
                continue;
            }
            cut.iter().map(|p| weld.see(cam, p)).collect()
        };
        let world = corners.map(|c| c.world);
        for i in 1..kept.len() - 1 {
            pieces.push(Piece {
                world,
                screen: [kept[0].0, kept[i].0, kept[i + 1].0],
                ids: [kept[0].1, kept[i].1, kept[i + 1].1],
                first: k[0],
            });
        }
    }
    let at = weld.at;
    if layer.kind == 0 {
        for piece in &pieces {
            let s = &piece.screen;
            depth.fill(s[0], s[1], s[2])?;
        }
    }

    let round = cam.roundness();
    let mut fills: Vec<Fill> = Vec::new();
    let mut slot: HashMap<[u8; 4], usize> = HashMap::new();
    for Piece { world: p, screen: s, ids, first } in &pieces {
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

/// The visible parts of the piece of line from `a` to `b`, as fractions of
/// it in order: the depth test is read along the line on screen, every
/// other cell of the depth grid, and a change of side is found by halving.
fn visible_spans(depth: &Depth, a: Screen, b: Screen) -> Vec<(f64, f64)> {
    if depth.z.is_empty() {
        return vec![(0.0, 1.0)];
    }
    let steps = (depth.cells_between(a, b) / 2.0).ceil().max(1.0) as usize;
    let seen: Vec<bool> = (0..=steps).map(|k| depth.passes(Screen::lerp(a, b, k as f64 / steps as f64))).collect();
    // The change of side between two samples, the first of them on the
    // side `inside_at_lo`: the end of the visible part there.
    let edge = |lo: usize, inside_at_lo: bool| {
        let (mut l, mut h) = (lo as f64 / steps as f64, (lo + 1) as f64 / steps as f64);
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
    let mut spans = Vec::new();
    let mut k = 0;
    while k <= steps {
        if !seen[k] {
            k += 1;
            continue;
        }
        let first = k;
        while k < steps && seen[k + 1] {
            k += 1;
        }
        let t0 = if first == 0 { 0.0 } else { edge(first - 1, false) };
        let t1 = if k == steps { 1.0 } else { edge(k, true) };
        spans.push((t0, t1));
        k += 1;
    }
    spans
}

/// The polylines of a layer drawn at one opacity.
struct Strokes {
    opacity: u8,
    lines: Vec<Vec<(f64, f64)>>,
}

fn line_paths(out: &mut String, cam: &Camera, depth: &Depth, layer: &HgLayer, style: &Style) -> Result<(), String> {
    let pts = f32s(layer.points.bytes());
    let segment = u32s(layer.segment.bytes());
    let count = layer.count as usize;
    if count > segment.len() {
        return Err("a layer draws more segments than it holds".to_string());
    }
    let (stroke, ink) = style.stroke();
    if stroke <= 0.0 || style.color[3] <= 0.0 {
        return Ok(());
    }
    let point = |k: usize| -> Result<Point, String> {
        let (solid, sphere, face) = vertex(&pts, k)?;
        Ok(cam.point(mul(cam.place(solid, sphere, face), 1.0 + style.lift)))
    };
    // The image widened by what a stroke and its cap reach past its line.
    let planes = cam.kept(stroke + 1.0);

    // Polylines per opacity, a segment continuing the last one where it
    // starts at the point that one ended on.
    let mut groups: Vec<Strokes> = Vec::new();
    let mut last: Option<(usize, u8)> = None;
    for &start in &segment[..count] {
        let start = start as usize;
        let (a, b) = (point(start)?, point(start + 1)?);
        // vs_line draws nothing of a segment with an end behind the camera.
        let ahead = |p: &Point| p.finite() && p.clip[3] > 0.0;
        let cut = if ahead(&a) && ahead(&b) { clip_segment(&a, &b, &planes) } else { None };
        let Some((c0, c1)) = cut else {
            last = None;
            continue;
        };
        let mut alpha = style.color[3] * ink;
        let world = length(sub(b.world, a.world));
        if style.fade > 0.0 && world > 0.0 {
            let (sa, sb) = (cam.screen(a.clip), cam.screen(b.clip));
            let len = ((sb.x - sa.x).powi(2) + (sb.y - sa.y).powi(2)).sqrt();
            alpha *= smoothstep(3.0, 10.0, len / world * style.fade);
        }
        // Opacity in steps of 1/16, so that lines fading alike share a path.
        let a8 = ((alpha.clamp(0.0, 1.0) * 16.0).round() * 255.0 / 16.0).round() as u8;
        let sa = cam.screen(Point::lerp(a, b, c0).clip);
        let sb = cam.screen(Point::lerp(a, b, c1).clip);
        if a8 == 0 {
            last = None;
            continue;
        }
        let g = match groups.iter().position(|g| g.opacity == a8) {
            Some(g) => g,
            None => {
                groups.push(Strokes { opacity: a8, lines: Vec::new() });
                groups.len() - 1
            }
        };
        let from = last.take();
        for (t0, t1) in visible_spans(depth, sa, sb) {
            let p0 = Screen::lerp(sa, sb, t0);
            let p1 = Screen::lerp(sa, sb, t1);
            if c0 == 0.0 && t0 == 0.0 && from == Some((start, a8)) {
                groups[g].lines.last_mut().unwrap().push((p1.x, p1.y));
            } else {
                groups[g].lines.push(vec![(p0.x, p0.y), (p1.x, p1.y)]);
            }
            if c1 == 1.0 && t1 == 1.0 {
                last = Some((start + 1, a8));
            }
        }
    }

    let c = rgba8(style.color);
    for Strokes { opacity: a8, lines } in groups {
        if lines.is_empty() {
            continue;
        }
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
            num(stroke, 3)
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
    let mut depth = Depth::new(w, h);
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
