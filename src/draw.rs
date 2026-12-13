// Points are passed as plain coordinates, so the argument lists get long.
#![allow(clippy::too_many_arguments)]

use crate::state::{BANDS, BLOCK, HALF, State, TALL, hash};
use crate::theme::{BEAT, Colors, DROP, FAR, GRID, HOT, LIT, NEAR, RESET};

pub const MAX_LOD: usize = 4;

const Z_NEAR: f64 = 0.12; // near clipping plane

// Focal length as a share of half the panel. A flat panel gets a wider lens,
// or it only shows a strip of the towers.
const LENS: f64 = 1.19;
const TELE: f64 = 2.75;
const WIDE: f64 = 0.6;

// View distances in blocks, by lod.
const VIEW_DIST: [f64; MAX_LOD] = [6.0, 5.0, 4.0, 3.0];
const GRID_DIST: [f64; MAX_LOD] = [3.6, 3.0, 2.4, 1.8];
const CODE_DIST: [f64; MAX_LOD] = [3.2, 2.6, 2.0, 1.5];
const SCAN_DIST: f64 = 3.5;
const BACK_DIST: f64 = 2.0; // back edges show through the glass up to here

const EMPTY: f64 = 0.1; // share of lots without a tower
const BREATHE: f64 = 0.25; // how much a tower grows with its band

const FACE: f64 = 0.85; // glass one face adds
const FADE: f64 = 0.5; // how much thinner the glass is at the top of a face
const PAD: f64 = 0.8; // half the width of the glow under a tower

// Code on the faces.
const LINE: f64 = 0.14; // line height
const MARGIN: f64 = 0.1;
const INDENT: f64 = 0.1;
const BLANK: f64 = 0.25; // share of blank lines
const REVEAL: f64 = 0.4; // share of a face that has code when a cycle starts
const LINE_GAP: f64 = 4.0; // least distance between two lines, in dots
const FLASH: f64 = 0.12; // s a hi-hat lights its lines

// What the pulse of the beat does: zoom in, taller towers, denser glass, and
// edges this many shades brighter.
const ZOOM: f64 = 0.06;
const JUMP: f64 = 0.1;
const GLASS_PUMP: f64 = 0.9;
const EDGE_PUMP: f64 = 1.2;

const GRID_STEP: f64 = BLOCK / 4.0;
const SCAN_TIME: f64 = 0.45;
const SCAN_TOP: f64 = 1.7 * TALL; // how high the frame of light rises
const PULSE_LIFE: f64 = 0.9;
const PULSE_SPEED: f64 = 16.0;
const PULSE_TAIL: f64 = 2.2;
const PULSE_WIDTH: f64 = 0.05; // between two of its three lines
const PULSE_SHINE: f64 = 0.35; // half the width of its shine

// Braille bit of each dot in a cell, row by row.
pub const DOT: [u8; 8] = [1, 8, 2, 16, 4, 32, 64, 128];

// Dot patterns for dotted glass, two per level from thin to dense. The two
// alternate from cell to cell so the dots don't line up.
const STIPPLE: [u8; 8] = [0x02, 0x20, 0x21, 0x0C, 0x15, 0x15, 0x95, 0x95];

// Corners of a tower, going around it.
const CX: [f64; 4] = [-HALF, HALF, HALF, -HALF];
const CZ: [f64; 4] = [-HALF, -HALF, HALF, HALF];

#[derive(Default)]
pub struct Canvas {
    pub lod: usize, // level of detail: 1 draws everything, higher numbers less

    // pulse scales how much of the beat shows: 0 is off, 2 is double.
    pulse: f64,

    // Per cell: its dots and its tier. haze is the glass of each row as a
    // difference array, with one entry more than the row has cells.
    dots: Vec<u8>,
    tiers: Vec<u8>,
    haze: Vec<f64>,

    // Per-frame state.

    // Panel size in dots and in cells.
    w: f64,
    h: f64,
    cols: usize,
    rows: usize,

    half_w: f64,
    half_h: f64,
    focal: f64,

    // Camera position.
    ex: f64,
    ey: f64,
    ez: f64,

    // World to view.
    m11: f64,
    m12: f64,
    m13: f64,
    m21: f64,
    m22: f64,
    m23: f64,
    m31: f64,
    m32: f64,
    m33: f64,

    fwd_x: f64,
    fwd_z: f64,
    spread: f64,
    view_dist: f64,

    // s.thump and s.snap, scaled by pulse.
    thump: f64,
    snap: f64,

    scan: Option<f64>, // height of the frame of light
    glass_on: bool,

    // Scratch: corners of a tower in view space at the ground (g) and the
    // roof (r), the quad to fill (q) and its projection (p).
    gx: [f64; 4],
    gy: [f64; 4],
    gz: [f64; 4],
    rx: [f64; 4],
    ry: [f64; 4],
    rz: [f64; 4],
    qx: [f64; 4],
    qy: [f64; 4],
    qz: [f64; 4],

    // Clipping adds corners.
    px: [f64; 8],
    py: [f64; 8],
}

impl Canvas {
    pub fn new(pulse: f64) -> Canvas {
        Canvas {
            lod: 1,
            pulse,
            ..Default::default()
        }
    }

    pub fn resize(&mut self, rows: usize, cols: usize) {
        self.rows = rows;
        self.cols = cols;
        self.w = (cols * 2) as f64;
        self.h = (rows * 4) as f64;
        self.dots = vec![0; rows * cols];
        self.tiers = vec![0; rows * cols];
        self.haze = vec![0.0; rows * (cols + 1)];
    }

    // Draws a line between two points in view space (x right, y up, z away
    // from the camera). It is clipped to the near plane and the panel first,
    // so a long line only costs as much as its visible part.
    fn seg(
        &mut self,
        mut ax: f64,
        mut ay: f64,
        mut az: f64,
        mut bx: f64,
        mut by: f64,
        mut bz: f64,
        tier: u8,
    ) {
        if az < Z_NEAR {
            if bz < Z_NEAR {
                return;
            }
            let t = (Z_NEAR - az) / (bz - az);
            (ax, ay, az) = (ax + (bx - ax) * t, ay + (by - ay) * t, Z_NEAR);
        } else if bz < Z_NEAR {
            let t = (Z_NEAR - bz) / (az - bz);
            (bx, by, bz) = (bx + (ax - bx) * t, by + (ay - by) * t, Z_NEAR);
        }
        let mut x0 = self.half_w + self.focal * ax / az;
        let mut y0 = self.half_h - self.focal * ay / az;
        let mut dx = self.half_w + self.focal * bx / bz - x0;
        let mut dy = self.half_h - self.focal * by / bz - y0;
        let (mut t0, mut t1) = (0.0, 1.0);
        if dx > 0.0 {
            t0 = f64::max(t0, -x0 / dx);
            t1 = f64::min(t1, (self.w - 0.001 - x0) / dx);
        } else if dx < 0.0 {
            t0 = f64::max(t0, (self.w - 0.001 - x0) / dx);
            t1 = f64::min(t1, -x0 / dx);
        } else if !(0.0..self.w).contains(&x0) {
            return;
        }
        if dy > 0.0 {
            t0 = f64::max(t0, -y0 / dy);
            t1 = f64::min(t1, (self.h - 0.001 - y0) / dy);
        } else if dy < 0.0 {
            t0 = f64::max(t0, (self.h - 0.001 - y0) / dy);
            t1 = f64::min(t1, -y0 / dy);
        } else if !(0.0..self.h).contains(&y0) {
            return;
        }
        if t0 > t1 {
            return;
        }
        (x0, y0) = (x0 + dx * t0, y0 + dy * t0);
        (dx, dy) = (dx * (t1 - t0), dy * (t1 - t0));
        let steps = f64::max(dx.abs(), dy.abs()).floor() + 1.0;
        (dx, dy) = (dx / steps, dy / steps);
        for i in 0..=steps as usize {
            // Rounding can still leave a point just off the panel.
            let (x, y) = (x0 + dx * i as f64, y0 + dy * i as f64);
            if (0.0..self.w).contains(&x) && (0.0..self.h).contains(&y) {
                let (xi, yi) = (x.floor() as usize, y.floor() as usize);
                let c = yi / 4 * self.cols + xi / 2;
                let k = yi % 4 * 2 + xi % 2;
                self.dots[c] |= DOT[k];
                if tier > self.tiers[c] {
                    self.tiers[c] = tier;
                }
            }
        }
    }

    // Like seg, but for points relative to the camera in world axes.
    fn line(&mut self, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64, tier: u8) {
        self.seg(
            self.m11 * x0 + self.m12 * y0 + self.m13 * z0,
            self.m21 * x0 + self.m22 * y0 + self.m23 * z0,
            self.m31 * x0 + self.m32 * y0 + self.m33 * z0,
            self.m11 * x1 + self.m12 * y1 + self.m13 * z1,
            self.m21 * x1 + self.m22 * y1 + self.m23 * z1,
            self.m31 * x1 + self.m32 * y1 + self.m33 * z1,
            tier,
        );
    }

    // Adds glass to the cells under the quad in qx, qy, qz. The quad is
    // clipped to the near plane, then scanned row by row. The glass is
    // denser at the foot of the quad.
    fn fill(&mut self, amount: f64) {
        let mut n = 0;
        let (mut ux, mut uy, mut uz) = (self.qx[3], self.qy[3], self.qz[3]);
        for k in 0..4 {
            let (x, y, z) = (self.qx[k], self.qy[k], self.qz[k]);
            if (z >= Z_NEAR) != (uz >= Z_NEAR) {
                let t = (Z_NEAR - uz) / (z - uz);
                self.px[n] = (self.half_w + self.focal * (ux + (x - ux) * t) / Z_NEAR) / 2.0;
                self.py[n] = (self.half_h - self.focal * (uy + (y - uy) * t) / Z_NEAR) / 4.0;
                n += 1;
            }
            if z >= Z_NEAR {
                self.px[n] = (self.half_w + self.focal * x / z) / 2.0;
                self.py[n] = (self.half_h - self.focal * y / z) / 4.0;
                n += 1;
            }
            (ux, uy, uz) = (x, y, z);
        }
        if n < 3 {
            return;
        }
        let (mut top, mut foot) = (f64::INFINITY, f64::NEG_INFINITY);
        for y in &self.py[..n] {
            (top, foot) = (f64::min(top, *y), f64::max(foot, *y));
        }
        let height = f64::max(foot - top, 1e-6);
        let start = f64::max(0.0, (top + 0.5).floor()) as i64;
        let end = f64::min(self.rows as f64 - 1.0, (foot - 0.5).floor()) as i64;
        for row in start..=end {
            let y = row as f64 + 0.5;
            let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
            let (mut from_x, mut from_y) = (self.px[n - 1], self.py[n - 1]);
            for k in 0..n {
                let (to_x, to_y) = (self.px[k], self.py[k]);
                if (from_y <= y) != (to_y <= y) {
                    let x = from_x + (to_x - from_x) * (y - from_y) / (to_y - from_y);
                    (left, right) = (f64::min(left, x), f64::max(right, x));
                }
                (from_x, from_y) = (to_x, to_y);
            }
            let first = f64::max(0.0, (left + 0.5).floor()) as i64;
            let last = f64::min(self.cols as f64 - 1.0, (right - 0.5).floor()) as i64;
            if first <= last {
                let share = amount * (1.0 - FADE * (foot - y) / height);
                let mut at = row as usize * (self.cols + 1) + first as usize;
                self.haze[at] += share;
                at += (last - first + 1) as usize;
                self.haze[at] -= share;
            }
        }
    }

    // Writes lines of code on the face between two corners. A line is a run
    // of dots with a hashed indent and length. The face fills up from the
    // top and then starts over with new lines.
    fn draw_code(
        &mut self,
        s: &State,
        x0: f64,
        z0: f64,
        x1: f64,
        z1: f64,
        tall: f64,
        id: f64,
        tier: u8,
        dist: f64,
    ) {
        let every = f64::max(1.0, (LINE_GAP * dist / (self.focal * LINE)).ceil()) as usize;
        let turns = s.clock / (2.0 + 3.0 * hash(id, 4.0)) + hash(id, 5.0);
        let cycle = turns.floor();
        let shown =
            ((tall / LINE * (REVEAL + (1.0 - REVEAL) * (turns - cycle))).floor() - 1.0) as i64;
        let flash = if s.clock - s.hat_at < FLASH {
            0.3 + 0.6 * s.hat_strength
        } else {
            0.0
        };
        let slot = (10 + s.hat_count % 7) as f64; // another set of lines for each hat
        for k in (0..shown).step_by(every) {
            let key = id + k as f64 * 7.31 + cycle * 3.17;
            if hash(key, 6.0) > BLANK {
                let from = MARGIN + INDENT * (hash(key, 7.0) * 4.0).floor();
                let to = from + (1.0 - MARGIN - from) * (0.2 + 0.6 * hash(key, 8.0));
                let y = tall - (k + 1) as f64 * LINE - self.ey;
                self.line(
                    x0 + (x1 - x0) * from,
                    y,
                    z0 + (z1 - z0) * from,
                    x0 + (x1 - x0) * to,
                    y,
                    z0 + (z1 - z0) * to,
                    if hash(key, slot) < flash { LIT } else { tier },
                );
            }
        }
    }

    // The pattern on a roof: a 5x5 grid of cells, each on or off, drawn as
    // runs along the rows.
    fn draw_roof(&mut self, x: f64, z: f64, y: f64, id: f64, tier: u8) {
        let size = 1.6 * HALF;
        for r in 0..5 {
            let row = z + ((r as f64 + 0.5) / 5.0 - 0.5) * size;
            let mut start = None;
            for c in 0..=5 {
                let on = c < 5 && hash(id + (r * 5) as f64 + c as f64, 9.0) < 0.5;
                match start {
                    None if on => start = Some(c),
                    Some(from) if !on => {
                        self.line(
                            x + (from as f64 / 5.0 - 0.5) * size,
                            y,
                            row,
                            x + (c as f64 / 5.0 - 0.5) * size,
                            y,
                            row,
                            tier,
                        );
                        start = None;
                    }
                    _ => {}
                }
            }
        }
    }

    // Draws the faces of the tower at x, z: edges, glass, code and the frame
    // of light. Expects the corners in gx..rz. fog is 1 at the camera and 0
    // at the view distance.
    fn draw_faces(
        &mut self,
        s: &State,
        x: f64,
        z: f64,
        tall: f64,
        id: f64,
        dist: f64,
        fog: f64,
        loud: f64,
        tier: u8,
    ) {
        let amount = FACE * fog * (0.45 + 0.55 * loud);
        let close = dist < CODE_DIST[self.lod - 1] * BLOCK;
        let code_tier = u8::max(FAR, FAR + f64::min(3.0, (fog * 4.0).floor()) as u8 - 1);
        let lit = match self.scan {
            Some(scan) if scan < tall && dist < SCAN_DIST * BLOCK => Some(scan / tall),
            _ => None,
        };
        let crown = self.snap > 0.3 && dist < SCAN_DIST * BLOCK;
        let above = self.ey > tall;
        let mut a = 3;
        for b in 0..4 {
            // Only the faces turned towards the camera. No occlusion: the
            // towers are glass.
            let facing = match b {
                0 => x > HALF,
                1 => z > HALF,
                2 => x < -HALF,
                _ => z < -HALF,
            };
            if facing {
                self.seg(
                    self.gx[a], self.gy[a], self.gz[a], self.rx[a], self.ry[a], self.rz[a], tier,
                );
                self.seg(
                    self.gx[b], self.gy[b], self.gz[b], self.rx[b], self.ry[b], self.rz[b], tier,
                );
                self.seg(
                    self.gx[a], self.gy[a], self.gz[a], self.gx[b], self.gy[b], self.gz[b], tier,
                );
                if self.glass_on {
                    (self.qx[0], self.qy[0], self.qz[0]) = (self.gx[a], self.gy[a], self.gz[a]);
                    (self.qx[1], self.qy[1], self.qz[1]) = (self.gx[b], self.gy[b], self.gz[b]);
                    (self.qx[2], self.qy[2], self.qz[2]) = (self.rx[b], self.ry[b], self.rz[b]);
                    (self.qx[3], self.qy[3], self.qz[3]) = (self.rx[a], self.ry[a], self.rz[a]);
                    self.fill(amount * if b % 2 == 0 { 1.0 } else { 0.6 });
                }
                if close {
                    self.draw_code(
                        s,
                        x + CX[a],
                        z + CZ[a],
                        x + CX[b],
                        z + CZ[b],
                        tall,
                        id + (b + 1) as f64,
                        code_tier,
                        dist,
                    );
                }
            }
            if facing || above {
                // A snare lights the roof edges.
                self.seg(
                    self.rx[a],
                    self.ry[a],
                    self.rz[a],
                    self.rx[b],
                    self.ry[b],
                    self.rz[b],
                    if crown { BEAT } else { tier },
                );
            }
            if let Some(lit) = lit
                && facing
            {
                self.seg(
                    self.gx[a] + (self.rx[a] - self.gx[a]) * lit,
                    self.gy[a] + (self.ry[a] - self.gy[a]) * lit,
                    self.gz[a] + (self.rz[a] - self.gz[a]) * lit,
                    self.gx[b] + (self.rx[b] - self.gx[b]) * lit,
                    self.gy[b] + (self.ry[b] - self.gy[b]) * lit,
                    self.gz[b] + (self.rz[b] - self.gz[b]) * lit,
                    BEAT,
                );
            }
            a = b;
        }
        if above {
            if self.glass_on {
                (self.qx, self.qy, self.qz) = (self.rx, self.ry, self.rz);
                self.fill(amount);
            }
            if close {
                self.draw_roof(x, z, tall - self.ey, id, tier);
            }
        }
        if self.glass_on && close {
            // The glow a tower throws on the ground.
            for c in 0..4 {
                let (dx, dz) = (x + CX[c] * PAD / HALF, z + CZ[c] * PAD / HALF);
                self.qx[c] = self.m11 * dx - self.m12 * self.ey + self.m13 * dz;
                self.qy[c] = self.m21 * dx - self.m22 * self.ey + self.m23 * dz;
                self.qz[c] = self.m31 * dx - self.m32 * self.ey + self.m33 * dz;
            }
            self.fill(0.4 * amount);
        }
    }

    // Draws the tower of lot (i, j), unless the lot is empty or out of view.
    // Each tower follows one band of the spectrum.
    fn draw_tower(&mut self, s: &State, i: i64, j: i64) {
        let (x, z) = (i as f64 * BLOCK - self.ex, j as f64 * BLOCK - self.ez);
        let depth = x * self.fwd_x + z * self.fwd_z;
        if depth < -1.0
            || (x * self.fwd_z - z * self.fwd_x).abs() > (depth + 1.5) * self.spread + 1.0
        {
            return;
        }
        let dist = (x * x + z * z).sqrt();
        let id = i as f64 * 127.1 + j as f64 * 311.7;
        if dist >= self.view_dist || hash(id, 12.0) < EMPTY {
            return;
        }
        let loud = s.level[(hash(id, 13.0) * BANDS as f64).floor() as usize];
        let tall = TALL * (0.7 + 0.9 * hash(id, 14.0)) * (1.0 + BREATHE * loud + JUMP * self.thump);
        let fog = 1.0 - dist / self.view_dist;
        let mut tier = FAR + f64::min(3.0, (fog * 4.0 + EDGE_PUMP * self.thump).floor()) as u8;
        if fog > 0.5 {
            if s.drop > 0.5 {
                tier = DROP;
            } else if loud > 0.8 || self.thump > 0.6 {
                tier = LIT;
            }
        }
        let (low, high) = (-self.ey, tall - self.ey);
        for c in 0..4 {
            let (dx, dz) = (x + CX[c], z + CZ[c]);
            let vx = self.m11 * dx + self.m13 * dz;
            let vy = self.m21 * dx + self.m23 * dz;
            let vz = self.m31 * dx + self.m33 * dz;
            self.gx[c] = vx + self.m12 * low;
            self.gy[c] = vy + self.m22 * low;
            self.gz[c] = vz + self.m32 * low;
            self.rx[c] = vx + self.m12 * high;
            self.ry[c] = vy + self.m22 * high;
            self.rz[c] = vz + self.m32 * high;
        }
        if dist < BACK_DIST * BLOCK {
            // All edges in the dimmest shade first, so the back ones show
            // through the glass.
            let mut a = 3;
            for b in 0..4 {
                self.seg(
                    self.gx[b], self.gy[b], self.gz[b], self.rx[b], self.ry[b], self.rz[b], FAR,
                );
                self.seg(
                    self.rx[a], self.ry[a], self.rz[a], self.rx[b], self.ry[b], self.rz[b], FAR,
                );
                self.seg(
                    self.gx[a], self.gy[a], self.gz[a], self.gx[b], self.gy[b], self.gz[b], FAR,
                );
                a = b;
            }
        }
        self.draw_faces(s, x, z, tall, id, dist, fog, loud, tier);
    }

    // The grid on the ground. Every other line is half as long, or the lines
    // merge in the distance.
    fn draw_grid(&mut self) {
        let reach = f64::min(self.view_dist, GRID_DIST[self.lod - 1] * BLOCK);
        let y = -self.ey;
        let first = ((self.ex - reach) / GRID_STEP).ceil() as i64;
        let last = ((self.ex + reach) / GRID_STEP).floor() as i64;
        for k in first..=last {
            let x = k as f64 * GRID_STEP - self.ex;
            let far = if k % 2 == 0 { reach } else { 0.5 * reach };
            if x.abs() < far {
                self.line(x, y, -far, x, y, far, GRID);
            }
        }
        let first = ((self.ez - reach) / GRID_STEP).ceil() as i64;
        let last = ((self.ez + reach) / GRID_STEP).floor() as i64;
        for k in first..=last {
            let z = k as f64 * GRID_STEP - self.ez;
            let far = if k % 2 == 0 { reach } else { 0.5 * reach };
            if z.abs() < far {
                self.line(-far, y, z, far, y, z, GRID);
            }
        }
    }

    // The pulses of the kicks: three lines side by side with a hot head, and
    // their shine on the ground.
    fn draw_pulses(&mut self, s: &State) {
        let y = 0.02 - self.ey;
        for one in &s.pulses {
            let age = s.clock - one.at;
            if one.strength != 0.0 && (0.0..=PULSE_LIFE).contains(&age) {
                let head = PULSE_SPEED * age;
                let tail = f64::max(0.0, head - PULSE_TAIL * (0.5 + one.strength));
                let mid = head - (head - tail) * 0.35;
                let (dx, dz) = (one.dx, one.dz);
                for lane in [-1.0, 0.0, 1.0] {
                    let x = one.x - self.ex + dz * lane * PULSE_WIDTH;
                    let z = one.z - self.ez - dx * lane * PULSE_WIDTH;
                    self.line(
                        x + dx * tail,
                        y,
                        z + dz * tail,
                        x + dx * mid,
                        y,
                        z + dz * mid,
                        NEAR,
                    );
                    self.line(
                        x + dx * mid,
                        y,
                        z + dz * mid,
                        x + dx * head,
                        y,
                        z + dz * head,
                        HOT,
                    );
                }
                if self.glass_on {
                    for c in 0..4 {
                        let along = if c < 2 { tail } else { head };
                        let aside = if c == 0 || c == 3 {
                            -PULSE_SHINE
                        } else {
                            PULSE_SHINE
                        };
                        let x = one.x - self.ex + dx * along + dz * aside;
                        let z = one.z - self.ez + dz * along - dx * aside;
                        self.qx[c] = self.m11 * x + self.m12 * y + self.m13 * z;
                        self.qy[c] = self.m21 * x + self.m22 * y + self.m23 * z;
                        self.qz[c] = self.m31 * x + self.m32 * y + self.m33 * z;
                    }
                    self.fill((0.4 + 0.6 * one.strength) * (1.0 - age / PULSE_LIFE));
                }
            }
        }
    }

    fn setup_view(&mut self, s: &State, colors: &Colors) {
        let (x, y, z, yaw, pitch, roll) = s.camera();
        (self.ex, self.ey, self.ez) = (x, y, z);
        let (cy, sy) = (libm::cos(yaw), libm::sin(yaw));
        let (cp, sp) = (libm::cos(pitch), libm::sin(pitch));
        let (cr, sr) = (libm::cos(roll), libm::sin(roll));
        (self.m11, self.m12, self.m13) = (cr * cy + sr * sp * sy, sr * cp, sr * sp * cy - cr * sy);
        (self.m21, self.m22, self.m23) = (cr * sp * sy - sr * cy, cr * cp, sr * sy + cr * sp * cy);
        (self.m31, self.m32, self.m33) = (cp * sy, -sp, cp * cy);
        (self.fwd_x, self.fwd_z) = (sy, cy);
        (self.half_w, self.half_h) = (self.w / 2.0, self.h / 2.0);
        self.thump = f64::min(1.5, s.thump * self.pulse);
        self.snap = f64::min(1.5, s.snap * self.pulse);
        let lens = f64::min(LENS * self.half_w, TELE * self.half_h);
        self.focal = f64::max(WIDE * self.half_w, lens) * (1.0 + ZOOM * self.thump);
        self.spread = 1.3 * self.half_w / self.focal + 0.3;
        // A low panel has no room for the far towers anyway.
        self.view_dist = f64::min(VIEW_DIST[self.lod - 1], 2.0 + self.rows as f64 / 7.0) * BLOCK;
        self.glass_on = colors.glass_on;
        let age = (s.clock - s.scan_at) / SCAN_TIME;
        self.scan = None;
        if (0.0..=1.0).contains(&age) {
            self.scan = Some(SCAN_TOP * if s.scan_up { age } else { 1.0 - age });
        }
    }

    // Turns the cells into lines of colored Braille. A cell without dots
    // doesn't switch the foreground color; only its glass shows. With dotted
    // glass such a cell gets a few dots instead.
    fn encode(&self, s: &State, colors: &Colors) -> String {
        let ramp = if s.drop > 0.5 {
            &colors.glass_drop
        } else {
            &colors.glass
        };
        let gain = colors.glass_gain * (1.0 + GLASS_PUMP * self.thump);
        // 3 bytes a glyph, the rest for the colors.
        let mut out = String::with_capacity(self.rows * self.cols * 8);
        let (mut c, mut d) = (0, 0);
        for row in 0..self.rows {
            let (mut tier, mut lit) = (0, 0);
            let mut sum = 0.0;
            for col in 0..self.cols {
                sum += self.haze[d];
                let glass =
                    (f64::min(1.0, sum * gain) * colors.glass_levels as f64 + 0.5).floor() as usize;
                let (mut t, mut mask) = (self.tiers[c], self.dots[c]);
                if colors.glass_dots {
                    if glass > 0 && mask == 0 {
                        (t, mask) = (FAR, STIPPLE[2 * glass - (col + row) % 2 - 1]);
                    }
                } else if glass != lit {
                    if glass > 0 {
                        out.push_str(&ramp[glass - 1]);
                    } else {
                        out.push_str("\x1b[49m");
                    }
                    lit = glass;
                }
                if t != 0 && t != tier {
                    // Two tiers can share a color, DROP and BEAT for one.
                    if colors.color[t as usize] != colors.color[tier as usize] {
                        out.push_str(&colors.color[t as usize]);
                    }
                    tier = t;
                }
                out.push(char::from_u32(0x2800 + mask as u32).unwrap());
                (c, d) = (c + 1, d + 1);
            }
            d += 1;
            if tier != 0 || lit != 0 {
                out.push_str(RESET);
            }
            if row + 1 < self.rows {
                out.push('\n');
            }
        }
        out
    }

    pub fn draw(&mut self, s: &State, colors: &Colors) -> String {
        self.dots.fill(0);
        self.tiers.fill(0);
        self.haze.fill(0.0);
        self.setup_view(s, colors);
        self.draw_grid();
        self.draw_pulses(s);
        let west = ((self.ex - self.view_dist) / BLOCK).floor() as i64;
        let east = ((self.ex + self.view_dist) / BLOCK).ceil() as i64;
        let south = ((self.ez - self.view_dist) / BLOCK).floor() as i64;
        let north = ((self.ez + self.view_dist) / BLOCK).ceil() as i64;
        for i in west..=east {
            for j in south..=north {
                self.draw_tower(s, i, j);
            }
        }
        self.encode(s, colors)
    }
}
