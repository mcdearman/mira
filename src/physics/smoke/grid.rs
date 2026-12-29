//! The air in a box: a grid of cells, each with how much smoke is in it, how hot it is and how
//! much unburnt fuel it holds, and between them how fast the air goes through each face, stepped
//! as Stam's stable fluids are ("Stable fluids", 1999) with what Fedkiw, Stam and Jensen added for
//! smoke ("Visual simulation of smoke", 2001): hot air rises, swirls are kept from dying away
//! (vorticity confinement), and nothing is squeezed (a pressure projection).
//!
//! The air's speed is kept on the faces between cells, each face the speed straight through it
//! (a staggered grid, as Harlow and Welch had it and Bridson's book has it): so a face against
//! something solid goes exactly as fast as that does, and air goes round what is in its way
//! rather than into it.
//!
//! Each step, in order:
//!
//! 1. What is solid in the box (colliders) is marked, and the faces of it move as it does.
//! 2. Everything is carried along by the air (semi-Lagrangian advection: each cell looks back
//!    along the air to where what is now in it was). Smoke, heat and fuel are carried a second
//!    time back and forth, and the difference taken off (MacCormack, as Selle et al. 2008 have
//!    it), so that a puff keeps its edges instead of blurring away.
//! 3. The source lets out smoke, heat and fuel; fuel burns where it is hot enough, into heat and
//!    smoke; smoke thins and heat is lost.
//! 4. Heat lifts the air and smoke weighs it down; swirls are given back; the air coming in at
//!    the windward sides is made the wind's.
//! 5. The air is made to neither gather nor thin anywhere (a pressure solve, by Jacobi
//!    iterations from the last step's pressure), so it flows round what is solid and out of the
//!    box's open sides.
//!
//! The grid is in the world's axes, not turned. Its sides are open: outside it is the wind, with
//! no smoke and no heat. Everything is kept finite and within bounds, whatever it is given.

use std::{
    collections::HashMap,
    sync::atomic::{AtomicU32, Ordering},
};

use glam::{IVec3, UVec3, Vec3};

use crate::{
    ecs::{Entity, Pool},
    physics::{soft::BodyView, wind::Air, Aabb, Iso, Shape},
};

/// The air's own temperature, in kelvin: what the heat in a cell is over.
pub const AIR_KELVIN: f32 = 290.0;
/// The hottest a cell gets, in kelvin over the air: a little over a wood fire's hottest.
pub const HOTTEST: f32 = 2400.0;
/// The hottest that fuel burning makes the air, in kelvin over it: a wood fire's flames are
/// some 1600 kelvin at their hottest.
pub const FLAME_PEAK: f32 = 1350.0;
/// The most smoke a cell holds.
pub const MOST_SMOKE: f32 = 40.0;
/// The fastest the air in the box moves, in metres a second.
pub const FASTEST: f32 = 40.0;
const GRAVITY: f32 = 9.81;
/// How much past where its neighbours would have it each cell's pressure is taken, as it is
/// worked out: some way short of 2, past which it would never settle.
const OVER_RELAX: f32 = 1.7;
/// How fast a source's air is brought to its jet's speed, a part a second at its middle: within a
/// step or two, so that what comes out comes out as fast as it says, whatever goes through it.
const JET_GRIP: f32 = 20.0;
/// How many cells apart the wind is looked up at, and filled in between.
const LATTICE: u32 = 6;

/// How the air in a box behaves (see [`super::Smoke`] for each).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Behaviour {
    pub lift: f32,
    pub weight: f32,
    pub curl: f32,
    pub fade: f32,
    pub cooling: f32,
    pub drag: f32,
    pub burn: f32,
    /// Kelvin a cell is warmed by for each of its fuel burnt.
    pub flame: f32,
    pub soot: f32,
    /// How much the air swells where fuel burns, per unit burnt.
    pub swell: f32,
    /// Kelvin over the air that fuel burns at.
    pub ignite: f32,
    /// How fast what is hot loses its heat as light, in kelvin a second at a thousand kelvin, and
    /// as the fourth power of its temperature: what keeps a flame short.
    pub radiate: f32,
    pub iterations: u32,
}

impl Default for Behaviour {
    fn default() -> Self {
        Self { lift: 1.0, weight: 0.02, curl: 0.4, fade: 0.15, cooling: 0.9, drag: 8.0, burn: 8.0, flame: 2500.0, soot: 0.35, swell: 0.6, ignite: 300.0, radiate: 200.0, iterations: 10 }
    }
}

impl Behaviour {
    /// Its numbers within reason.
    fn sound(&self) -> Self {
        let within = |n: f32, low: f32, high: f32, or: f32| if n.is_finite() { n.clamp(low, high) } else { or };
        let usual = Self::default();
        Self {
            lift: within(self.lift, 0.0, 10.0, usual.lift),
            weight: within(self.weight, 0.0, 10.0, usual.weight),
            curl: within(self.curl, 0.0, 4.0, usual.curl),
            fade: within(self.fade, 0.0, 50.0, usual.fade),
            cooling: within(self.cooling, 0.0, 50.0, usual.cooling),
            drag: within(self.drag, 0.0, 50.0, usual.drag),
            burn: within(self.burn, 0.0, 200.0, usual.burn),
            flame: within(self.flame, 0.0, HOTTEST, usual.flame),
            soot: within(self.soot, 0.0, 10.0, usual.soot),
            swell: within(self.swell, 0.0, 10.0, usual.swell),
            ignite: within(self.ignite, 0.0, HOTTEST, usual.ignite),
            radiate: within(self.radiate, 0.0, 1e4, usual.radiate),
            iterations: self.iterations.clamp(1, 200),
        }
    }
}

/// What lets out smoke, heat and fuel: a ball, strongest at its middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub at: Vec3,
    /// How far it reaches from its middle, across, up and deep.
    pub radius: Vec3,
    /// Smoke let out a second, at its middle.
    pub smoke: f32,
    /// Kelvin over the air that what is in it is warmed to.
    pub heat: f32,
    /// Fuel let out a second, at its middle.
    pub fuel: f32,
    /// How fast what is in it is thrown, metres a second.
    pub jet: Vec3,
}

impl Source {
    fn lets_out(&self) -> bool {
        self.smoke > 0.0 || self.heat > 0.0 || self.fuel > 0.0
    }
}

/// Something solid the air goes round: a collider, and how its body moves.
#[derive(Clone, Copy, Debug)]
pub struct Obstacle<'a> {
    pub shape: &'a Shape,
    pub iso: Iso,
    pub aabb: Aabb,
    pub entity: Entity,
}

/// What is round a box as it steps.
pub struct Around<'a> {
    pub air: &'a Air,
    /// Seconds, for the air's gusts.
    pub time: f32,
    pub obstacles: &'a [Obstacle<'a>],
    /// How each body that is solid in it moves: those not in it stand still.
    pub bodies: &'a HashMap<Entity, BodyView>,
}

/// The fire's light, as the last step left it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glow {
    /// How much of it glows: the cells' volumes, in cubic metres, each times how brightly it
    /// glows by [`glow_of`].
    pub power: f32,
    /// Where the light comes from on average.
    pub centre: Vec3,
    /// Its temperature on average, in kelvin, for its colour.
    pub kelvin: f32,
}

/// How brightly gas this hot glows, in kelvin: nothing below a dull red heat, then as the fourth
/// power of the temperature (as Stefan and Boltzmann have it), so a flame's heart outshines its
/// edges many times over. The shader has the same.
pub fn glow_of(kelvin: f32) -> f32 {
    if !kelvin.is_finite() {
        return 0.0;
    }
    let start = crate::noise::smoothstep(750.0, 1100.0, kelvin);
    start * (kelvin / 1500.0).powi(4)
}

/// The colour of something this hot, in kelvin, as linear red, green and blue with the most of
/// them at 1: deep red at a thousand, orange-red at fifteen hundred, toward yellow at two and a
/// half thousand (what the eye sees as yellow-white in a flame is that colour much brighter than
/// its edges). The Planckian locus as Krystek fitted it, from its chromaticity into sRGB's
/// primaries.
pub fn blackbody(kelvin: f32) -> Vec3 {
    let t = if kelvin.is_finite() { kelvin.clamp(800.0, 12000.0) } else { 800.0 };
    let u = (0.860_117_76 + 1.541_182_5e-4 * t + 1.286_412e-7 * t * t) / (1.0 + 8.424_202e-4 * t + 7.081_451_6e-7 * t * t);
    let v = (0.317_398_73 + 4.228_062_5e-5 * t + 4.204_817e-8 * t * t) / (1.0 - 2.897_418e-5 * t + 1.614_560_5e-7 * t * t);
    let d = 2.0 * u - 8.0 * v + 4.0;
    let (x, y) = (3.0 * u / d, 2.0 * v / d);
    let (big_x, big_z) = (x / y, (1.0 - x - y) / y);
    let rgb = Vec3::new(3.240_454_2 * big_x - 1.537_138_5 - 0.498_531_4 * big_z, -0.969_266 * big_x + 1.876_010_8 + 0.041_556 * big_z, 0.055_643_4 * big_x - 0.204_025_9 + 1.057_225_2 * big_z).max(Vec3::ZERO);
    rgb / rgb.max_element().max(1e-6)
}

/// One way of the air's speed, on the faces across that way: how many there are each way, and
/// where the first is, in cells (middles at whole numbers).
#[derive(Clone, Copy, Debug, Default)]
struct Faces {
    size: UVec3,
    offset: Vec3,
}

impl Faces {
    fn of(cells: UVec3, axis: usize) -> Self {
        let mut size = cells;
        size[axis] += 1;
        let mut offset = Vec3::ZERO;
        offset[axis] = -0.5;
        Self { size, offset }
    }

    fn len(&self) -> usize {
        (self.size.x * self.size.y * self.size.z) as usize
    }
}

/// The air in a box. See the module.
#[derive(Clone, Debug, Default)]
pub struct Volume {
    /// How many cells across, up and deep.
    pub size: UVec3,
    /// How big each cell is, in metres.
    pub cell: f32,
    /// The box's lowest corner, in the world.
    pub origin: Vec3,
    /// The air's speed through each face across x, y and z, metres a second.
    pub flow: [Vec<f32>; 3],
    faces: [Faces; 3],
    pub smoke: Vec<f32>,
    /// Kelvin over the air.
    pub heat: Vec<f32>,
    pub fuel: Vec<f32>,
    pressure: Vec<f32>,
    solid: Vec<bool>,
    solid_velocity: Vec<Vec3>,
    /// The air's velocity at each cell's middle, as the step began: what everything is carried by.
    centred: Vec<Vec3>,
    /// The wind round the box, at every [`LATTICE`]th cell.
    wind: Vec<Vec3>,
    wind_size: UVec3,
    /// The fire's light as the last step left it.
    pub glow: Glow,
    /// How many steps it has taken: what has drawn it knows when it has changed.
    pub steps: u64,
    /// Whether nothing is in it: none of smoke, heat or fuel anywhere, and nothing to draw.
    pub empty: bool,
}

impl Volume {
    /// A box of still, clean air `size` cells big, each `cell` metres, with its lowest corner at
    /// `origin`.
    pub fn new(size: UVec3, cell: f32, origin: Vec3) -> Self {
        let size = size.clamp(UVec3::splat(4), UVec3::splat(256));
        let n = (size.x * size.y * size.z) as usize;
        let cell = if cell.is_finite() { cell.clamp(0.005, 10.0) } else { 0.1 };
        let wind_size = size / LATTICE + UVec3::splat(2);
        let faces = [Faces::of(size, 0), Faces::of(size, 1), Faces::of(size, 2)];
        Self {
            size,
            cell,
            origin: if origin.is_finite() { origin } else { Vec3::ZERO },
            flow: faces.map(|f| vec![0.0; f.len()]),
            faces,
            smoke: vec![0.0; n],
            heat: vec![0.0; n],
            fuel: vec![0.0; n],
            pressure: vec![0.0; n],
            solid: vec![false; n],
            solid_velocity: vec![Vec3::ZERO; n],
            centred: vec![Vec3::ZERO; n],
            wind: vec![Vec3::ZERO; (wind_size.x * wind_size.y * wind_size.z) as usize],
            wind_size,
            glow: Glow::default(),
            steps: 0,
            empty: true,
        }
    }

    /// How many cells it has.
    pub fn len(&self) -> usize {
        self.smoke.len()
    }

    pub fn is_empty(&self) -> bool {
        self.smoke.is_empty()
    }

    /// How big the whole box is, in metres.
    pub fn extent(&self) -> Vec3 {
        self.size.as_vec3() * self.cell
    }

    pub fn index(&self, at: UVec3) -> usize {
        (at.x + self.size.x * (at.y + self.size.y * at.z)) as usize
    }

    /// The cell a place in the world is in, if it is in the box.
    pub fn cell_at(&self, at: Vec3) -> Option<UVec3> {
        let g = (at - self.origin) / self.cell;
        (g.is_finite() && g.cmpge(Vec3::ZERO).all() && g.cmplt(self.size.as_vec3()).all()).then(|| g.as_uvec3())
    }

    /// Where a cell's middle is in the world.
    pub fn centre_of(&self, at: UVec3) -> Vec3 {
        self.origin + (at.as_vec3() + 0.5) * self.cell
    }

    /// Whether a cell is in something solid, as the last step found.
    pub fn is_solid(&self, at: UVec3) -> bool {
        self.solid[self.index(at)]
    }

    /// How fast the air goes at a cell's middle, in metres a second: its faces' on average.
    pub fn velocity(&self, at: UVec3) -> Vec3 {
        let face = |axis: usize, d: u32| {
            let mut c = at;
            c[axis] += d;
            let size = self.faces[axis].size;
            self.flow[axis][(c.x + size.x * (c.y + size.y * c.z)) as usize]
        };
        Vec3::new(face(0, 0) + face(0, 1), face(1, 0) + face(1, 1), face(2, 0) + face(2, 1)) * 0.5
    }

    /// All the smoke in it: the smoke in each cell times how big a cell is, in cubic metres of
    /// smoke at 1.
    pub fn total_smoke(&self) -> f32 {
        self.smoke.iter().sum::<f32>() * self.cell.powi(3)
    }

    /// All the heat in it, in kelvin cubic metres.
    pub fn total_heat(&self) -> f32 {
        self.heat.iter().sum::<f32>() * self.cell.powi(3)
    }

    /// Moves what is in it by whole cells, as the box is moved the same way: what was in the box
    /// and still is stays where it is in the world, and what comes into it is clean air moving
    /// at `fill`.
    pub fn shift(&mut self, by: IVec3, fill: Vec3) {
        if by == IVec3::ZERO {
            return;
        }
        self.origin += by.as_vec3() * self.cell;
        let fill = if fill.is_finite() { fill.clamp_length_max(FASTEST) } else { Vec3::ZERO };
        // Where in the box as it was each cell's (or face's) air comes from, if it was in it.
        let from = |size: UVec3| -> Vec<Option<usize>> {
            let size = size.as_ivec3();
            (0..size.z)
                .flat_map(|z| (0..size.y).flat_map(move |y| (0..size.x).map(move |x| IVec3::new(x, y, z) + by)))
                .map(|at| (at.cmpge(IVec3::ZERO).all() && at.cmplt(size).all()).then(|| (at.x + size.x * (at.y + size.y * at.z)) as usize))
                .collect()
        };
        let moved = |field: &mut Vec<f32>, from: &[Option<usize>], or: f32| *field = from.iter().map(|j| j.map_or(or, |j| field[j])).collect();
        let cells = from(self.size);
        moved(&mut self.smoke, &cells, 0.0);
        moved(&mut self.heat, &cells, 0.0);
        moved(&mut self.fuel, &cells, 0.0);
        moved(&mut self.pressure, &cells, 0.0);
        for axis in 0..3 {
            let faces = from(self.faces[axis].size);
            moved(&mut self.flow[axis], &faces, fill[axis]);
        }
    }

    /// Puts a puff of smoke and heat in it: `amount` cubic metres of smoke at 1, in a ball as big
    /// as that would be if it were thick, `heat` kelvin over the air at its middle.
    pub fn puff(&mut self, at: Vec3, amount: f32, heat: f32) {
        if !at.is_finite() || !amount.is_finite() || amount <= 0.0 {
            return;
        }
        let amount = amount.min(1e5);
        let heat = if heat.is_finite() { heat.clamp(0.0, HOTTEST) } else { 0.0 };
        let radius = (amount * 3.0 / (4.0 * std::f32::consts::PI)).cbrt().max(self.cell * 1.5);
        // As much in the cells as was asked for: the ball's falloff takes some of it.
        let mut weights = Vec::new();
        let mut sum = 0.0;
        self.each_near(at, Vec3::splat(radius), |i, w| {
            weights.push((i, w));
            sum += w;
        });
        if sum <= 0.0 {
            return;
        }
        let per = amount / (sum * self.cell.powi(3));
        for (i, w) in weights {
            if self.solid[i] {
                continue;
            }
            self.smoke[i] = (self.smoke[i] + per * w).min(MOST_SMOKE);
            self.heat[i] = self.heat[i].max(heat * w);
        }
        self.empty = false;
    }

    /// Each cell within `radius` of a place (across, up and deep), with how near its middle it
    /// is: 1 at the middle, 0 at the edge.
    fn each_near(&self, at: Vec3, radius: Vec3, mut each: impl FnMut(usize, f32)) {
        let low = ((at - radius - self.origin) / self.cell).floor().max(Vec3::ZERO);
        let high = ((at + radius - self.origin) / self.cell).ceil().min(self.size.as_vec3());
        if !low.is_finite() || !high.is_finite() {
            return;
        }
        let (low, high) = (low.as_uvec3(), high.as_uvec3());
        for z in low.z..high.z {
            for y in low.y..high.y {
                for x in low.x..high.x {
                    let at_cell = UVec3::new(x, y, z);
                    let off = ((self.centre_of(at_cell) - at) / radius).length();
                    if off < 1.0 {
                        let w = 1.0 - off * off;
                        each(self.index(at_cell), w * w);
                    }
                }
            }
        }
    }

    /// One step of `dt` seconds. See the module.
    pub fn step(&mut self, dt: f32, behaviour: &Behaviour, sources: &[Source], around: &Around) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(0.1);
        let b = behaviour.sound();
        if self.empty && !sources.iter().any(Source::lets_out) {
            // Clean air with nothing let into it stays clean: there is nothing to see in it.
            self.glow = Glow::default();
            return;
        }
        self.steps += 1;
        self.blow(around);
        self.mark_solids(around);

        // ---- 1 and 2. Carried along, and what is solid moves the air against it.
        self.hold_to_solids();
        let mut centred = std::mem::take(&mut self.centred);
        centred.resize(self.len(), Vec3::ZERO);
        each_cell(&mut centred, self.size, |_, c| self.velocity(c));
        self.centred = centred;
        let (back, forward) = self.traces(dt);
        let flow = [0, 1, 2].map(|axis| self.carry_flow(axis, dt));
        self.smoke = self.carry(&self.smoke, &back, &forward);
        self.heat = self.carry(&self.heat, &back, &forward);
        if sources.iter().any(|s| s.fuel > 0.0) || self.fuel.iter().any(|f| *f > 0.0) {
            self.fuel = self.carry_plain(&self.fuel, &back);
        }
        self.flow = flow;
        for i in 0..self.len() {
            if self.solid[i] {
                self.smoke[i] = 0.0;
                self.heat[i] = 0.0;
                self.fuel[i] = 0.0;
            }
        }

        // ---- 3. Let out, burnt, thinned and cooled.
        for source in sources {
            self.let_out(source, dt);
        }
        let swell = self.burn(&b, dt);

        // ---- 4. Lifted, swirled, and the wind let in.
        self.push(&b, dt);

        // ---- 5. Neither gathered nor thinned.
        self.hold_to_solids();
        self.project(b.iterations, swell.as_deref());
        self.settle();
    }

    /// The wind at every [`LATTICE`]th cell of the box and round it.
    fn blow(&mut self, around: &Around) {
        let (n, step) = (self.wind_size, LATTICE as f32 * self.cell);
        let time = if around.time.is_finite() { around.time } else { 0.0 };
        for z in 0..n.z {
            for y in 0..n.y {
                for x in 0..n.x {
                    let at = self.origin + Vec3::new(x as f32, y as f32, z as f32) * step;
                    let v = around.air.velocity(at, time);
                    self.wind[(x + n.x * (y + n.y * z)) as usize] = if v.is_finite() { v.clamp_length_max(FASTEST) } else { Vec3::ZERO };
                }
            }
        }
    }

    /// The wind at a grid position (in cells, middles at whole numbers), in or out of the box.
    fn wind_at(&self, g: Vec3) -> Vec3 {
        let n = self.wind_size;
        let l = ((g + 0.5) / LATTICE as f32).clamp(Vec3::ZERO, (n - UVec3::ONE).as_vec3() - 1e-3);
        let f = l.floor();
        let t = l - f;
        let c = f.as_uvec3();
        let at = |dx: u32, dy: u32, dz: u32| self.wind[((c.x + dx) + n.x * ((c.y + dy) + n.y * (c.z + dz))) as usize];
        let x00 = at(0, 0, 0).lerp(at(1, 0, 0), t.x);
        let x10 = at(0, 1, 0).lerp(at(1, 1, 0), t.x);
        let x01 = at(0, 0, 1).lerp(at(1, 0, 1), t.x);
        let x11 = at(0, 1, 1).lerp(at(1, 1, 1), t.x);
        x00.lerp(x10, t.y).lerp(x01.lerp(x11, t.y), t.z)
    }

    /// Which cells are in something solid, and how fast that moves there.
    fn mark_solids(&mut self, around: &Around) {
        self.solid.fill(false);
        let bounds = Aabb { min: self.origin, max: self.origin + self.extent() };
        let size = self.size;
        for obstacle in around.obstacles {
            if !obstacle.aabb.overlaps(&bounds) {
                continue;
            }
            let body = around.bodies.get(&obstacle.entity).copied();
            let mover = |at: Vec3| body.map_or(Vec3::ZERO, |b| b.linear_velocity + b.angular_velocity.cross(at - b.position));
            let low = ((obstacle.aabb.min - self.origin) / self.cell - 0.5).ceil().max(Vec3::ZERO);
            let high = ((obstacle.aabb.max - self.origin) / self.cell - 0.5).floor().min(size.as_vec3() - 1.0);
            if !low.is_finite() || !high.is_finite() || low.cmpgt(high).any() {
                continue;
            }
            let (low, high) = (low.as_uvec3(), high.as_uvec3());
            match obstacle.shape {
                // Ground and meshes by columns: whatever is below where a line down meets them.
                Shape::TriMesh(_) | Shape::Field(_) => {
                    let top = self.origin.y + self.extent().y + 0.01;
                    for z in low.z..=high.z {
                        for x in low.x..=high.x {
                            let column = self.centre_of(UVec3::new(x, 0, z));
                            let from = Vec3::new(column.x, top, column.z);
                            let Some((t, _)) = obstacle.shape.ray(&obstacle.iso, from, Vec3::NEG_Y, self.extent().y + 0.02) else { continue };
                            let ground = top - t;
                            for y in 0..size.y {
                                let at = UVec3::new(x, y, z);
                                if self.centre_of(at).y < ground {
                                    let i = self.index(at);
                                    self.solid[i] = true;
                                    self.solid_velocity[i] = Vec3::ZERO;
                                }
                            }
                        }
                    }
                }
                shape => {
                    for z in low.z..=high.z {
                        for y in low.y..=high.y {
                            for x in low.x..=high.x {
                                let at = UVec3::new(x, y, z);
                                let p = self.centre_of(at);
                                if inside(shape, &obstacle.iso, p) {
                                    let i = self.index(at);
                                    self.solid[i] = true;
                                    let v = mover(p);
                                    self.solid_velocity[i] = if v.is_finite() { v.clamp_length_max(FASTEST) } else { Vec3::ZERO };
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Each face of what is solid goes as fast as that does, straight through it.
    fn hold_to_solids(&mut self) {
        let n = self.size;
        for axis in 0..3 {
            let faces = self.faces[axis].size;
            let mut step = UVec3::ZERO;
            step[axis] = 1;
            for z in 0..faces.z {
                for y in 0..faces.y {
                    for x in 0..faces.x {
                        let at = UVec3::new(x, y, z);
                        // The cells either side of it, where there are.
                        let after = (at[axis] < n[axis]).then(|| self.index(at));
                        let before = (at[axis] > 0).then(|| self.index(at - step));
                        let solid = [before, after].into_iter().flatten().find(|i| self.solid[*i]);
                        if let Some(i) = solid {
                            self.flow[axis][(x + faces.x * (y + faces.y * z)) as usize] = self.solid_velocity[i][axis];
                        }
                    }
                }
            }
        }
    }

    /// The speed through one way's faces at a grid position (in cells), and the wind's where it is
    /// out of the box.
    fn flow_at(&self, axis: usize, g: Vec3) -> f32 {
        let faces = self.faces[axis];
        let p = g - faces.offset;
        let n = faces.size.as_ivec3();
        let f = p.floor();
        let t = p - f;
        let c = f.as_ivec3();
        let field = &self.flow[axis];
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        if c.cmpge(IVec3::ZERO).all() && (c + 1).cmplt(n).all() {
            let (sy, sz) = (n.x as usize, (n.x * n.y) as usize);
            let i = c.x as usize + sy * c.y as usize + sz * c.z as usize;
            let x00 = lerp(field[i], field[i + 1], t.x);
            let x10 = lerp(field[i + sy], field[i + sy + 1], t.x);
            let x01 = lerp(field[i + sz], field[i + sz + 1], t.x);
            let x11 = lerp(field[i + sz + sy], field[i + sz + sy + 1], t.x);
            return lerp(lerp(x00, x10, t.y), lerp(x01, x11, t.y), t.z);
        }
        // Out of the box it is the wind, which changes little from one cell to the next.
        let wind = self.wind_at(g)[axis];
        let tap = |dx: i32, dy: i32, dz: i32| {
            let at = c + IVec3::new(dx, dy, dz);
            if at.cmpge(IVec3::ZERO).all() && at.cmplt(n).all() { field[(at.x + n.x * (at.y + n.y * at.z)) as usize] } else { wind }
        };
        let x00 = lerp(tap(0, 0, 0), tap(1, 0, 0), t.x);
        let x10 = lerp(tap(0, 1, 0), tap(1, 1, 0), t.x);
        let x01 = lerp(tap(0, 0, 1), tap(1, 0, 1), t.x);
        let x11 = lerp(tap(0, 1, 1), tap(1, 1, 1), t.x);
        lerp(lerp(x00, x10, t.y), lerp(x01, x11, t.y), t.z)
    }

    /// The air's velocity at a grid position (in cells, middles at whole numbers), as the step
    /// began, and the wind's out of the box.
    fn velocity_at(&self, g: Vec3) -> Vec3 {
        let n = self.size.as_ivec3();
        let f = g.floor();
        let t = g - f;
        let c = f.as_ivec3();
        let v = &self.centred;
        if c.cmpge(IVec3::ZERO).all() && (c + 1).cmplt(n).all() {
            let (sy, sz) = (n.x as usize, (n.x * n.y) as usize);
            let i = c.x as usize + sy * c.y as usize + sz * c.z as usize;
            let x00 = v[i].lerp(v[i + 1], t.x);
            let x10 = v[i + sy].lerp(v[i + sy + 1], t.x);
            let x01 = v[i + sz].lerp(v[i + sz + 1], t.x);
            let x11 = v[i + sz + sy].lerp(v[i + sz + sy + 1], t.x);
            return x00.lerp(x10, t.y).lerp(x01.lerp(x11, t.y), t.z);
        }
        let wind = self.wind_at(g);
        let tap = |dx: i32, dy: i32, dz: i32| {
            let at = c + IVec3::new(dx, dy, dz);
            if at.cmpge(IVec3::ZERO).all() && at.cmplt(n).all() { v[(at.x + n.x * (at.y + n.y * at.z)) as usize] } else { wind }
        };
        let x00 = tap(0, 0, 0).lerp(tap(1, 0, 0), t.x);
        let x10 = tap(0, 1, 0).lerp(tap(1, 1, 0), t.x);
        let x01 = tap(0, 0, 1).lerp(tap(1, 0, 1), t.x);
        let x11 = tap(0, 1, 1).lerp(tap(1, 1, 1), t.x);
        x00.lerp(x10, t.y).lerp(x01.lerp(x11, t.y), t.z)
    }

    /// For each cell, where what is in it now was a step ago, and where what is in it would be a
    /// step on: both in cells. Back along the air in two halves (the midpoint way), which keeps a
    /// swirl round.
    fn traces(&self, dt: f32) -> (Vec<Vec3>, Vec<Vec3>) {
        let over = dt / self.cell;
        let (reach, most) = (Vec3::splat(-2.0), self.size.as_vec3() + 1.0);
        let mut back = vec![Vec3::ZERO; self.len()];
        let mut forward = vec![Vec3::ZERO; self.len()];
        each_cell(&mut back, self.size, |i, c| {
            let g = c.as_vec3();
            let mid = g - self.centred[i] * over * 0.5;
            (g - self.velocity_at(mid) * over).clamp(reach, most)
        });
        each_cell(&mut forward, self.size, |i, c| (c.as_vec3() + self.centred[i] * over).clamp(reach, most));
        (back, forward)
    }

    /// One way's faces carried back along the air: each looks back along the air through it (its
    /// own speed, and the cells' either side of it across).
    fn carry_flow(&self, axis: usize, dt: f32) -> Vec<f32> {
        let faces = self.faces[axis];
        let n = self.size;
        let mut step = UVec3::ZERO;
        step[axis] = 1;
        let over = dt / self.cell;
        let (reach, most) = (Vec3::splat(-2.0), self.size.as_vec3() + 1.0);
        let own = &self.flow[axis];
        let mut out = vec![0.0; faces.len()];
        each_cell(&mut out, faces.size, |j, at| {
            let g = at.as_vec3() + faces.offset;
            let after = (at[axis] < n[axis]).then(|| self.centred[self.index(at)]);
            let before = (at[axis] > 0).then(|| self.centred[self.index(at - step)]);
            let mut v = match (before, after) {
                (Some(a), Some(b)) => (a + b) * 0.5,
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => Vec3::ZERO,
            };
            v[axis] = own[j];
            let back = (g - v * over).clamp(reach, most);
            self.flow_at(axis, back)
        });
        out
    }

    /// A field carried back along the air once.
    fn carry_plain(&self, field: &[f32], back: &[Vec3]) -> Vec<f32> {
        let mut out = vec![0.0; self.len()];
        each_cell(&mut out, self.size, |i, _| sample(field, self.size, back[i]).0);
        out
    }

    /// A field carried along the air, the MacCormack way: carried back, then that carried
    /// forward again to see how far it has gone wrong, half of that put right, and kept within
    /// what was round where it came from.
    fn carry(&self, field: &[f32], back: &[Vec3], forward: &[Vec3]) -> Vec<f32> {
        let mut ahead = vec![(0.0, 0.0, 0.0); self.len()];
        each_cell(&mut ahead, self.size, |i, _| sample(field, self.size, back[i]));
        let once: Vec<f32> = ahead.iter().map(|a| a.0).collect();
        let mut out = vec![0.0; self.len()];
        each_cell(&mut out, self.size, |i, _| {
            let (there, low, high) = ahead[i];
            if high <= 0.0 {
                return 0.0;
            }
            // Where it would be carried out of the box there is nothing to check it against: what
            // is outside is not kept, and taken as nothing it would pile up at the box's side.
            if !inside_grid(forward[i], self.size) {
                return there;
            }
            let again = sample(&once, self.size, forward[i]).0;
            (there + 0.5 * (field[i] - again)).clamp(low, high)
        });
        out
    }

    /// What a source lets out this step.
    fn let_out(&mut self, source: &Source, dt: f32) {
        if !source.at.is_finite() {
            return;
        }
        let radius = if source.radius.is_finite() { source.radius.clamp(Vec3::splat(self.cell * 1.2), Vec3::splat(1e3)) } else { Vec3::splat(self.cell * 2.0) };
        let smoke = if source.smoke.is_finite() { source.smoke.clamp(0.0, 1e3) } else { 0.0 };
        let heat = if source.heat.is_finite() { source.heat.clamp(0.0, HOTTEST) } else { 0.0 };
        let fuel = if source.fuel.is_finite() { source.fuel.clamp(0.0, 1e3) } else { 0.0 };
        let jet = if source.jet.is_finite() { source.jet.clamp_length_max(FASTEST) } else { Vec3::ZERO };
        if smoke <= 0.0 && heat <= 0.0 && fuel <= 0.0 {
            return;
        }
        // A little flicker, so that the same air does not come out every step.
        let steps = self.steps;
        let flicker = move |i: usize| {
            let k = (steps.wrapping_mul(0x9e37_79b9) ^ (i as u64).wrapping_mul(0x85eb_ca6b)) as u32;
            let k = k.wrapping_mul(0x2c1b_3c6d) ^ (k >> 15);
            (k & 0xffff) as f32 / 65535.0
        };
        let mut cells = Vec::new();
        self.each_near(source.at, radius, |i, w| cells.push((i, w)));
        cells.retain(|(i, _)| !self.solid[*i]);
        // As much at the cell nearest its middle as it lets out at its middle: a ball only a few
        // cells across has none of their middles at its own, and would let out only half as much
        // and as hot as it says.
        let most = cells.iter().map(|(_, w)| *w).fold(0.0, f32::max);
        if most <= 0.0 {
            return;
        }
        // How much of the way its faces go to the jet's speed in this step, at its middle.
        let grip = 1.0 - (-JET_GRIP * dt).exp();
        let n = self.size;
        for (i, w) in cells {
            let w = w / most;
            let f = 0.6 + 0.8 * flicker(i);
            self.smoke[i] = (self.smoke[i] + smoke * w * f * dt).min(MOST_SMOKE);
            self.heat[i] = self.heat[i].max(heat * w * f.min(1.0));
            self.fuel[i] = (self.fuel[i] + fuel * w * f * dt).min(1.0);
            if jet != Vec3::ZERO {
                // Its faces toward the jet's speed, along the jet only: across it the air goes
                // through the source as it would, so the source is not a wall that the wind has to
                // go round, with an eddy behind it that pulls what comes out of it down.
                let toward = jet * (0.7 + 0.6 * flicker(i + 7919));
                let way = jet.normalize_or_zero().abs();
                let c = UVec3::new((i % n.x as usize) as u32, ((i / n.x as usize) % n.y as usize) as u32, (i / (n.x * n.y) as usize) as u32);
                for axis in 0..3 {
                    if way[axis] <= 0.0 {
                        continue;
                    }
                    let size = self.faces[axis].size;
                    for d in 0..2 {
                        let mut at = c;
                        at[axis] += d;
                        let j = (at.x + size.x * (at.y + size.y * at.z)) as usize;
                        let had = self.flow[axis][j];
                        self.flow[axis][j] = had + (toward[axis] - had) * w * grip * way[axis];
                    }
                }
            }
            self.empty = false;
        }
    }

    /// Fuel burns where it is hot enough, into heat and soot; smoke thins and heat is lost. Gives
    /// how much the air swells in each cell, where anything burns.
    fn burn(&mut self, b: &Behaviour, dt: f32) -> Option<Vec<f32>> {
        let fade = (-b.fade * dt).exp();
        let cool = (-b.cooling * dt).exp();
        let burns = 1.0 - (-b.burn * dt).exp();
        let mut swell: Option<Vec<f32>> = None;
        for i in 0..self.len() {
            let fuel = self.fuel[i];
            if fuel > 1e-6 && self.heat[i] >= b.ignite {
                let burnt = fuel * burns;
                self.fuel[i] = fuel - burnt;
                // Burning heats the air toward a flame's heat, and no hotter.
                self.heat[i] = (self.heat[i] + burnt * b.flame).min(self.heat[i].max(FLAME_PEAK));
                self.smoke[i] = (self.smoke[i] + burnt * b.soot).min(MOST_SMOKE);
                if b.swell > 0.0 {
                    swell.get_or_insert_with(|| vec![0.0; self.smoke.len()])[i] = burnt * b.swell / dt;
                }
            }
            self.smoke[i] *= fade;
            let heat = self.heat[i] * cool;
            let kelvin = (AIR_KELVIN + heat) / 1000.0;
            let shone = b.radiate * (kelvin * kelvin * kelvin * kelvin - 0.007) * dt;
            self.heat[i] = (heat - shone.max(0.0)).max(0.0);
        }
        swell
    }

    /// Heat lifts, smoke weighs down, swirls are given back, and the air coming in at the box's
    /// windward sides is made the wind's.
    ///
    /// The wind is let in only at the sides it blows in at, in a band a few cells deep (a sponge,
    /// as it is called): through the rest of the box the air moves only as it is carried, lifted
    /// and pressed. Pulling the air everywhere toward the wind would hold it to the wind's own way
    /// everywhere, and the air a rising plume draws in under it and pushes aside over it would be
    /// taken from it as fast as it came: smoke in a breeze would hardly rise at all.
    fn push(&mut self, b: &Behaviour, dt: f32) {
        let n = self.size;
        // What pushes each cell up, and its swirls' push: each face is pushed by the cells either
        // side of it.
        let lift: Vec<f32> = (0..self.len()).map(|i| GRAVITY * (b.lift * self.heat[i] / (AIR_KELVIN + self.heat[i]) - b.weight * self.smoke[i])).collect();
        let swirl = if b.curl > 0.0 { Some(self.confinement(b.curl * self.cell)) } else { None };
        let mut breeze = vec![Vec3::ZERO; self.len()];
        each_cell(&mut breeze, n, |_, c| self.wind_at(c.as_vec3()));
        for axis in 0..3 {
            let faces = self.faces[axis];
            let mut step = UVec3::ZERO;
            step[axis] = 1;
            let old = &self.flow[axis];
            let mut out = vec![0.0; faces.len()];
            each_cell(&mut out, faces.size, |j, at| {
                let after = (at[axis] < n[axis]).then(|| self.index(at));
                let before = (at[axis] > 0).then(|| self.index(at - step));
                // What the cells either side of it say, on average, as half each.
                let either = |of: &dyn Fn(usize) -> f32| match (before, after) {
                    (Some(a), Some(b)) => (of(a) + of(b)) * 0.5,
                    (Some(a), None) | (None, Some(a)) => of(a) * 0.5,
                    (None, None) => 0.0,
                };
                let mut v = old[j];
                if axis == 1 {
                    v += either(&|i| lift[i]) * dt;
                }
                if let Some(swirl) = &swirl {
                    v += either(&|i| swirl[i][axis]) * dt;
                }
                let windward = self.windward(at.as_vec3() + faces.offset, || match (before, after) {
                    (Some(a), Some(b)) => (breeze[a] + breeze[b]) * 0.5,
                    (Some(a), None) | (None, Some(a)) => breeze[a],
                    (None, None) => Vec3::ZERO,
                });
                if let Some((wind, windward)) = windward {
                    v += (wind[axis] - v) * (1.0 - (-b.drag * windward * dt).exp());
                }
                v
            });
            self.flow[axis] = out;
        }
    }

    /// How far a grid position (in cells, middles at whole numbers) is into the band along the
    /// sides the wind blows in at, with the wind there (as `wind` gives it, asked only near a
    /// side): 1 at the box's side where the wind comes in square to it, down to 0 a few cells in,
    /// and nothing along the sides it goes out at or along. Not the top or the bottom: the wind is
    /// near enough level.
    fn windward(&self, g: Vec3, wind: impl FnOnce() -> Vec3) -> Option<(Vec3, f32)> {
        const BAND: f32 = 3.0;
        let n = self.size.as_vec3();
        // How far in from each side across and deep, in cells.
        let deep = [g.x + 0.5, n.x - 0.5 - g.x, g.z + 0.5, n.z - 0.5 - g.z];
        if deep.iter().all(|d| *d >= BAND) {
            return None;
        }
        let wind = wind();
        let speed = wind.length();
        if speed < 1e-3 {
            return None;
        }
        // How squarely the wind comes in at each of those sides.
        let coming = [wind.x, -wind.x, wind.z, -wind.z];
        let most = deep.iter().zip(coming).map(|(d, c)| (1.0 - d / BAND).clamp(0.0, 1.0).powi(2) * (c / speed).clamp(0.0, 1.0)).fold(0.0, f32::max);
        (most > 0.0).then_some((wind, most))
    }

    /// The push that gives each cell's swirl back what stepping takes from it: toward where the air
    /// turns faster, across how it turns, as Fedkiw, Stam and Jensen have it.
    fn confinement(&self, strength: f32) -> Vec<Vec3> {
        let n = self.size;
        let (sy, sz) = (n.x as usize, (n.x * n.y) as usize);
        let mut velocity = vec![Vec3::ZERO; self.len()];
        each_cell(&mut velocity, n, |_, c| self.velocity(c));
        let v = &velocity;
        let over = 0.5 / self.cell;
        let mut swirl = vec![Vec3::ZERO; self.len()];
        each_cell(&mut swirl, n, |i, c| {
            let at = |j: usize, there: bool| if there { v[j] } else { v[i] };
            let (l, r) = (at(i.wrapping_sub(1), c.x > 0), at(i + 1, c.x + 1 < n.x));
            let (d, u) = (at(i.wrapping_sub(sy), c.y > 0), at(i + sy, c.y + 1 < n.y));
            let (k, f) = (at(i.wrapping_sub(sz), c.z > 0), at(i + sz, c.z + 1 < n.z));
            Vec3::new((u.z - d.z) - (f.y - k.y), (f.x - k.x) - (r.z - l.z), (r.y - l.y) - (u.x - d.x)) * over
        });
        let turning: Vec<f32> = swirl.iter().map(|w| w.length()).collect();
        let mut push = vec![Vec3::ZERO; self.len()];
        each_cell(&mut push, n, |i, c| {
            if self.solid[i] {
                return Vec3::ZERO;
            }
            let s = |j: usize, there: bool| if there { turning[j] } else { turning[i] };
            let towards = Vec3::new(
                s(i + 1, c.x + 1 < n.x) - s(i.wrapping_sub(1), c.x > 0),
                s(i + sy, c.y + 1 < n.y) - s(i.wrapping_sub(sy), c.y > 0),
                s(i + sz, c.z + 1 < n.z) - s(i.wrapping_sub(sz), c.z > 0),
            );
            let length = towards.length();
            if length > 1e-6 { (towards / length).cross(swirl[i]) * strength } else { Vec3::ZERO }
        });
        push
    }

    /// Makes the air neither gather nor thin anywhere, but where fuel burns, where it swells.
    fn project(&mut self, iterations: u32, swell: Option<&[f32]>) {
        let n = self.size;
        let len = self.len();
        let h = self.cell;
        let (sy, sz) = (n.x as usize, (n.x * n.y) as usize);
        let solid = &self.solid;
        let face = |axis: usize, at: UVec3| {
            let size = self.faces[axis].size;
            (at.x + size.x * (at.y + size.y * at.z)) as usize
        };
        // What flows out of each cell through its faces, less what flows in.
        let mut divergence = vec![0.0f32; len];
        each_cell(&mut divergence, n, |i, c| {
            if solid[i] {
                return 0.0;
            }
            let mut out = 0.0;
            for axis in 0..3 {
                let mut next = c;
                next[axis] += 1;
                out += self.flow[axis][face(axis, next)] - self.flow[axis][face(axis, c)];
            }
            let wanted = swell.map_or(0.0, |s| s[i]);
            (out / h - wanted) * h * h
        });
        // Gauss and Seidel's way, over-relaxed, in two colours as a chessboard's: each cell from its
        // neighbours as they are now, the white cells' neighbours all black and the black's white,
        // so that each colour's cells can be worked out at once. It comes to the answer some
        // three times as fast as from the neighbours as they were (Jacobi's way).
        let pressure: Vec<AtomicU32> = std::mem::take(&mut self.pressure).into_iter().map(|p| AtomicU32::new(p.to_bits())).collect();
        let get = |j: usize| f32::from_bits(pressure[j].load(Ordering::Relaxed));
        let mut each = vec![(); len];
        for _ in 0..iterations {
            for colour in 0..2u32 {
                each_cell(&mut each, n, |i, c| {
                    if (c.x + c.y + c.z) % 2 != colour || solid[i] {
                        return;
                    }
                    // Outside the box the pressure is the air's, nothing over; what is solid is no
                    // neighbour, as nothing goes through its faces.
                    let mut sum = 0.0;
                    let mut open = 0u32;
                    let mut by = |j: usize, there: bool| {
                        if !there {
                            open += 1;
                        } else if !solid[j] {
                            sum += get(j);
                            open += 1;
                        }
                    };
                    by(i.wrapping_sub(1), c.x > 0);
                    by(i + 1, c.x + 1 < n.x);
                    by(i.wrapping_sub(sy), c.y > 0);
                    by(i + sy, c.y + 1 < n.y);
                    by(i.wrapping_sub(sz), c.z > 0);
                    by(i + sz, c.z + 1 < n.z);
                    if open > 0 {
                        let own = get(i);
                        let solved = (sum - divergence[i]) / open as f32;
                        pressure[i].store((own + (solved - own) * OVER_RELAX).to_bits(), Ordering::Relaxed);
                    }
                });
            }
        }
        let pressure: Vec<f32> = pressure.into_iter().map(|p| f32::from_bits(p.into_inner())).collect();
        // Each face between two cells of air (or air and outside) is sped by the difference in
        // pressure across it; one against what is solid is left as that moves.
        let p = &pressure;
        for axis in 0..3 {
            let faces = self.faces[axis].size;
            let mut step = UVec3::ZERO;
            step[axis] = 1;
            let old = &self.flow[axis];
            let mut out = vec![0.0; old.len()];
            each_cell(&mut out, faces, |j, at| {
                let after = (at[axis] < n[axis]).then(|| self.index(at));
                let before = (at[axis] > 0).then(|| self.index(at - step));
                if before.is_some_and(|i| solid[i]) || after.is_some_and(|i| solid[i]) {
                    return old[j];
                }
                let high = after.map_or(0.0, |i| p[i]);
                let low = before.map_or(0.0, |i| p[i]);
                old[j] - (high - low) / h
            });
            self.flow[axis] = out;
        }
        self.pressure = pressure;
    }

    /// Everything kept finite and within bounds, and how brightly the fire glows worked out.
    fn settle(&mut self) {
        let volume = self.cell.powi(3);
        let mut glow = Glow::default();
        let mut weighted = Vec3::ZERO;
        let mut kelvin = 0.0;
        let mut any = false;
        let finite = |x: f32, most: f32| if x.is_finite() { x.clamp(0.0, most) } else { 0.0 };
        for z in 0..self.size.z {
            for y in 0..self.size.y {
                for x in 0..self.size.x {
                    let at = UVec3::new(x, y, z);
                    let i = self.index(at);
                    let smoke = finite(self.smoke[i], MOST_SMOKE);
                    let heat = finite(self.heat[i], HOTTEST);
                    let fuel = finite(self.fuel[i], 1.0);
                    // So little it is gone, so that clean air is known to be clean.
                    self.smoke[i] = if smoke < 1e-5 { 0.0 } else { smoke };
                    self.heat[i] = if heat < 1e-3 { 0.0 } else { heat };
                    self.fuel[i] = if fuel < 1e-6 { 0.0 } else { fuel };
                    if !self.pressure[i].is_finite() {
                        self.pressure[i] = 0.0;
                    }
                    any |= self.smoke[i] > 0.0 || self.heat[i] > 0.0 || self.fuel[i] > 0.0;
                    let shine = glow_of(AIR_KELVIN + self.heat[i]) * volume;
                    if shine > 0.0 {
                        glow.power += shine;
                        weighted += self.centre_of(at) * shine;
                        kelvin += (AIR_KELVIN + self.heat[i]) * shine;
                    }
                }
            }
        }
        for flow in &mut self.flow {
            for v in flow.iter_mut() {
                *v = if v.is_finite() { v.clamp(-FASTEST, FASTEST) } else { 0.0 };
            }
        }
        if glow.power > 0.0 {
            glow.centre = weighted / glow.power;
            glow.kelvin = kelvin / glow.power;
        }
        self.glow = glow;
        self.empty = !any;
    }
}

/// Whether a place in the world is inside a shape at `iso`.
pub fn inside(shape: &Shape, iso: &Iso, p: Vec3) -> bool {
    let local = iso.inverse_transform_point(p);
    match shape {
        Shape::Sphere { radius } => local.length_squared() < radius * radius,
        Shape::Cuboid { half } => local.abs().cmplt(*half).all(),
        Shape::Capsule { half_height, radius } => {
            let on = Vec3::new(0.0, local.y.clamp(-half_height, *half_height), 0.0);
            (local - on).length_squared() < radius * radius
        }
        Shape::HalfSpace { normal } => local.dot(*normal) < 0.0,
        Shape::Convex(hull) => hull.contains(local),
        Shape::TriMesh(_) | Shape::Field(_) => false,
    }
}

/// A field at a grid position (middles at whole numbers), nothing outside the box, with the least
/// and most of the cells it was taken from.
fn sample(field: &[f32], n: UVec3, g: Vec3) -> (f32, f32, f32) {
    let f = g.floor();
    let t = g - f;
    let c = f.as_ivec3();
    let n = n.as_ivec3();
    let inside = c.cmpge(IVec3::ZERO).all() && (c + 1).cmplt(n).all();
    let taps = if inside {
        let (sy, sz) = (n.x as usize, (n.x * n.y) as usize);
        let i = c.x as usize + sy * c.y as usize + sz * c.z as usize;
        [field[i], field[i + 1], field[i + sy], field[i + sy + 1], field[i + sz], field[i + sz + 1], field[i + sz + sy], field[i + sz + sy + 1]]
    } else {
        let tap = |dx: i32, dy: i32, dz: i32| {
            let at = c + IVec3::new(dx, dy, dz);
            if at.cmpge(IVec3::ZERO).all() && at.cmplt(n).all() { field[(at.x + n.x * (at.y + n.y * at.z)) as usize] } else { 0.0 }
        };
        [tap(0, 0, 0), tap(1, 0, 0), tap(0, 1, 0), tap(1, 1, 0), tap(0, 0, 1), tap(1, 0, 1), tap(0, 1, 1), tap(1, 1, 1)]
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = lerp(taps[0], taps[1], t.x);
    let x10 = lerp(taps[2], taps[3], t.x);
    let x01 = lerp(taps[4], taps[5], t.x);
    let x11 = lerp(taps[6], taps[7], t.x);
    let value = lerp(lerp(x00, x10, t.y), lerp(x01, x11, t.y), t.z);
    let (low, high) = taps.iter().fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(*x), h.max(*x)));
    (value, low, high)
}

/// Whether a grid position (in cells, middles at whole numbers) is among the middles of a grid of
/// `size`, so that what is there is worked out from what is in it alone.
fn inside_grid(g: Vec3, size: UVec3) -> bool {
    g.cmpge(Vec3::ZERO).all() && g.cmple(size.as_vec3() - 1.0).all()
}

/// Works out each of `out` from its number and where it is in a grid of `size`, shared among the
/// engine's workers in runs of whole layers, as a step's own systems are.
fn each_cell<T: Send>(out: &mut [T], size: UVec3, work: impl Fn(usize, UVec3) -> T + Sync) {
    let plane = (size.x * size.y) as usize;
    let layers = size.z as usize;
    if plane == 0 || out.len() != plane * layers {
        return;
    }
    let run = |first: usize, part: &mut [T]| {
        let mut i = first * plane;
        let last = first + part.len() / plane;
        let mut slots = part.iter_mut();
        for z in first as u32..last as u32 {
            for y in 0..size.y {
                for x in 0..size.x {
                    if let Some(slot) = slots.next() {
                        *slot = work(i, UVec3::new(x, y, z));
                    }
                    i += 1;
                }
            }
        }
    };
    let pool = Pool::global();
    // Not worth sharing out less than this many cells to a hand.
    let hands = (pool.workers() + 1).min(out.len() / 2048).min(layers).max(1);
    if hands <= 1 {
        run(0, out);
        return;
    }
    let per = layers.div_ceil(hands);
    let run = &run;
    let mut parts = out.chunks_mut(per * plane).enumerate();
    let Some((_, mine)) = parts.next() else { return };
    let others: Vec<Box<dyn FnOnce() + Send + '_>> = parts.map(|(k, part)| Box::new(move || run(k * per, part)) as Box<dyn FnOnce() + Send + '_>).collect();
    pool.run(others, || run(0, mine));
}
