//! What the ground is at a place: the one question that whatever stands on it, drives over it or
//! grows from it asks, however the ground is made.
//!
//! Ground that is worked out answers by [`Ground`]: [`mira.Land`](crate::land::Land) does, and a
//! game's own may, by putting it among [`Grounds`]. [`at`] asks those, and where none of them
//! has anything to say it asks the physics by a ray straight down, so that it works on any level.
//!
//! ```ignore
//! let Some(here) = mira::ground::at(world, Vec2::new(x, z)) else { return };
//! let grass = here.grass * here.normal.y;
//! ```
//!
//! All of it is in the scene's own metres, up being +Y.

use std::sync::Arc;

use glam::{Vec2, Vec3};

use crate::{
    ecs::World,
    physics::{vehicle::Footing, PhysicsWorld},
};

/// What ground is made of, as far as standing on it goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GroundKind {
    Grass,
    Soil,
    Sand,
    Rock,
    Snow,
    Ice,
    /// Something built, or nothing that is known.
    #[default]
    Floor,
}

impl GroundKind {
    /// The kind a made surface is, by its name ([`MadeOf`](crate::render::surfaces::MadeOf)). A
    /// game's own surface is of no kind that is known here.
    pub fn of_surface(name: &str) -> Self {
        match name {
            "grass" | "meadow" => Self::Grass,
            "soil" | "scree" | "red_scree" => Self::Soil,
            "sand" | "red_sand" | "dune_sand" | "salt" => Self::Sand,
            "rock" | "limestone" | "sandstone" | "basalt" | "travertine" => Self::Rock,
            "snow" => Self::Snow,
            "ice" => Self::Ice,
            _ => Self::Floor,
        }
    }

    /// How it is to drive on.
    pub fn footing(self) -> Footing {
        match self {
            Self::Grass => Footing::grass(),
            Self::Soil => Footing::gravel(),
            Self::Sand => Footing::sand(),
            Self::Rock => Footing { grip: 0.84, sliding: 0.7, slip: 0.13, drag: 0.02 },
            Self::Snow => Footing { grip: 0.32, sliding: 0.26, slip: 0.22, drag: 0.07 },
            Self::Ice => Footing::ice(),
            Self::Floor => Footing::road(),
        }
    }
}

/// The ground at a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Here {
    /// How high it is, and which way it faces.
    pub height: f32,
    pub normal: Vec3,
    /// How high water stands there, if any is above the ground.
    pub water: Option<f32>,
    pub kind: GroundKind,
    /// How thick grass would grow, 0 to 1.
    pub grass: f32,
}

/// Ground that is worked out and can be asked. Where it has none, it says none, and the next is
/// asked. It is asked from any thread, and often: a field of grass asks for every blade.
pub trait Ground: Send + Sync {
    /// How high it is at a place, X and Z, or none where there is none of it.
    fn height(&self, place: Vec2) -> Option<f32>;

    /// Which way it faces there. As it comes it is found from the heights a hand's breadth away.
    fn normal(&self, place: Vec2) -> Vec3 {
        const BESIDE: f32 = 0.2;
        let high = |x: f32, z: f32| self.height(place + Vec2::new(x, z)).or_else(|| self.height(place)).unwrap_or(0.0);
        Vec3::new(high(-BESIDE, 0.0) - high(BESIDE, 0.0), 2.0 * BESIDE, high(0.0, -BESIDE) - high(0.0, BESIDE)).normalize_or(Vec3::Y)
    }

    /// The level that water stands at there, whether or not the ground is under it.
    fn water(&self, place: Vec2) -> Option<f32> {
        let _ = place;
        None
    }

    /// What it is there, and how thick grass would grow, 0 to 1.
    fn kind(&self, place: Vec2) -> (GroundKind, f32) {
        let _ = place;
        (GroundKind::Floor, 0.0)
    }

    /// Whether it only lies on other ground, as the bank of a pond does, and is no ground to go by
    /// where it is not.
    fn lies_on_others(&self) -> bool {
        false
    }

    /// All of it together, which a ground may be able to find quicker than one thing at a time.
    fn here(&self, place: Vec2) -> Option<Here> {
        let height = self.height(place)?;
        let (kind, grass) = self.kind(place);
        let water = self.water(place).filter(|level| *level > height);
        Some(Here { height, normal: self.normal(place), water, kind, grass: if water.is_some() { 0.0 } else { grass } })
    }
}

/// The grounds that can be asked, each by a name of its own. A resource; a game puts its own in,
/// and takes it out again when it is gone.
#[derive(Clone, Default)]
pub struct Grounds(Vec<(String, Arc<dyn Ground>)>);

impl Grounds {
    /// Adds one, or puts it in place of the one of that name.
    pub fn put(&mut self, name: impl Into<String>, ground: Arc<dyn Ground>) {
        let name = name.into();
        match self.0.iter_mut().find(|(had, _)| *had == name) {
            Some((_, had)) => *had = ground,
            None => self.0.push((name, ground)),
        }
    }

    pub fn take(&mut self, name: &str) -> Option<Arc<dyn Ground>> {
        let at = self.0.iter().position(|(had, _)| had == name)?;
        Some(self.0.remove(at).1)
    }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn Ground>> {
        self.0.iter().find(|(had, _)| had == name).map(|(_, ground)| ground)
    }

    /// Whether these are the very same grounds as others.
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|((name, ground), (known, had))| name == known && Arc::ptr_eq(ground, had))
    }

    /// These without any that only lies on others.
    pub(crate) fn bare(&self) -> Self {
        Self(self.0.iter().filter(|(_, ground)| !ground.lies_on_others()).cloned().collect())
    }

    /// The highest there is at a place, of those that have any there. A lake's bed is as high as the
    /// ground it lies on, and of the two it is the one that knows of the water.
    pub fn at(&self, place: Vec2) -> Option<Here> {
        let water = |here: &Here| here.water.unwrap_or(f32::NEG_INFINITY);
        self.0.iter().filter_map(|(_, ground)| ground.here(place)).max_by(|a, b| a.height.total_cmp(&b.height).then(water(a).total_cmp(&water(b))))
    }

    /// How high the highest of them is at a place, which is quicker to find than all of it.
    pub fn height(&self, place: Vec2) -> Option<f32> {
        self.0.iter().filter_map(|(_, ground)| ground.height(place)).max_by(f32::total_cmp)
    }

    /// Where one who looks from a place along a way first sees any of it, no further off than
    /// `most`. It is looked for in strides, longer the further off, so a ridge that is hardly in the
    /// way may be looked over.
    pub fn seen(&self, from: Vec3, along: Vec3, most: f32) -> Option<Vec3> {
        let along = along.try_normalize().filter(|_| from.is_finite() && !self.0.is_empty())?;
        let under = |far: f32| {
            let at = from + along * far;
            self.height(Vec2::new(at.x, at.z)).is_some_and(|high| high >= at.y)
        };
        let (mut near, mut far) = (0.0, 0.0);
        while !under(far) {
            if far >= most {
                return None;
            }
            near = far;
            far = (far + 0.4 + far * 0.01).min(most);
        }
        for _ in 0..16 {
            let middle = (near + far) * 0.5;
            if under(middle) { far = middle } else { near = middle }
        }
        let at = from + along * far;
        Some(at.with_y(self.height(Vec2::new(at.x, at.z))?))
    }
}

/// How far up the ray that looks for ground begins, and how far down it goes.
const SKY: f32 = 5_000.0;

/// The ground at a place, X and Z: of those that are worked out, and where there is none of
/// those, whatever solid thing that stays where it is a ray from the sky meets first (as the
/// physics had it at its last step).
///
/// Kept to hand to many threads or to ask thousands of times, [`Grounds`] alone is quicker.
pub fn at(world: &World, place: Vec2) -> Option<Here> {
    if !place.is_finite() {
        return None;
    }
    if let Some(here) = world.get_resource::<Grounds>().and_then(|grounds| grounds.at(place)) {
        return Some(here);
    }
    let hit = world.get_resource::<PhysicsWorld>()?.raycast_where(Vec3::new(place.x, SKY, place.y), Vec3::NEG_Y, SKY * 2.0, |_, moves| !moves)?;
    Some(Here { height: hit.point.y, normal: hit.normal, water: None, kind: GroundKind::Floor, grass: 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::App,
        physics::{Collider, PhysicsPlugin, RigidBody},
        time::{Time, TimePlugin},
        transform::{Transform, TransformPlugin},
    };

    /// A dish of ground forty metres across with a pool in it.
    struct Dish;

    impl Ground for Dish {
        fn height(&self, place: Vec2) -> Option<f32> {
            (place.length() < 20.0).then(|| place.length_squared() * 0.02 + 5.0)
        }

        fn water(&self, _: Vec2) -> Option<f32> {
            Some(6.0)
        }

        fn kind(&self, _: Vec2) -> (GroundKind, f32) {
            (GroundKind::Grass, 0.8)
        }
    }

    #[test]
    fn a_games_own_ground_is_asked_and_the_physics_where_it_has_none() {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
        app.world.spawn((Transform::from_xyz(100.0, 2.0, 0.0), Collider::cuboid(Vec3::new(5.0, 1.0, 5.0))));
        app.world.spawn((Transform::from_xyz(100.0, 9.0, 0.0), Collider::sphere(1.0), RigidBody::dynamic()));
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
        app.update();
        app.update();
        app.world.init_resource::<Grounds>();
        app.world.resource_mut::<Grounds>().put("dish", Arc::new(Dish));

        let bed = at(&app.world, Vec2::ZERO).unwrap();
        assert_eq!((bed.height, bed.water, bed.kind, bed.grass), (5.0, Some(6.0), GroundKind::Grass, 0.0), "no grass under water");
        let dry = at(&app.world, Vec2::new(10.0, 0.0)).unwrap();
        assert!((dry.height, dry.water, dry.grass) == (7.0, None, 0.8));
        assert!((dry.normal - Vec3::new(-0.4, 1.0, 0.0).normalize()).length() < 1e-3, "{}", dry.normal);

        // On the block, and not on the ball that is falling on it.
        let block = at(&app.world, Vec2::new(100.0, 0.0)).unwrap();
        assert!((block.height - 3.0).abs() < 1e-3 && block.normal == Vec3::Y && block.kind == GroundKind::Floor);
        assert_eq!(at(&app.world, Vec2::new(50.0, 0.0)), None);
        assert_eq!(at(&app.world, Vec2::new(f32::NAN, 0.0)), None);
        // One who looks down at it sees it where it is, and one who looks past it sees none.
        let grounds = app.world.resource::<Grounds>();
        let seen = grounds.seen(Vec3::new(10.0, 17.0, 0.0), Vec3::new(0.0, -2.0, 0.0), 50.0).unwrap();
        assert!((seen - Vec3::new(10.0, 7.0, 0.0)).length() < 1e-3, "{seen}");
        let side = grounds.seen(Vec3::new(-12.0, 12.5, 0.0), Vec3::new(1.0, -0.25, 0.0), 50.0).unwrap();
        assert!((side.y - (12.5 - (side.x + 12.0) * 0.25)).abs() < 1e-2 && (side.y - 5.0 - side.x * side.x * 0.02).abs() < 1e-3, "{side}");
        assert_eq!(grounds.seen(Vec3::new(0.0, 30.0, 0.0), Vec3::Y, 50.0), None);
        assert_eq!(grounds.seen(Vec3::new(0.0, 30.0, 0.0), Vec3::NEG_Y, 20.0), None, "too far off");
        assert!(app.world.resource_mut::<Grounds>().take("dish").is_some());
        assert_eq!(at(&app.world, Vec2::ZERO), None);
    }
}
