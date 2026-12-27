//! Where grass has been gone over, which way it lies, and how it rises again: a map in squares,
//! of which there are only as many as have been trodden on lately.

use std::collections::HashMap;

use glam::{IVec2, Vec2, Vec3};

use super::maps::FURTHEST;
use crate::{ecs::Entity, noise::smoothstep};

/// How wide a cell is, in metres, and cells along each side of a square.
pub(super) const CELL: f32 = 0.125;
pub(super) const CELLS: i32 = 16;
const SQUARE: f32 = CELL * CELLS as f32;
/// Squares along a side of the map the card has, which goes round on itself: 64 m.
pub(super) const SQUARES: i32 = 32;
/// Each square rises once in this many frames, by as much as in all of them.
const TURNS: u32 = 6;

struct Square {
    /// For each cell the way the grass lies, and as long as it is flat: 1 is all the way.
    lies: Box<[Vec2; (CELLS * CELLS) as usize]>,
    /// It is not on the card as it is here.
    changed: bool,
    /// How long since it last rose.
    waited: f32,
}

/// Grass that is pressed down, in the whole of the world. A resource; whatever a game has that
/// feet and wheels are not may press it too.
#[derive(Default)]
pub struct Trodden {
    squares: HashMap<IVec2, Square>,
    turn: u32,
    /// Where each foot, wheel and body was a frame ago.
    pub(super) last: HashMap<(Entity, u32), Vec3>,
}

/// What the card has in each place of its map. It is kept with the map itself, as that outlasts
/// what is trodden.
#[derive(Default)]
pub(super) struct Shown(Vec<Option<IVec2>>);

impl Trodden {
    /// Presses the grass down round a place, X and Z, flat in the middle and less toward `wide`
    /// metres from it. It lies outward, and the way `along` points as far as that has any
    /// length (up to 1). `hard` is how flat, 0 to 1.
    pub fn press(&mut self, place: Vec2, wide: f32, along: Vec2, hard: f32) {
        if !(place.is_finite() && along.is_finite() && wide > 0.0 && hard > 0.0) {
            return;
        }
        let wide = wide.min(8.0);
        let low = ((place - wide) / CELL).floor().as_ivec2();
        let high = ((place + wide) / CELL).ceil().as_ivec2();
        for z in low.y..=high.y {
            for x in low.x..=high.x {
                let cell = IVec2::new(x, z);
                let from = (cell.as_vec2() + 0.5) * CELL - place;
                let flat = hard.min(1.0) * smoothstep(wide, wide * 0.55, from.length());
                if flat <= 0.02 {
                    continue;
                }
                let (at, within) = (cell.div_euclid(IVec2::splat(CELLS)), cell.rem_euclid(IVec2::splat(CELLS)));
                let square = self.squares.entry(at).or_insert_with(|| Square { lies: Box::new([Vec2::ZERO; (CELLS * CELLS) as usize]), changed: true, waited: 0.0 });
                let lies = &mut square.lies[(within.y * CELLS + within.x) as usize];
                // What is flatter already is not raised by a lighter step.
                if lies.length() <= flat {
                    // One who stands still keeps down what lies already, as it lies.
                    let keeps = along == Vec2::ZERO && lies.length() > 0.3;
                    let way = if keeps { *lies } else { along * 1.6 + from / wide };
                    *lies = way.normalize_or(Vec2::X) * flat;
                    square.changed = true;
                }
            }
        }
    }

    /// The same all the way from one place to another, as by a wheel, for some kilometres at the
    /// most.
    pub fn press_along(&mut self, from: Vec2, to: Vec2, wide: f32, hard: f32) {
        let way = to - from;
        let steps = (way.length() / (wide * 0.5).max(CELL)).ceil().clamp(1.0, 65_536.0);
        for n in 1..=steps as u32 {
            self.press(from + way * (n as f32 / steps), wide, way.normalize_or_zero(), hard);
        }
    }

    /// How flat it is at a place, and which way it lies.
    pub fn at(&self, place: Vec2) -> Vec2 {
        let cell = (place / CELL).floor().as_ivec2();
        let within = cell.rem_euclid(IVec2::splat(CELLS));
        self.squares.get(&cell.div_euclid(IVec2::splat(CELLS))).map_or(Vec2::ZERO, |square| square.lies[(within.y * CELLS + within.x) as usize])
    }

    pub fn is_empty(&self) -> bool {
        self.squares.is_empty()
    }

    /// Time goes by: what is flat has risen after as many seconds as `rises` says it takes between
    /// two corners, and what is less so sooner.
    pub(super) fn rise(&mut self, seconds: f32, rises: impl Fn(Vec2, Vec2) -> f32) {
        self.turn = self.turn.wrapping_add(1);
        let turn = self.turn;
        self.squares.retain(|at, square| {
            square.waited += seconds;
            let its_turn = (at.x as u32).wrapping_add((at.y as u32).wrapping_mul(5)).wrapping_add(turn).is_multiple_of(TURNS);
            if square.waited <= 0.0 || !its_turn {
                return true;
            }
            let low = at.as_vec2() * SQUARE;
            let less = std::mem::take(&mut square.waited) / rises(low, low + SQUARE).max(0.01);
            let mut any = false;
            for lies in square.lies.iter_mut() {
                let flat = lies.length();
                *lies = if flat > less { *lies * ((flat - less) / flat) } else { Vec2::ZERO };
                any |= flat > less;
            }
            square.changed = true;
            any
        });
    }

    /// Brings the card's map up to date round a place: `send` is given where in it a square goes,
    /// in cells, and what is in it, two numbers to a cell.
    pub(super) fn show(&mut self, round: Vec2, card: &mut Shown, mut send: impl FnMut(IVec2, &[[i8; 2]])) {
        card.0.resize((SQUARES * SQUARES) as usize, None);
        let first = Self::first(round);
        for z in first.y..first.y + SQUARES {
            for x in first.x..first.x + SQUARES {
                let at = IVec2::new(x, z);
                let slot = at.rem_euclid(IVec2::splat(SQUARES));
                let shown = &mut card.0[(slot.y * SQUARES + slot.x) as usize];
                let square = self.squares.get_mut(&at);
                if square.is_none() && shown.is_none() || square.as_ref().is_some_and(|square| !square.changed && *shown == Some(at)) {
                    continue;
                }
                let cells = match square {
                    Some(square) => {
                        square.changed = false;
                        *shown = Some(at);
                        square.lies.iter().map(|lies| (*lies * 127.0).round().as_i8vec2().to_array()).collect()
                    }
                    None => {
                        *shown = None;
                        vec![[0; 2]; (CELLS * CELLS) as usize]
                    }
                };
                send(slot * CELLS, &cells);
            }
        }
    }

    /// The square that a place is nearest to the corner of.
    fn middle(round: Vec2) -> Vec2 {
        (round.clamp(Vec2::splat(-FURTHEST), Vec2::splat(FURTHEST)) / SQUARE).round()
    }

    /// The lowest square of the card's map round a place.
    fn first(round: Vec2) -> IVec2 {
        Self::middle(round).as_ivec2() - SQUARES / 2
    }

    /// The middle of the card's map round a place, and how far from it the map goes.
    pub(super) fn covers(round: Vec2) -> (Vec2, f32) {
        (Self::middle(round) * SQUARE, SQUARE * (SQUARES / 2) as f32)
    }
}
