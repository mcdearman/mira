//! One stretch of land as its settings have it: how high it is and what it is, for every place,
//! solid and drawn alike.

use std::sync::Arc;

use glam::{IVec2, Vec2, Vec3};

use super::{
    pieces::{mesh, Cut, Paint, Piece},
    shapes::{Cover, LandShape, Lie, Usual},
};
use crate::{
    ground::{Ground, GroundKind},
    noise::smoothstep,
    physics::{field::within_reach, Field},
    render::Mesh,
};

/// Land's shape with everything there is to know of it. Shared with the threads that cut it.
pub(super) struct Country {
    pub shape: Arc<dyn LandShape>,
    pub lie: Lie,
    pub usual: Usual,
    /// Level out to the first of these from the middle, and as the shape has it from the second.
    pub clearing: (f32, f32),
    /// What it is made of, by name: level, steep, and the third.
    pub made_of: [String; 3],
    /// How far it is made.
    pub far: f32,
}

impl Country {
    /// How much of its own height the land has at a place: none where one put it down.
    fn grown(&self, place: Vec2) -> f32 {
        let (level, full) = self.clearing;
        if full <= 0.0 { 1.0 } else { smoothstep(level, full, place.length()) }
    }

    pub fn height(&self, place: Vec2) -> f32 {
        let grown = self.grown(place);
        if grown <= 0.0 { 0.0 } else { self.shape.height(place, &self.lie) * grown }
    }

    pub fn cover(&self, place: Vec3, up: Vec3) -> Cover {
        let cover = self.shape.cover(place, up, &self.lie);
        let within = |part: f32| if part.is_finite() { part.clamp(0.0, 1.0) } else { 0.0 };
        Cover { steep: within(cover.steep), third: within(cover.third) }
    }

    /// What it is at a place, and how thick grass would grow.
    pub fn kind(&self, place: Vec3, up: Vec3) -> (GroundKind, f32) {
        let cover = self.cover(place, up);
        let kinds = [0, 1, 2].map(|n| GroundKind::of_surface(&self.made_of[n]));
        let shows = [(1.0 - cover.steep) * (1.0 - cover.third), cover.steep * (1.0 - cover.third), cover.third];
        let most = (0..3).max_by(|a, b| shows[*a].total_cmp(&shows[*b])).unwrap_or(0);
        let grass = (0..3).filter(|n| kinds[*n] == GroundKind::Grass).map(|n| shows[n]).sum::<f32>();
        (kinds[most], grass.clamp(0.0, 1.0))
    }

    /// One piece of it to draw. The finest take their heights from the ground that is stood on,
    /// and leave them there for whoever comes that way.
    pub fn piece(&self, piece: Piece, cut: &Cut, field: &Field) -> Mesh {
        let step = piece.step(cut);
        let height = |place: Vec2| if piece.level == 0 { field.corner((place / step).round().as_ivec2()) } else { self.height(place) };
        // How open each place is to the sky, found for every fourth corner and shared out between:
        // a hollow is lower than what is round it.
        const EVERY: i32 = 4;
        let side = cut.squares / EVERY + 1;
        let open: Vec<f32> = (0..side * side)
            .map(|n| {
                let place = (piece.at * cut.squares + IVec2::new(n % side, n / side) * EVERY).as_vec2() * step;
                let own = self.height(place);
                let shut = |away: f32| {
                    let round = [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y].iter().map(|way| self.height(place + *way * away)).sum::<f32>() / 4.0;
                    ((round - own) / away).max(-0.12)
                };
                (1.0 - (shut(14.0) * 0.9 + shut(55.0) * 1.1)).clamp(0.5, 1.0)
            })
            .collect();
        let corner = piece.corner(cut);
        let openness = |place: Vec2| {
            let at = ((place - corner) / (step * EVERY as f32)).clamp(Vec2::ZERO, Vec2::splat((side - 1) as f32));
            let low = at.floor().min(Vec2::splat((side - 2) as f32));
            let part = at - low;
            let of = |x: i32, z: i32| open[((low.y as i32 + z) * side + low.x as i32 + x) as usize];
            let along = |z: i32| of(0, z) + (of(1, z) - of(0, z)) * part.x;
            along(0) + (along(1) - along(0)) * part.y
        };
        // A coarse piece is lit and covered by how the ground lies close about each corner, as the
        // finer ones are, so that going from one to the other changes its outline and not its look.
        let beside = (step * 0.5).min(cut.step * 2.0);
        let paint = |at: Vec3, up: Vec3| {
            let place = Vec2::new(at.x, at.z);
            let up = if piece.level < 2 {
                up
            } else {
                Vec3::new(at.y - self.height(place + Vec2::X * beside), beside, at.y - self.height(place + Vec2::Y * beside)).normalize_or(up)
            };
            let cover = self.cover(at, up);
            Paint { up, color: [cover.steep, cover.third, openness(place)], uv: [self.far, if self.usual.bedded { 1.0 } else { 0.0 }] }
        };
        mesh(piece, cut, &height, &paint)
    }
}

/// Land where it was put: what is asked what the ground is.
pub(super) struct Stood {
    pub country: Arc<Country>,
    pub field: Arc<Field>,
    pub at: Vec3,
}

impl Stood {
    fn own(&self, place: Vec2) -> Vec2 {
        within_reach(place - Vec2::new(self.at.x, self.at.z))
    }
}

impl Ground for Stood {
    fn height(&self, place: Vec2) -> Option<f32> {
        place.is_finite().then(|| self.field.at(self.own(place)).0 + self.at.y)
    }

    fn normal(&self, place: Vec2) -> Vec3 {
        self.field.at(self.own(place)).1
    }

    fn water(&self, _: Vec2) -> Option<f32> {
        self.country.shape.water(&self.country.lie).map(|level| level + self.at.y)
    }

    fn kind(&self, place: Vec2) -> (GroundKind, f32) {
        let own = self.own(place);
        let (high, up) = self.field.at(own);
        self.country.kind(Vec3::new(own.x, high, own.y), up)
    }
}
