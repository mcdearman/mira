//! Water that flows: how deep it is and how fast it goes over every square of a stretch of
//! ground, as the shallow-water equations have it (Chentanez and Müller, "Real-time simulation
//! of large bodies of water with small scale details", 2010, whose scheme this follows).
//!
//! The ground is in squares of `cell` metres. Each square has its bed, how deep the water is on
//! it, and how much of it something floating or wading takes up. Between each two there is how
//! fast the water goes from one to the other. Each step:
//!
//! - what goes over each side is carried on along the way it goes (semi-Lagrangian);
//! - where the water stands higher on one side than the other, it is pushed toward the lower;
//! - the bed holds it back, the more the shallower it is (Manning's roughness);
//! - so much goes over each side as is there to go: no square gives more than it has, and what
//!   leaves one comes to the next, so no water is ever made or lost but at a spring or an edge.
//!
//! Water at rest over a bed of any shape stays at rest, and a shore goes wherever the water goes.
//! What is in it, as a hull or someone wading, takes up room in it and so raises it round itself
//! ([`Flow::take_up`]): it heaps up before what moves and is left behind it in a wake, and the
//! same height is what bears that thing up.

use glam::{Vec2, Vec3};

/// The pull of the earth, in metres a second a second.
pub(crate) const GRAVITY: f32 = 9.81;
/// Water thinner than this, in metres, is a wet bed and no more.
pub(crate) const WET: f32 = 0.004;
/// No water goes faster than this, in metres a second.
const FASTEST: f32 = 24.0;
/// How far, in squares, a wave may go in one step of its own.
const COURANT: f32 = 0.45;
/// The most steps one step is made of.
const MOST_STEPS: usize = 12;

/// Where water comes up out of the ground, or goes into it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Source {
    /// Its middle, over `x` and `z`, and how far out from that it comes up.
    pub at: Vec2,
    pub wide: f32,
    /// Cubic metres a second: less than nought where it drains away.
    pub rate: f32,
}

/// A stretch of ground and the water on it.
#[derive(Clone, Debug)]
pub(crate) struct Flow {
    /// Squares along `x` and along `z`, and how wide each is.
    pub nx: usize,
    pub nz: usize,
    pub cell: f32,
    /// The corner of the first square, over `x` and `z`.
    pub origin: Vec2,
    /// How high the bed is, and how deep the water on it, in each square.
    pub bed: Vec<f32>,
    pub depth: Vec<f32>,
    /// How much of the height of each square something in the water takes up.
    pub taken: Vec<f32>,
    /// How fast it goes over each side across `x`, (nx + 1) × nz of them, the first being the
    /// left side of the first square; and across `z`, nx × (nz + 1).
    pub u: Vec<f32>,
    pub w: Vec<f32>,
    /// White water: how much froth there is on each square, from 0 to 1. It is made where the water
    /// goes fast and falls, and goes along with it.
    pub froth: Vec<f32>,
    /// Whether what reaches the edge of the stretch goes on beyond it, as a river leaves; or is
    /// held there, as by walls.
    pub open: bool,
    /// Manning's roughness of the bed: 0.025 is a clean channel of earth, 0.05 a weedy one.
    pub rough: f32,
    pub sources: Vec<Source>,
    /// Cubic metres that have gone out over the edge, and come up at springs, all told.
    pub gone: f64,
    pub come: f64,
    /// What went out over the edge in the last step, square by square: where, just beyond the
    /// edge, and how many cubic metres. For another stretch that goes on from there to take in.
    pub out: Vec<(Vec2, f32)>,
    // What is worked out again each step: kept here so as not to be made anew.
    flux_u: Vec<f32>,
    flux_w: Vec<f32>,
    scratch: Vec<f32>,
    edge: Vec<f32>,
    live: [usize; 4],
}

/// One place on the water, as it is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Here {
    /// How high the surface stands, with what is in it.
    pub level: f32,
    /// How deep the water itself is, and how fast it goes over `x` and `z`.
    pub depth: f32,
    pub moving: Vec2,
}

impl Flow {
    /// A stretch `nx` by `nz` squares of `cell` metres from `origin`, with the bed that `bed` says,
    /// and no water. Each square's bed is the highest that is asked of it, a few times across it,
    /// so that a wall thinner than a square still holds water.
    pub fn new(origin: Vec2, nx: usize, nz: usize, cell: f32, mut bed: impl FnMut(Vec2) -> f32) -> Self {
        let (nx, nz) = (nx.clamp(2, 2048), nz.clamp(2, 2048));
        let cell = if cell.is_finite() && cell > 0.01 { cell } else { 0.5 };
        let each = ((cell / 0.08).ceil() as usize).clamp(1, 5);
        let mut beds = Vec::with_capacity(nx * nz);
        for z in 0..nz {
            for x in 0..nx {
                let mut high = f32::MIN;
                for j in 0..each {
                    for i in 0..each {
                        let within = (Vec2::new(i as f32, j as f32) + 0.5) / each as f32;
                        let found = bed(origin + (Vec2::new(x as f32, z as f32) + within) * cell);
                        if found.is_finite() {
                            high = high.max(found);
                        }
                    }
                }
                beds.push(if high > -1e4 { high } else { -1e4 });
            }
        }
        let n = nx * nz;
        Self {
            nx,
            nz,
            cell,
            origin,
            bed: beds,
            depth: vec![0.0; n],
            taken: vec![0.0; n],
            u: vec![0.0; (nx + 1) * nz],
            w: vec![0.0; nx * (nz + 1)],
            froth: vec![0.0; n],
            open: true,
            rough: 0.03,
            sources: Vec::new(),
            gone: 0.0,
            come: 0.0,
            out: Vec::new(),
            flux_u: vec![0.0; (nx + 1) * nz],
            flux_w: vec![0.0; nx * (nz + 1)],
            scratch: vec![0.0; n.max((nx + 1) * nz).max(nx * (nz + 1))],
            edge: vec![0.0; 2 * (nx + nz)],
            live: [0, nx, 0, nz],
        }
    }

    /// Fills every square whose bed is lower than `level` up to it, where `within` says so.
    pub fn fill_to(&mut self, level: f32, mut within: impl FnMut(Vec2) -> bool) {
        for z in 0..self.nz {
            for x in 0..self.nx {
                let n = self.at(x, z);
                if within(self.middle(x, z)) {
                    self.depth[n] = (level - self.bed[n]).max(0.0);
                }
            }
        }
    }

    #[inline]
    pub fn at(&self, x: usize, z: usize) -> usize {
        z * self.nx + x
    }

    #[inline]
    fn iu(&self, x: usize, z: usize) -> usize {
        z * (self.nx + 1) + x
    }

    #[inline]
    fn iw(&self, x: usize, z: usize) -> usize {
        z * self.nx + x
    }

    /// The middle of a square.
    pub fn middle(&self, x: usize, z: usize) -> Vec2 {
        self.origin + (Vec2::new(x as f32, z as f32) + 0.5) * self.cell
    }

    /// How high the surface stands on a square, with what takes up room in it.
    #[inline]
    pub fn surface(&self, n: usize) -> f32 {
        self.bed[n] + self.depth[n] + self.taken[n]
    }

    /// All the water there is, in cubic metres.
    #[cfg(test)]
    pub fn volume(&self) -> f64 {
        self.depth.iter().map(|d| f64::from(*d)).sum::<f64>() * f64::from(self.cell * self.cell)
    }

    /// The square a place is on, if it is on any.
    pub fn square(&self, place: Vec2) -> Option<(usize, usize)> {
        let p = (place - self.origin) / self.cell;
        (p.x >= 0.0 && p.y >= 0.0 && p.x < self.nx as f32 && p.y < self.nz as f32).then_some((p.x as usize, p.y as usize))
    }

    /// Whether a place is over this stretch at all.
    pub fn covers(&self, place: Vec2) -> bool {
        self.square(place).is_some()
    }

    /// How fast the water goes in the middle of a square.
    pub fn moving_on(&self, x: usize, z: usize) -> Vec2 {
        Vec2::new(0.5 * (self.u[self.iu(x, z)] + self.u[self.iu(x + 1, z)]), 0.5 * (self.w[self.iw(x, z)] + self.w[self.iw(x, z + 1)]))
    }

    /// The water at a place, read between the middles of the squares round it, from those of
    /// them that are wet; none where none of them is.
    pub fn here(&self, place: Vec2) -> Option<Here> {
        if !place.is_finite() {
            return None;
        }
        let p = (place - self.origin) / self.cell - 0.5;
        let (x0, z0) = (p.x.floor(), p.y.floor());
        let (fx, fz) = (p.x - x0, p.y - z0);
        let (mut level, mut depth, mut moving, mut weight) = (0.0, 0.0, Vec2::ZERO, 0.0);
        for (dz, wz) in [(0, 1.0 - fz), (1, fz)] {
            for (dx, wx) in [(0, 1.0 - fx), (1, fx)] {
                let (x, z) = (x0 as i64 + dx, z0 as i64 + dz);
                if x < 0 || z < 0 || x >= self.nx as i64 || z >= self.nz as i64 {
                    continue;
                }
                let (x, z) = (x as usize, z as usize);
                let n = self.at(x, z);
                if self.depth[n] <= WET {
                    continue;
                }
                let each = wx * wz + 1e-4;
                level += self.surface(n) * each;
                depth += self.depth[n] * each;
                moving += self.moving_on(x, z) * each;
                weight += each;
            }
        }
        // The square it is on must be on the stretch, though it be dry.
        self.square(place)?;
        (weight > 0.0).then(|| Here { level: level / weight, depth: depth / weight, moving: moving / weight })
    }

    /// Something in the water takes up room in it: so much of the height of the water over each
    /// square as `taken` says. Said again each step, for all that is in it; what is not said is
    /// gone out of it.
    ///
    /// What it takes up is spread a little over the squares about it, and comes and goes over some
    /// steps: something that turns or bobs does not jump from one square to the next, which would
    /// set the water ringing in waves as small as the squares.
    pub fn take_up(&mut self, taken: impl IntoIterator<Item = (usize, f32)>) {
        let (nx, nz) = (self.nx, self.nz);
        let mut now = vec![0.0f32; nx * nz];
        let mut any = false;
        for (n, much) in taken {
            if let Some(t) = now.get_mut(n) {
                if much.is_finite() && much > 0.0 {
                    *t += much;
                    any = true;
                }
            }
        }
        if any {
            // Spread as 1 2 1 each way, which keeps all of it.
            let mut across = vec![0.0f32; nx * nz];
            for z in 0..nz {
                for x in 0..nx {
                    let n = z * nx + x;
                    let (l, r) = (if x > 0 { now[n - 1] } else { now[n] }, if x + 1 < nx { now[n + 1] } else { now[n] });
                    across[n] = 0.25 * l + 0.5 * now[n] + 0.25 * r;
                }
            }
            for z in 0..nz {
                for x in 0..nx {
                    let n = z * nx + x;
                    let (b, f) = (if z > 0 { across[n - nx] } else { across[n] }, if z + 1 < nz { across[n + nx] } else { across[n] });
                    now[n] = 0.25 * b + 0.5 * across[n] + 0.25 * f;
                }
            }
        }
        for (had, now) in self.taken.iter_mut().zip(now) {
            *had += (now - *had) * 0.6;
            if *had < 1e-5 {
                *had = 0.0;
            }
        }
    }

    /// Goes on by `dt` seconds, in as many steps of its own as the fastest wave needs.
    pub fn step(&mut self, dt: f32) {
        if !(dt.is_finite() && dt > 0.0) {
            return;
        }
        let deepest = self.depth.iter().copied().fold(0.0f32, f32::max);
        let fastest = self.u.iter().chain(&self.w).fold(0.0f32, |most, v| most.max(v.abs()));
        let wave = (GRAVITY * deepest).sqrt() + fastest;
        let steps = ((wave * dt / (COURANT * self.cell)).ceil() as usize).clamp(1, MOST_STEPS);
        self.edge.iter_mut().for_each(|e| *e = 0.0);
        self.live = self.wet_about(steps + 2);
        let each = dt / steps as f32;
        for _ in 0..steps {
            self.one_step(each);
        }
        // Froth goes along slowly enough to be told once a step.
        self.whiten(dt);
        self.out.clear();
        let (nx, nz, half) = (self.nx, self.nz, self.cell * 0.5);
        for (k, much) in self.edge.iter().enumerate() {
            if *much <= 0.0 {
                continue;
            }
            let at = if k < 2 * nz {
                let row = self.origin.y + ((k / 2) as f32 + 0.5) * self.cell;
                Vec2::new(if k % 2 == 0 { self.origin.x - half } else { self.origin.x + nx as f32 * self.cell + half }, row)
            } else {
                let column = self.origin.x + (((k - 2 * nz) / 2) as f32 + 0.5) * self.cell;
                Vec2::new(column, if k % 2 == 0 { self.origin.y - half } else { self.origin.y + nz as f32 * self.cell + half })
            };
            self.out.push((at, *much));
        }
    }

    /// The squares that have water, or may have it within this step, and some way about them:
    /// first and last but one along x, and along z. All else is dry and still, and is left be.
    pub fn wet_about(&self, more: usize) -> [usize; 4] {
        let (nx, nz) = (self.nx, self.nz);
        let (mut x0, mut x1, mut z0, mut z1) = (nx, 0, nz, 0);
        for z in 0..nz {
            let row = &self.depth[z * nx..(z + 1) * nx];
            if let Some(first) = row.iter().position(|d| *d > 0.0) {
                let last = row.iter().rposition(|d| *d > 0.0).expect("there is a first");
                x0 = x0.min(first);
                x1 = x1.max(last + 1);
                z0 = z0.min(z);
                z1 = z1.max(z + 1);
            }
        }
        for source in &self.sources {
            let wide = source.wide.max(self.cell);
            for corner in [source.at - wide, source.at + wide] {
                let p = ((corner - self.origin) / self.cell).floor();
                let (x, z) = (p.x.clamp(0.0, nx as f32 - 1.0) as usize, p.y.clamp(0.0, nz as f32 - 1.0) as usize);
                x0 = x0.min(x);
                x1 = x1.max(x + 1);
                z0 = z0.min(z);
                z1 = z1.max(z + 1);
            }
        }
        if x0 >= x1 {
            return [0, 0, 0, 0];
        }
        [x0.saturating_sub(more), (x1 + more).min(nx), z0.saturating_sub(more), (z1 + more).min(nz)]
    }

    fn one_step(&mut self, dt: f32) {
        self.reach_ahead();
        self.carry_along(dt);
        self.push(dt);
        self.hold_back(dt);
        self.move_water(dt);
        self.springs(dt);
    }

    /// Where water runs out onto a dry bed, the side it is coming over is given the pace of the
    /// water behind it, as the water there has: else what goes before it would have nothing to be
    /// carried by, and a flood would creep where it runs.
    fn reach_ahead(&mut self) {
        let [x0, x1, z0, z1] = self.live;
        let (nx, nz) = (self.nx, self.nz);
        for z in z0..z1 {
            for x in x0.max(1)..x1 {
                let (a, b) = (self.depth[self.at(x - 1, z)] > WET, self.depth[self.at(x, z)] > WET);
                let i = self.iu(x, z);
                if a && !b && x >= 2 {
                    let behind = self.u[self.iu(x - 1, z)];
                    if behind > self.u[i] {
                        self.u[i] = behind;
                    }
                } else if b && !a && x + 1 < nx {
                    let behind = self.u[self.iu(x + 1, z)];
                    if behind < self.u[i] {
                        self.u[i] = behind;
                    }
                }
            }
        }
        for z in z0.max(1)..z1 {
            for x in x0..x1 {
                let (a, b) = (self.depth[self.at(x, z - 1)] > WET, self.depth[self.at(x, z)] > WET);
                let i = self.iw(x, z);
                if a && !b && z >= 2 {
                    let behind = self.w[self.iw(x, z - 1)];
                    if behind > self.w[i] {
                        self.w[i] = behind;
                    }
                } else if b && !a && z + 1 < nz {
                    let behind = self.w[self.iw(x, z + 1)];
                    if behind < self.w[i] {
                        self.w[i] = behind;
                    }
                }
            }
        }
    }

    /// How fast the water goes at a place, read from the sides of the squares, for carrying
    /// along. In squares, from the corner of the first.
    fn velocity_at(&self, p: Vec2) -> Vec2 {
        // The sides across x stand at whole x and half z, those across z at half x and whole z.
        let u = sample(&self.u, self.nx + 1, self.nz, Vec2::new(p.x, p.y - 0.5));
        let w = sample(&self.w, self.nx, self.nz + 1, Vec2::new(p.x - 0.5, p.y));
        Vec2::new(u, w)
    }

    // Each side is read where it was carried from, which is not a walk along a row.
    #[allow(clippy::needless_range_loop)]
    fn carry_along(&mut self, dt: f32) {
        let [x0, x1, z0, z1] = self.live;
        let by = dt / self.cell;
        let (nx, nz) = (self.nx, self.nz);
        let mut new_u = std::mem::take(&mut self.scratch);
        new_u.resize((nx + 1) * nz, 0.0);
        new_u.copy_from_slice(&self.u);
        let mut new_w = std::mem::take(&mut self.flux_w);
        new_w.resize(nx * (nz + 1), 0.0);
        new_w.copy_from_slice(&self.w);
        let this = &*self;
        // Across x, then across z: row by row, on as many threads as are worth it.
        rows(&mut new_u, nx + 1, z0, z1, |z, row| {
            for x in x0..=x1 {
                let here = Vec2::new(x as f32, z as f32 + 0.5);
                let v = this.velocity_at(here);
                row[x] = if v == Vec2::ZERO { 0.0 } else {
                    let from = here - v * by;
                    sample(&this.u, nx + 1, nz, Vec2::new(from.x, from.y - 0.5))
                };
            }
        });
        rows(&mut new_w, nx, z0, (z1 + 1).min(nz + 1), |z, row| {
            for x in x0..x1 {
                let here = Vec2::new(x as f32 + 0.5, z as f32);
                let v = this.velocity_at(here);
                row[x] = if v == Vec2::ZERO { 0.0 } else {
                    let from = here - v * by;
                    sample(&this.w, nx, nz + 1, Vec2::new(from.x - 0.5, from.y))
                };
            }
        });
        std::mem::swap(&mut self.u, &mut new_u);
        std::mem::swap(&mut self.w, &mut new_w);
        self.scratch = new_u;
        self.flux_w = new_w;
    }

    /// Water standing higher on one side of a side than on the other is pushed toward the lower.
    fn push(&mut self, dt: f32) {
        let [x0, x1, z0, z1] = self.live;
        let (nx, nz) = (self.nx, self.nz);
        let by = GRAVITY * dt / self.cell;
        let most = (FASTEST).min(self.cell / dt * 0.9);
        for z in z0..z1 {
            for x in x0..=x1 {
                let i = self.iu(x, z);
                if x == 0 || x == nx {
                    // At the edge, open: what goes out goes on as it went, and nothing comes in.
                    let inner = if x == 0 { self.u[self.iu(1, z)] } else { self.u[self.iu(nx - 1, z)] };
                    let out = if x == 0 { inner.min(0.0) } else { inner.max(0.0) };
                    let n = self.at(if x == 0 { 0 } else { nx - 1 }, z);
                    self.u[i] = if self.open && self.depth[n] > WET { out } else { 0.0 };
                    continue;
                }
                let (a, b) = (self.at(x - 1, z), self.at(x, z));
                self.u[i] = side(self.u[i], self.surface(a), self.surface(b), self.depth[a], self.depth[b], self.bed[a], self.bed[b], by, most);
            }
        }
        for z in z0..=z1 {
            for x in x0..x1 {
                let i = self.iw(x, z);
                if z == 0 || z == nz {
                    let inner = if z == 0 { self.w[self.iw(x, 1)] } else { self.w[self.iw(x, nz - 1)] };
                    let out = if z == 0 { inner.min(0.0) } else { inner.max(0.0) };
                    let n = self.at(x, if z == 0 { 0 } else { nz - 1 });
                    self.w[i] = if self.open && self.depth[n] > WET { out } else { 0.0 };
                    continue;
                }
                let (a, b) = (self.at(x, z - 1), self.at(x, z));
                self.w[i] = side(self.w[i], self.surface(a), self.surface(b), self.depth[a], self.depth[b], self.bed[a], self.bed[b], by, most);
            }
        }
    }

    /// The bed holds back what goes over it, the more the shallower it is.
    fn hold_back(&mut self, dt: f32) {
        let [x0, x1, z0, z1] = self.live;
        let k = GRAVITY * self.rough * self.rough * dt;
        // And a little more, as the skin and the eddies of real water take waves away.
        let calm = 1.0 / (1.0 + 0.12 * dt);
        for z in z0..z1 {
            for x in x0.max(1)..x1 {
                let i = self.iu(x, z);
                let d = 0.5 * (self.depth[self.at(x - 1, z)] + self.depth[self.at(x, z)]);
                self.u[i] = slowed(self.u[i], d, k) * calm;
            }
        }
        for z in z0.max(1)..z1 {
            for x in x0..x1 {
                let i = self.iw(x, z);
                let d = 0.5 * (self.depth[self.at(x, z - 1)] + self.depth[self.at(x, z)]);
                self.w[i] = slowed(self.w[i], d, k) * calm;
            }
        }
    }

    /// So much goes over each side as the water there and its pace say, but never more than the
    /// square it comes from has.
    fn move_water(&mut self, dt: f32) {
        let [x0, x1, z0, z1] = self.live;
        let (nx, nz) = (self.nx, self.nz);
        let area = self.cell * self.cell;
        let wide = self.cell;
        self.flux_u.iter_mut().for_each(|f| *f = 0.0);
        self.flux_w.iter_mut().for_each(|f| *f = 0.0);
        // How much goes over each side, from the square it comes out of.
        for z in z0..z1 {
            for x in x0..=x1 {
                let i = self.iu(x, z);
                let v = self.u[i];
                let from = if v > 0.0 { x.checked_sub(1) } else { (x < nx).then_some(x) };
                self.flux_u[i] = from.map_or(0.0, |from| v * self.depth[self.at(from, z)] * wide);
            }
        }
        for z in z0..=z1 {
            for x in x0..x1 {
                let i = self.iw(x, z);
                let v = self.w[i];
                let from = if v > 0.0 { z.checked_sub(1) } else { (z < nz).then_some(z) };
                self.flux_w[i] = from.map_or(0.0, |from| v * self.depth[self.at(x, from)] * wide);
            }
        }
        // What each square would give, and how much of that it has.
        let scale = &mut self.scratch;
        scale.resize(nx * nz, 1.0);
        for z in z0..z1 {
            for x in x0..x1 {
                let n = z * nx + x;
                let (left, right) = (self.flux_u[z * (nx + 1) + x], self.flux_u[z * (nx + 1) + x + 1]);
                let (near, far) = (self.flux_w[z * nx + x], self.flux_w[(z + 1) * nx + x]);
                let out = (-left).max(0.0) + right.max(0.0) + (-near).max(0.0) + far.max(0.0);
                let has = self.depth[n] * area;
                scale[n] = if out * dt > has { has / (out * dt) } else { 1.0 };
            }
        }
        for z in z0..z1 {
            for x in x0..=x1 {
                let i = z * (nx + 1) + x;
                let f = self.flux_u[i];
                let from = if f > 0.0 { x.checked_sub(1) } else { (x < nx).then_some(x) };
                if let Some(from) = from {
                    let k = scale[z * nx + from];
                    if k < 1.0 {
                        self.flux_u[i] = f * k;
                        self.u[i] *= k;
                    }
                }
            }
        }
        for z in z0..=z1 {
            for x in x0..x1 {
                let i = z * nx + x;
                let f = self.flux_w[i];
                let from = if f > 0.0 { z.checked_sub(1) } else { (z < nz).then_some(z) };
                if let Some(from) = from {
                    let k = scale[from * nx + x];
                    if k < 1.0 {
                        self.flux_w[i] = f * k;
                        self.w[i] *= k;
                    }
                }
            }
        }
        // What goes out over the edges: left and right of each row, then near and far of each
        // column.
        let mut gone = 0.0f64;
        self.edge.resize(2 * (nx + nz), 0.0);
        for z in z0..z1 {
            let (left, right) = ((-self.flux_u[z * (nx + 1)]).max(0.0), self.flux_u[z * (nx + 1) + nx].max(0.0));
            self.edge[2 * z] += left * dt;
            self.edge[2 * z + 1] += right * dt;
            gone += f64::from(left + right);
        }
        for x in x0..x1 {
            let (near, far) = ((-self.flux_w[x]).max(0.0), self.flux_w[nz * nx + x].max(0.0));
            self.edge[2 * nz + 2 * x] += near * dt;
            self.edge[2 * nz + 2 * x + 1] += far * dt;
            gone += f64::from(near + far);
        }
        self.gone += gone * f64::from(dt);
        for z in z0..z1 {
            for x in x0..x1 {
                let n = z * nx + x;
                let into = self.flux_u[z * (nx + 1) + x] - self.flux_u[z * (nx + 1) + x + 1] + self.flux_w[z * nx + x] - self.flux_w[(z + 1) * nx + x];
                self.depth[n] = (self.depth[n] + into * dt / area).max(0.0);
            }
        }
    }

    fn springs(&mut self, dt: f32) {
        if self.sources.is_empty() {
            return;
        }
        let area = self.cell * self.cell;
        for s in 0..self.sources.len() {
            let source = self.sources[s];
            if !(source.rate.is_finite() && source.at.is_finite()) {
                continue;
            }
            let wide = source.wide.max(self.cell * 0.75);
            let low = ((source.at - wide - self.origin) / self.cell).floor().max(Vec2::ZERO);
            let high = ((source.at + wide - self.origin) / self.cell).ceil().min(Vec2::new(self.nx as f32, self.nz as f32));
            let mut squares = Vec::new();
            for z in low.y as usize..high.y as usize {
                for x in low.x as usize..high.x as usize {
                    let off = self.middle(x, z).distance(source.at);
                    if off <= wide {
                        squares.push((self.at(x, z), 1.0 - 0.5 * off / wide));
                    }
                }
            }
            if squares.is_empty() {
                // A spring narrower than a square comes up on the square it is on.
                if let Some((x, z)) = self.square(source.at) {
                    squares.push((self.at(x, z), 1.0));
                }
            }
            let all: f32 = squares.iter().map(|s| s.1).sum();
            if all <= 0.0 {
                continue;
            }
            let mut done = 0.0f64;
            for (n, part) in squares {
                let before = self.depth[n];
                self.depth[n] = (before + source.rate * dt * part / all / area).max(0.0);
                done += f64::from(self.depth[n] - before) * f64::from(area);
            }
            self.come += done;
        }
    }

    /// Froth is made where the water goes fast, where it falls from one square to the next, and
    /// where it is struck; it goes along with the water and thins away.
    #[allow(clippy::needless_range_loop)]
    fn whiten(&mut self, dt: f32) {
        let [x0, x1, z0, z1] = self.live;
        let (nx, nz) = (self.nx, self.nz);
        let mut new = std::mem::take(&mut self.scratch);
        new.resize(nx * nz, 0.0);
        new.copy_from_slice(&self.froth);
        let by = dt / self.cell;
        let thins = (-dt * 0.9).exp();
        let this = &*self;
        rows(&mut new, nx, z0, z1, |z, row| {
            for x in x0..x1 {
                let n = this.at(x, z);
                if this.depth[n] <= WET {
                    row[x] = 0.0;
                    continue;
                }
                let v = this.moving_on(x, z);
                let from = Vec2::new(x as f32 + 0.5, z as f32 + 0.5) - v * by;
                let mut f = sample(&this.froth, nx, nz, from - 0.5);
                // Faster than a wave goes in it, the water breaks: it is white. A sheet that runs
                // thin over a slope is quick for its depth and still clear: it takes some depth,
                // and some speed, to break white.
                let wave = (GRAVITY * this.depth[n].max(0.02)).sqrt();
                let speed = v.length();
                let breaks = ((speed / wave - 1.2) * 0.8).clamp(0.0, 1.0) * ((speed - 1.6) * 0.4).clamp(0.0, 1.0) * ((this.depth[n] - 0.04) * 12.0).clamp(0.0, 1.0);
                // Where it falls over a step in the bed.
                let mut falls = 0.0f32;
                let here = this.surface(n);
                for (bx, bz) in [(x.wrapping_sub(1), z), (x + 1, z), (x, z.wrapping_sub(1)), (x, z + 1)] {
                    if bx < nx && bz < nz {
                        let m = this.at(bx, bz);
                        if this.depth[m] > WET {
                            falls = falls.max(this.surface(m) - here);
                        }
                    }
                }
                let falling = ((falls / this.cell - 0.5) * 1.5).clamp(0.0, 1.0) * ((falls - 0.15) * 4.0).clamp(0.0, 1.0);
                let made = (breaks * 0.8 + falling * 1.6) * dt;
                f = (f + made).min(1.0) * thins;
                row[x] = f;
            }
        });
        std::mem::swap(&mut self.froth, &mut new);
        self.scratch = new;
    }

    /// Water that comes in from beyond: so many cubic metres onto the square a place is on.
    pub fn pour(&mut self, place: Vec2, much: f32) -> bool {
        let Some((x, z)) = self.square(place).filter(|_| much.is_finite() && much > 0.0) else { return false };
        let n = self.at(x, z);
        self.depth[n] += much / (self.cell * self.cell);
        self.come += f64::from(much);
        true
    }

    /// The surface as a grid of corners, for drawing: how high each stands, how deep the water is
    /// there, how fast it goes and how white it is. Where none of the squares round a corner is wet
    /// it is that of the wettest beside it, so that the sheet goes on a little over the shore.
    pub fn corners(&self, [x0, x1, z0, z1]: [usize; 4], mut each: impl FnMut(usize, usize, Corner)) {
        let (nx, nz) = (self.nx, self.nz);
        for z in z0..=z1.min(nz) {
            for x in x0..=x1.min(nx) {
                let (mut level, mut depth, mut moving, mut froth, mut wet, mut highest) = (0.0, 0.0, Vec2::ZERO, 0.0, 0.0f32, f32::MIN);
                let mut bed = f32::MIN;
                for (cx, cz) in [(x.wrapping_sub(1), z.wrapping_sub(1)), (x, z.wrapping_sub(1)), (x.wrapping_sub(1), z), (x, z)] {
                    if cx >= nx || cz >= nz {
                        continue;
                    }
                    let n = self.at(cx, cz);
                    bed = bed.max(self.bed[n]);
                    if self.depth[n] > WET {
                        level += self.surface(n);
                        depth += self.depth[n];
                        moving += self.moving_on(cx, cz);
                        froth += self.froth[n];
                        wet += 1.0;
                        highest = highest.max(self.surface(n));
                    }
                }
                let corner = if wet > 0.0 {
                    // Where some of the squares round it are dry, it is at the shore: no deeper there.
                    let shore = wet < 4.0;
                    Corner { level: if shore { highest } else { level / wet }, depth: if shore { 0.0 } else { depth / wet }, moving: moving / wet, froth: froth / wet, wet: true }
                } else {
                    Corner { level: bed - 0.05, depth: -0.05, moving: Vec2::ZERO, froth: 0.0, wet: false }
                };
                each(x, z, corner);
            }
        }
    }

    /// Where on the ground a place is, by its square, for things that are put in the world.
    pub fn place(&self, x: f32, z: f32) -> Vec3 {
        Vec3::new(self.origin.x + x * self.cell, 0.0, self.origin.y + z * self.cell)
    }
}

/// A corner of the surface, for drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Corner {
    pub level: f32,
    pub depth: f32,
    pub moving: Vec2,
    pub froth: f32,
    pub wet: bool,
}

/// How fast water goes over one side, between square `a` (on the lower side of it) and `b`.
#[allow(clippy::too_many_arguments)]
#[inline]
fn side(v: f32, sa: f32, sb: f32, da: f32, db: f32, bed_a: f32, bed_b: f32, by: f32, most: f32) -> f32 {
    if da <= WET && db <= WET {
        return 0.0;
    }
    // Water does not climb: from a dry square, or toward one whose bed stands over the water, it
    // does not go. Over a step in the bed only the water above that step is pushed: below the bed
    // of the higher square the lower one's water does not push back, and its fall is not a push.
    let (sa_, sb_) = (sa.max(bed_b), sb.max(bed_a));
    let mut v = v - by * (sb_ - sa_);
    if v > 0.0 && (da <= WET || bed_b > sa) || v < 0.0 && (db <= WET || bed_a > sb) {
        v = 0.0;
    }
    v.clamp(-most, most)
}

/// Slowed by the bed, as Manning's roughness has it, without ever turning back.
#[inline]
fn slowed(v: f32, depth: f32, k: f32) -> f32 {
    if v == 0.0 {
        return 0.0;
    }
    let d = depth.max(0.02);
    v / (1.0 + k * v.abs() / d.powf(4.0 / 3.0))
}

/// Has `each` fill rows `from..to` of a grid `width` wide, split among threads when there are
/// enough of them to be worth it.
fn rows(out: &mut [f32], width: usize, from: usize, to: usize, each: impl Fn(usize, &mut [f32]) + Sync) {
    if to <= from {
        return;
    }
    let all = &mut out[from * width..to * width];
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let rows_each = (to - from).div_ceil(threads);
    if threads == 1 || (to - from) * width < 6000 {
        for (k, row) in all.chunks_mut(width).enumerate() {
            each(from + k, row);
        }
        return;
    }
    std::thread::scope(|scope| {
        for (part, chunk) in all.chunks_mut(rows_each * width).enumerate() {
            let each = &each;
            scope.spawn(move || {
                for (k, row) in chunk.chunks_mut(width).enumerate() {
                    each(from + part * rows_each + k, row);
                }
            });
        }
    });
}

/// A grid `nx` by `nz` read between its points, at a place in points, held at its edges.
#[inline]
fn sample(values: &[f32], nx: usize, nz: usize, p: Vec2) -> f32 {
    let x = p.x.clamp(0.0, (nx - 1) as f32);
    let z = p.y.clamp(0.0, (nz - 1) as f32);
    let (x0, z0) = (x.floor() as usize, z.floor() as usize);
    let (x1, z1) = ((x0 + 1).min(nx - 1), (z0 + 1).min(nz - 1));
    let (fx, fz) = (x - x0 as f32, z - z0 as f32);
    let a = values[z0 * nx + x0] * (1.0 - fx) + values[z0 * nx + x1] * fx;
    let b = values[z1 * nx + x0] * (1.0 - fx) + values[z1 * nx + x1] * fx;
    a * (1.0 - fz) + b * fz
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(flow: &mut Flow, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            flow.step(1.0 / 60.0);
        }
    }

    fn finite(flow: &Flow) -> bool {
        flow.depth.iter().chain(&flow.u).chain(&flow.w).all(|v| v.is_finite())
    }

    #[test]
    fn water_at_rest_over_an_uneven_bed_stays_at_rest() {
        let mut flow = Flow::new(Vec2::ZERO, 40, 30, 0.5, |p| (p.x * 0.7).sin() * 0.4 + (p.y * 1.3).cos() * 0.3 - 0.5);
        flow.open = false;
        flow.fill_to(0.2, |_| true);
        let before = flow.volume();
        run(&mut flow, 5.0);
        let fastest = flow.u.iter().chain(&flow.w).fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(fastest < 1e-4, "it moved at {fastest} m/s");
        assert!(((flow.volume() - before) / before).abs() < 1e-5);
        let level = flow.here(Vec2::new(10.0, 7.0)).unwrap().level;
        assert!((level - 0.2).abs() < 1e-4, "{level}");
    }

    #[test]
    fn behind_walls_no_water_is_made_or_lost() {
        let mut flow = Flow::new(Vec2::ZERO, 60, 20, 0.25, |p| -p.x * 0.05);
        flow.open = false;
        flow.fill_to(0.4, |p| p.x < 4.0);
        let before = flow.volume();
        run(&mut flow, 8.0);
        assert!(finite(&flow));
        assert!(((flow.volume() - before) / before).abs() < 1e-4, "{} then {}", before, flow.volume());
        assert!(flow.depth.iter().all(|d| *d >= 0.0));
        // And it has gone down the slope.
        assert!(flow.here(Vec2::new(13.0, 2.5)).is_some_and(|here| here.depth > 0.05));
    }

    #[test]
    fn a_dam_that_breaks_sends_its_water_out_about_as_fast_as_ritter_has_it() {
        // On a level dry bed a wall of water h0 deep runs out at 2·sqrt(g·h0) at its front, and
        // stands at 4/9 of h0 where the dam was.
        let h0 = 1.0;
        let mut flow = Flow::new(Vec2::ZERO, 400, 3, 0.1, |_| 0.0);
        flow.open = false;
        flow.rough = 0.0;
        flow.fill_to(h0, |p| p.x < 15.0);
        let t = 1.5;
        run(&mut flow, t);
        let front = (0..flow.nx).rev().find(|x| flow.depth[flow.at(*x, 1)] > 0.01).unwrap() as f32 * 0.1 + 0.05 - 15.0;
        let ritter = 2.0 * (GRAVITY * h0).sqrt() * t;
        assert!(front > ritter * 0.6 && front < ritter * 1.1, "the front went {front} m, Ritter says {ritter}");
        let at_dam = flow.here(Vec2::new(15.0, 0.15)).unwrap().depth;
        assert!((at_dam - 4.0 / 9.0).abs() < 0.08, "{at_dam}");
        // And it never left the water level but at its front.
        assert!(finite(&flow));
    }

    #[test]
    fn a_spring_on_a_hillside_runs_down_and_fills_the_hollow_below() {
        // A slope down along x into a bowl, and the edges open.
        let bed = |p: Vec2| {
            let bowl = (p - Vec2::new(30.0, 10.0)).length();
            if p.x < 24.0 { (24.0 - p.x) * 0.15 } else { (bowl * bowl * 0.02 - 1.0).min(0.6) }
        };
        let mut flow = Flow::new(Vec2::ZERO, 80, 40, 0.5, bed);
        flow.sources.push(Source { at: Vec2::new(4.0, 10.0), wide: 1.0, rate: 0.6 });
        run(&mut flow, 40.0);
        assert!(finite(&flow));
        let bowl = flow.here(Vec2::new(30.0, 10.0)).expect("the bowl has water in it");
        assert!(bowl.depth > 0.2, "{bowl:?}");
        // On the way it runs down the hill.
        let on_the_way = flow.here(Vec2::new(14.0, 10.0)).expect("water on the hillside");
        assert!(on_the_way.moving.x > 0.2, "{on_the_way:?}");
        // What came up is all there, or went out.
        let all = flow.volume() + flow.gone;
        assert!(((all - flow.come) / flow.come).abs() < 1e-3, "{all} of {}", flow.come);
    }

    #[test]
    fn at_an_open_edge_a_river_goes_out_and_the_water_upstream_stays_as_deep() {
        let mut flow = Flow::new(Vec2::ZERO, 120, 10, 0.5, |p| -p.x * 0.02 - if (p.y - 2.5).abs() < 1.2 { 0.5 } else { 0.0 });
        flow.sources.push(Source { at: Vec2::new(2.0, 2.5), wide: 1.0, rate: 1.0 });
        run(&mut flow, 60.0);
        let a = flow.volume();
        run(&mut flow, 10.0);
        let b = flow.volume();
        assert!(flow.gone > 1.0, "nothing went out");
        assert!((a - b).abs() / a < 0.05, "it went on filling: {a} then {b}");
        // It is in its channel and goes along it.
        let here = flow.here(Vec2::new(40.0, 2.5)).unwrap();
        assert!(here.moving.x > 0.3 && here.depth > 0.05, "{here:?}");
    }

    #[test]
    fn what_goes_out_over_an_edge_is_told_of_and_comes_into_another() {
        // A channel down a slope, the lower half of it another stretch that begins a metre before
        // the first ends.
        let channel = |p: Vec2| 1.0 - p.x * 0.05 + if (p.y - 2.5).abs() > 1.2 { 0.6 } else { 0.0 };
        let mut upper = Flow::new(Vec2::ZERO, 40, 10, 0.5, channel);
        let mut lower = Flow::new(Vec2::new(19.0, 0.0), 40, 10, 0.5, channel);
        upper.sources.push(Source { at: Vec2::new(5.0, 2.5), wide: 1.0, rate: 0.5 });
        let mut elsewhere = 0.0;
        for _ in 0..1200 {
            upper.step(1.0 / 60.0);
            for (at, much) in std::mem::take(&mut upper.out) {
                if !lower.pour(at, much) {
                    elsewhere += f64::from(much);
                }
            }
            lower.step(1.0 / 60.0);
        }
        assert!(lower.come > 2.0, "{}", lower.come);
        assert!(elsewhere < 0.1 * lower.come, "{elsewhere} went back up the hill");
        assert!(lower.here(Vec2::new(30.0, 2.5)).is_some_and(|here| here.moving.x > 0.1));
        let all = upper.volume() + lower.volume() + lower.gone + elsewhere;
        assert!(((all - upper.come) / upper.come).abs() < 0.02, "{all} of {}", upper.come);
    }

    #[test]
    fn what_takes_up_room_in_it_raises_it_round_itself() {
        let mut flow = Flow::new(Vec2::ZERO, 40, 40, 0.25, |_| -1.0);
        flow.open = false;
        flow.fill_to(0.0, |_| true);
        let middle = flow.at(20, 20);
        let hull: Vec<usize> = (18..23).flat_map(|z| (18..23).map(move |x| (x, z))).map(|(x, z)| flow.at(x, z)).collect();
        let mut highest = f32::MIN;
        for _ in 0..60 {
            flow.take_up(hull.iter().map(|n| (*n, 0.5)));
            flow.step(1.0 / 60.0);
            let beside = (0..flow.nx).map(|x| flow.surface(flow.at(x, 10))).fold(f32::MIN, f32::max);
            highest = highest.max(beside);
        }
        assert!(highest > 0.02, "the water beside it rose no higher than {highest}");
        for _ in 0..1200 {
            flow.take_up(hull.iter().map(|n| (*n, 0.5)));
            flow.step(1.0 / 60.0);
        }
        // The water under it has gone aside, and all of it stands higher by as much as it takes up,
        // spread over all of it, but for the waves that still go to and fro in a walled pool.
        let rise = 25.0 * 0.5 / (40.0 * 40.0);
        let far = flow.here(Vec2::new(1.0, 1.0)).unwrap().level;
        assert!((far - rise).abs() < 0.03, "{far} for {rise}");
        assert!((flow.surface(middle) - far).abs() < 0.05 && flow.depth[middle] < 0.6, "{} {} {far}", flow.surface(middle), flow.depth[middle]);
    }

    #[test]
    fn nothing_past_reason_makes_it_go_wrong() {
        let mut flow = Flow::new(Vec2::ZERO, 20, 20, 0.0, |p| if p.x > 3.0 { f32::NAN } else { -1.0 });
        flow.fill_to(0.0, |_| true);
        flow.sources.push(Source { at: Vec2::splat(2.0), wide: 0.0, rate: 1e6 });
        flow.take_up([(0, f32::INFINITY), (99_999, 1.0), (3, -5.0)]);
        flow.step(f32::NAN);
        flow.step(10.0);
        for _ in 0..100 {
            flow.step(1.0 / 60.0);
        }
        assert!(finite(&flow));
        assert!(flow.here(Vec2::splat(f32::NAN)).is_none());
        assert!(flow.here(Vec2::splat(-100.0)).is_none());
    }
}

#[cfg(test)]
mod costs {
    use super::*;

    #[test]
    #[ignore = "it measures, and says what it finds"]
    fn what_a_step_costs() {
        let mut flow = Flow::new(Vec2::ZERO, 176, 176, 0.5, |p| (p.x * 0.3).sin() * 0.5 - p.y * 0.05);
        flow.fill_to(0.0, |_| true);
        flow.sources.push(Source { at: Vec2::new(40.0, 5.0), wide: 1.0, rate: 2.0 });
        for _ in 0..60 {
            flow.step(1.0 / 60.0);
        }
        let since = std::time::Instant::now();
        for _ in 0..120 {
            flow.step(1.0 / 60.0);
        }
        let each = since.elapsed().as_secs_f64() * 1000.0 / 120.0;
        let since = std::time::Instant::now();
        let mut n = 0;
        for _ in 0..20 {
            n += crate::water::stream::sheet(&flow).vertices.len();
        }
        let sheet = since.elapsed().as_secs_f64() * 1000.0 / 20.0;
        println!("COST 176 x 176 squares: {each:.2} ms a step of a sixtieth, the sheet {sheet:.2} ms ({} corners)", n / 20);
    }
}
