//! How grass grows from place to place: the styles there are, and what a game writes to add its
//! own.

use std::{collections::BTreeMap, sync::Arc};

use glam::Vec2;

use crate::{
    ground::Here,
    noise::{fractal2, lerp, nearest2, smoothstep},
};

/// How grass grows at one place. All of it is from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Growth {
    /// How much of the ground it covers.
    pub thick: f32,
    /// How much of it is straw.
    pub dry: f32,
    /// How tall it is, against [`Grass::tall`](super::Grass::tall).
    pub tall: f32,
    /// How bright its green is: half is as the colours are set.
    pub lush: f32,
}

impl Default for Growth {
    fn default() -> Self {
        Self { thick: 1.0, dry: 0.2, tall: 0.7, lush: 0.5 }
    }
}

impl Growth {
    /// With nothing in it past reason.
    pub(super) fn sound(self) -> Self {
        let within = |n: f32| if n.is_finite() { n.clamp(0.0, 1.0) } else { 0.0 };
        Self { thick: within(self.thick), dry: within(self.dry), tall: within(self.tall), lush: within(self.lush) }
    }
}

/// A way for grass to grow. A game's own is added with [`App::add_grass`](crate::app::App::add_grass);
/// a closure is one.
///
/// It is asked about places in the world, X and Z, and what the ground is there: `here.grass` is
/// how thick it would grow for the ground's part, with the edge of its patch and the slope taken
/// into it, and what comes back is what is drawn. It is asked from many threads at once, and must
/// say the same of the same place every time.
pub trait GrassStyle: Send + Sync + 'static {
    fn growth(&self, place: Vec2, here: &Here) -> Growth;
}

impl<F: Fn(Vec2, &Here) -> Growth + Send + Sync + 'static> GrassStyle for F {
    fn growth(&self, place: Vec2, here: &Here) -> Growth {
        self(place, here)
    }
}

/// How drifts of longer and shorter grass lie, and how its green goes from bright to dull.
fn drift(p: Vec2) -> f32 {
    fractal2(p / 14.0, 0, 3, 0.5, 5) * 0.5 + 0.5
}

fn lush(p: Vec2) -> f32 {
    0.5 + 0.5 * (fractal2(p / 9.0, 0, 2, 0.5, 6) * 0.9 + fractal2(p / 2.0, 0, 2, 0.5, 8) * 0.5)
}

/// Where the ground has less of it, it is shorter too and more of it is dry.
fn thinned(growth: Growth, here: &Here) -> Growth {
    let holds = smoothstep(0.0, 0.8, here.grass);
    Growth { thick: growth.thick * here.grass, tall: growth.tall * lerp(0.45, 1.0, holds), dry: growth.dry + (1.0 - holds) * 0.25, ..growth }
}

/// Never cut, in drifts of longer and shorter.
fn meadow(p: Vec2, here: &Here) -> Growth {
    let drift = drift(p);
    thinned(Growth { thick: 0.97, dry: 0.1 + drift * 0.25, tall: 0.35 + drift * 0.65, lush: lush(p) }, here)
}

/// Mown.
fn lawn(p: Vec2, here: &Here) -> Growth {
    let worn = smoothstep(0.35, 0.75, fractal2(p / 5.0, 0, 3, 0.5, 9));
    thinned(Growth { thick: 1.0 - worn * 0.35, dry: 0.04 + worn * 0.25, tall: 0.05, lush: 0.35 + lush(p) * 0.4 }, here)
}

/// Tussocks with bare ground between, as on a moor or a steppe.
fn tussocks(p: Vec2, here: &Here) -> Growth {
    let at = p / 1.3;
    let tussock = smoothstep(0.62, 0.2, nearest2(at, 27).0.distance(at));
    thinned(Growth { thick: 0.12 + tussock * 0.88, dry: 0.35 + drift(p) * 0.4, tall: 0.15 + tussock * 0.85, lush: lush(p) }, here)
}

/// Every style there is, by name. A resource.
#[derive(Clone)]
pub struct GrassStyles(pub(super) BTreeMap<String, Arc<dyn GrassStyle>>);

impl Default for GrassStyles {
    fn default() -> Self {
        let all: [(&str, Arc<dyn GrassStyle>); 3] = [("meadow", Arc::new(meadow)), ("lawn", Arc::new(lawn)), ("tussocks", Arc::new(tussocks))];
        Self(all.into_iter().map(|(name, style)| (name.to_owned(), style)).collect())
    }
}

impl GrassStyles {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub(super) fn get(&self, name: &str) -> Option<Arc<dyn GrassStyle>> {
        self.0.iter().find(|(own, _)| own.eq_ignore_ascii_case(name.trim())).map(|(_, style)| style.clone())
    }
}
