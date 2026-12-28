//! The map of heights and of how grass grows round one who looks, in square tiles made as they
//! go. The map is as large as they can see grass, and goes round on itself: a tile takes the
//! place of the one that is left behind on the other side, so nothing in it is ever moved.

use std::{collections::HashSet, sync::Arc, time::Instant};

use glam::{IVec2, Vec2};

use super::{
    blade::PATCH,
    soil::{Soil, STEP},
};
use crate::tasks::{Mailbox, TaskPool};

/// Samples along a side of a tile, and how wide that is, in metres.
pub(super) const SAMPLES: i32 = 32;
pub(super) const TILE: f32 = SAMPLES as f32 * STEP;
/// Patches along a side of a tile.
const PATCHES: i32 = (TILE / PATCH) as i32;
/// Tiles are made this much further out than grass is seen, so that they are there first.
const AHEAD: f32 = PATCH + 10.0;
/// One who looks from further off than this, in metres, sees what is there: past it the numbers
/// that squares are counted by would run out.
pub(super) const FURTHEST: f32 = 1e8;
/// How many are made at once.
const MAKING: usize = 12;
/// How long grass takes to come up where a tile is late, in seconds.
const RISES: f32 = 0.8;

/// What there is in one patch: how high its ground goes, or that nothing grows in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub low: f32,
    pub high: f32,
    pub grows: bool,
}

/// One tile of the map.
pub(super) struct Tile {
    pub at: IVec2,
    /// Which soil it was made of.
    pub soil: u64,
    pub heights: Vec<f32>,
    /// How thick it grows at each sample, how dry, how tall and how lush.
    pub cover: Vec<[u8; 4]>,
    spans: [Span; (PATCHES * PATCHES) as usize],
    /// When it came to where there was none and one could already see it.
    came: Option<Instant>,
    /// Whether the card has it.
    pub sent: bool,
    /// How long it took to make, in milliseconds.
    pub millis: f32,
}

impl Tile {
    pub fn corner(at: IVec2) -> Vec2 {
        at.as_vec2() * TILE
    }

    pub fn make(soil: &Soil, at: IVec2, number: u64) -> Self {
        let corner = Self::corner(at);
        if !soil.may_grow(corner, corner + TILE) {
            return Self::bare(at, number, soil.at.y);
        }
        let since = Instant::now();
        let count = (SAMPLES * SAMPLES) as usize;
        let (mut heights, mut cover) = (Vec::with_capacity(count), Vec::with_capacity(count));
        for n in 0..count as i32 {
            // Counted from the middle of the world, so that a place is the same number always.
            let spot = soil.at((at * SAMPLES + IVec2::new(n % SAMPLES, n / SAMPLES)).as_vec2() * STEP);
            let growth = spot.growth;
            heights.push(spot.height);
            cover.push([growth.thick, growth.dry, growth.tall, growth.lush].map(|part| (part * 255.0 + 0.5) as u8));
        }
        let each = SAMPLES / PATCHES;
        let spans = std::array::from_fn(|n| {
            let first = IVec2::new(n as i32 % PATCHES, n as i32 / PATCHES) * each;
            let mut span = Span { low: f32::MAX, high: f32::MIN, grows: false };
            for z in first.y..(first.y + each + 1).min(SAMPLES) {
                for x in first.x..(first.x + each + 1).min(SAMPLES) {
                    let sample = (z * SAMPLES + x) as usize;
                    if cover[sample][0] > 0 {
                        span = Span { low: span.low.min(heights[sample]), high: span.high.max(heights[sample]), grows: true };
                    }
                }
            }
            span
        });
        Self { at, soil: number, heights, cover, spans, came: None, sent: false, millis: since.elapsed().as_secs_f32() * 1000.0 }
    }

    /// One in which nothing grows.
    fn bare(at: IVec2, number: u64, level: f32) -> Self {
        let count = (SAMPLES * SAMPLES) as usize;
        let spans = [Span { low: level, high: level, grows: false }; (PATCHES * PATCHES) as usize];
        Self { at, soil: number, heights: vec![level; count], cover: vec![[0; 4]; count], spans, came: None, sent: false, millis: 0.0 }
    }

    /// Patches of it in which something grows.
    pub fn grown(&self) -> impl Iterator<Item = (Vec2, Span)> + '_ {
        let corner = Self::corner(self.at);
        self.spans.iter().enumerate().filter(|(_, span)| span.grows).map(move |(n, span)| (corner + Vec2::new((n as i32 % PATCHES) as f32, (n as i32 / PATCHES) as f32) * PATCH, *span))
    }

    /// How far it has come up: 1 but for a moment after it came late.
    pub fn risen(&self) -> f32 {
        self.came.map_or(1.0, |since| (since.elapsed().as_secs_f32() / RISES).min(1.0))
    }
}

/// The map round one who looks.
pub(super) struct Ring {
    /// Tiles along each side of the map.
    pub side: i32,
    /// Grass is seen this far off.
    far: f32,
    slots: Vec<Option<Tile>>,
    making: HashSet<IVec2>,
    made: Mailbox<Tile>,
    ready: bool,
    /// Where whoever looks was last, when, and how fast they go.
    last: Option<(Vec2, Instant, Vec2)>,
    /// How many were made, and how long that took in all.
    pub took: (u32, f32),
}

/// How far a place is from the nearest of a tile.
fn away(at: IVec2, from: Vec2) -> f32 {
    let low = Tile::corner(at);
    from.distance(from.clamp(low, low + TILE))
}

impl Ring {
    pub fn new(far: f32) -> Self {
        let side = (2.0 * (far + AHEAD) / TILE).ceil() as i32 + 1;
        Self { side, far, slots: (0..side * side).map(|_| None).collect(), making: HashSet::new(), made: Mailbox::default(), ready: false, last: None, took: (0, 0.0) }
    }

    /// How many tiles are being made.
    #[cfg(test)]
    pub fn making(&self) -> usize {
        self.making.len()
    }

    /// For another who looks: what the card has of it is not in their map.
    pub fn handed_on(mut self) -> Self {
        self.tiles_mut().for_each(|tile| tile.sent = false);
        self
    }

    /// Makes it one for grass seen this far, with what there is of it already.
    pub fn reach(&mut self, far: f32) {
        if self.far == far {
            return;
        }
        let new = Self::new(far);
        let had = std::mem::replace(&mut self.slots, new.slots);
        (self.side, self.far) = (new.side, new.far);
        // Of two that would lie in one place the nearer is kept, as when one is made.
        let eye = self.last.map_or(Vec2::ZERO, |(eye, ..)| eye);
        for tile in had.into_iter().flatten() {
            let n = self.number(tile.at);
            if self.slots[n].as_ref().is_none_or(|other| away(tile.at, eye) < away(other.at, eye)) {
                self.slots[n] = Some(tile);
            }
        }
    }

    /// Whether all that is wanted has been there, as the ground is now, and all that is seen still
    /// is.
    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn len(&self) -> usize {
        self.tiles().count()
    }

    /// The place in the map of a tile, along X and Z.
    pub fn slot(&self, at: IVec2) -> IVec2 {
        at.rem_euclid(IVec2::splat(self.side))
    }

    fn number(&self, at: IVec2) -> usize {
        let slot = self.slot(at);
        (slot.y * self.side + slot.x) as usize
    }

    pub fn get(&self, at: IVec2) -> Option<&Tile> {
        self.slots[self.number(at)].as_ref().filter(|tile| tile.at == at)
    }

    pub fn tiles(&self) -> impl Iterator<Item = &Tile> {
        self.slots.iter().flatten()
    }

    pub fn tiles_mut(&mut self) -> impl Iterator<Item = &mut Tile> {
        self.slots.iter_mut().flatten()
    }

    /// Whether all is there that the blades of a patch stand on, some of which are rooted a hand's
    /// breadth out of it, given its lowest corner.
    pub fn holds(&self, corner: Vec2) -> bool {
        let there = |x: f32, z: f32| self.get((Vec2::new(x, z) / TILE).floor().as_ivec2()).is_some();
        let (low, high) = (corner - STEP, corner + PATCH + STEP);
        there(low.x, low.y) && there(high.x, low.y) && there(low.x, high.y) && there(high.x, high.y)
    }

    /// The ground has changed: tiles that `touched` says have are to be made again, and stay
    /// until they are. The rest are as good for the new soil as they were for the old.
    pub fn renew(&mut self, number: u64, touched: impl Fn(Vec2, Vec2) -> bool) {
        for tile in self.slots.iter_mut().flatten() {
            let corner = Tile::corner(tile.at);
            if tile.soil + 1 == number && !touched(corner, corner + TILE) {
                tile.soil = number;
            }
        }
        self.ready = false;
    }

    /// One frame's round: takes in what is made, and has the nearest that is missing made.
    pub fn round(&mut self, eye: Vec2, soil: &Arc<Soil>, number: u64) {
        while let Ok(tile) = self.made.try_recv() {
            self.take(eye, tile);
        }
        let eye = eye.clamp(Vec2::splat(-FURTHEST), Vec2::splat(FURTHEST));
        // What is ahead of one who is fast comes before what is beside them.
        let ahead = eye + self.going(eye) * 0.8;
        let low = ((eye - self.far - AHEAD) / TILE).floor().as_ivec2();
        let high = ((eye + self.far + AHEAD) / TILE).floor().as_ivec2();
        let mut wants: Vec<(f32, IVec2)> = (low.y..=high.y)
            .flat_map(|z| (low.x..=high.x).map(move |x| IVec2::new(x, z)))
            .map(|at| (away(at, eye), at))
            .filter(|(near, at)| *near < self.far + AHEAD && self.get(*at).is_none_or(|tile| tile.soil != number))
            // One that is not there comes before one that is only old.
            .map(|(_, at)| (if self.get(at).is_some() { self.far * 2.0 } else { 0.0 } + away(at, ahead), at))
            .collect();
        let missing = wants.iter().any(|(_, at)| self.get(*at).is_none() && away(*at, eye) < self.far);
        self.ready = !missing && (self.ready || wants.is_empty());
        wants.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, at) in wants {
            if self.making.len() >= MAKING {
                break;
            }
            if !self.making.insert(at) {
                continue;
            }
            let soil = soil.clone();
            TaskPool.spawn(&self.made.sender, move || {
                // A game's own ground or style may be wrong. It is said, and nothing grows there.
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Tile::make(&soil, at, number))).unwrap_or_else(|_| {
                    log::error!("nothing grows at {}: what says how it grows there failed", Tile::corner(at));
                    Tile::bare(at, number, soil.at.y)
                })
            });
        }
    }

    /// How fast whoever looks goes, evened out. Put somewhere else, they did not go there.
    fn going(&mut self, eye: Vec2) -> Vec2 {
        let now = Instant::now();
        let (from, when, speed) = self.last.unwrap_or((eye, now, Vec2::ZERO));
        let since = now.duration_since(when).as_secs_f32();
        let speed = if since < 1e-4 { speed } else { speed.lerp((eye - from) / since, (since * 6.0).min(1.0)) };
        let speed = if speed.length() < 200.0 { speed } else { Vec2::ZERO };
        self.last = Some((eye, now, speed));
        speed
    }

    fn take(&mut self, eye: Vec2, mut tile: Tile) {
        self.making.remove(&tile.at);
        self.took = (self.took.0 + 1, self.took.1 + tile.millis);
        let away = |at: IVec2| away(at, eye);
        // One who has gone on wants what is there now in its place more.
        let (n, near) = (self.number(tile.at), away(tile.at));
        if near >= self.far + AHEAD || self.slots[n].as_ref().is_some_and(|had| had.at != tile.at && away(had.at) < near) {
            return;
        }
        let new = self.get(tile.at).is_none();
        tile.came = (new && near < self.far * 0.9).then(Instant::now);
        self.slots[n] = Some(tile);
    }
}
