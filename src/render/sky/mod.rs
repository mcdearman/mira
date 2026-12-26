//! A sky with the time of day in it: put a [`Sky`] on an entity and the scene has air, a sun
//! that goes round, clouds, stars and a moon, and is lit by them.
//!
//! What a sky is ([`Sky`]) says nothing of how it is drawn. As it is now, pictures of it are
//! painted away from the game's own thread and shown one into the next (`pictures.rs`), from
//! air that is worked out (`air.rs`) and clouds that are drawn over it (`canvas.rs`); one worked
//! out on the graphics card could take its place beneath the same settings.
//!
//! [`SkySpec`] is a painter by itself, for a game that wants one picture of a sky of its own
//! making as its [`Environment`](super::Environment).

mod air;
mod canvas;
mod look;
mod paint;
mod pictures;
mod show;
#[cfg(test)]
mod tests;

use glam::Vec3;

use super::{Color, Gpu};
use crate::{
    app::{App, Plugin, Stage},
    ecs::{Component, Entity, World},
    feature::Feature,
    noise::smoothstep,
    reflect::Reflect,
    time::Time,
};
use look::Look;
use pictures::Moment;

pub use paint::{Clouds, Neighbour, SkySpec};
pub(crate) use show::{Heavens, Painted, SkyShow};

/// Gives the scene a sky, and the light that comes of it. As it comes it is a fine clear day
/// with some clouds, in the middle of the morning; [`Sky::evening`], [`Sky::overcast`],
/// [`Sky::night`] and [`Sky::red`] are others to start from.
///
/// There is one sky: the first is it, and where its entity is makes no difference. While it is
/// there the scene is lit by its sun and its moon, and the scene's own `DirectionalLight` and
/// [`Environment`](super::Environment) wait, as they were, until it goes.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Sky", default)]
pub struct Sky {
    /// What time it is, 0 to 24: the sun is up at 6, highest at 12, and down at 18. It goes
    /// on by itself where `day_minutes` is not nought.
    pub hour: f32,
    /// How many minutes a day and its night take together. At 0 the hour stands still.
    pub day_minutes: f32,
    /// How high the sun is at noon, in degrees: 90 is overhead, as on the equator, and 25 a
    /// winter's day far north.
    pub noon_height: f32,
    /// Which way north is, in degrees clockwise from -Z as seen from above. The sun rises on
    /// the right of someone who faces it.
    pub north: f32,
    /// Makes all of it brighter or darker, and the light it gives.
    pub brightness: f32,
    /// The sun's own colour, before the air has taken any of it.
    pub sunlight: Color,
    /// How large the sun looks: 1 is ours.
    pub sun_size: f32,
    /// How much air there is: 1 is ours, 0 none, and the sky then black with stars by day.
    pub air: f32,
    /// The colour the air is overhead at noon.
    pub air_color: Color,
    /// How much haze or dust is in the air: 0 as after rain, 1 so that the sun is lost in it.
    /// What is far off is lost in it too, unless the scene's `Fog` has settings of its own.
    pub haze: f32,
    pub haze_color: Color,
    /// How much of the sky is clouded: 0 none of it, 1 all of it, with no gap for the sun.
    pub clouds: f32,
    /// How large the clouds are, in metres across, more or less.
    pub cloud_size: f32,
    /// From thin and white at 0 to thick and grey beneath at 1.
    pub cloud_thickness: f32,
    /// How far they are drawn out along the wind, 0 to 1.
    pub cloud_streaks: f32,
    /// How much there is of a thin layer high over them, 0 to 1.
    pub high_clouds: f32,
    /// How fast the wind carries the clouds, in metres a second.
    pub wind: f32,
    /// Which way it blows, in degrees clockwise from north: 90 is toward the east.
    pub wind_toward: f32,
    /// Another number gives other clouds.
    pub seed: u32,
    /// How bright the stars are: 1 a clear night's, 0 none.
    pub stars: f32,
    /// How large the moon looks: 1 is ours, 0 none.
    pub moon_size: f32,
    /// Where it is in its month: 0 new, by the sun; 0.25 half full, highest at sunset; 0.5
    /// full, and up all night; 0.75 half again, up from midnight.
    pub moon_phase: f32,
    /// How bright a night it makes: 1 is one to walk about in.
    pub moonlight: f32,
    /// How well one sees in the dark: the picture is brightened as an eye gets used to little
    /// light. At 0 it is not, and dusk and night are as dark beside the day as they are.
    pub night_sight: f32,
    /// Another world in the sky, larger and nearer than a moon: there is one if it has a size.
    pub neighbour: SkyNeighbour,
    /// The colour of the land beyond what the scene has: seen in mirrors, and a little of it
    /// in the light from below.
    pub land: Color,
}

impl Component for Sky {}

/// A world to be seen in a [`Sky`], which stays where it is in it and is lit by its sun.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.SkyNeighbour", default)]
pub struct SkyNeighbour {
    /// How high above the horizon it stands, and which way, clockwise from north, in degrees.
    pub height: f32,
    pub toward: f32,
    /// How far across it looks, in degrees: our moon is half of one. At 0 there is none.
    pub size: f32,
    pub color: Color,
    /// The colour of its darker parts.
    pub dark: Color,
    /// How many bands of cloud it has; 0 for one of rock.
    pub bands: f32,
    /// How far out its rings reach, as so many times its own radius: 2.3 or so. 0 for none.
    pub rings: f32,
    /// How far they lean to one side, in degrees.
    pub tilt: f32,
}

impl Default for SkyNeighbour {
    fn default() -> Self {
        Self {
            height: 32.0,
            toward: 25.0,
            size: 0.0,
            color: Color::rgb(0.78, 0.66, 0.5),
            dark: Color::rgb(0.42, 0.27, 0.17),
            bands: 17.0,
            rings: 2.3,
            tilt: 24.0,
        }
    }
}

impl SkyNeighbour {
    /// A great banded one with rings, which takes up a good part of the sky.
    pub fn ringed() -> Self {
        Self { size: 26.0, ..Self::default() }
    }
}

impl Default for Sky {
    fn default() -> Self {
        Self {
            hour: 10.0,
            day_minutes: 0.0,
            noon_height: 58.0,
            north: 0.0,
            brightness: 1.0,
            sunlight: Color::WHITE,
            sun_size: 1.0,
            air: 1.0,
            air_color: Color::rgb(0.175, 0.41, 1.0),
            haze: 0.22,
            haze_color: Color::rgb(1.0, 0.95, 0.88),
            clouds: 0.35,
            cloud_size: 1_600.0,
            cloud_thickness: 0.6,
            cloud_streaks: 0.05,
            high_clouds: 0.3,
            wind: 6.0,
            wind_toward: 70.0,
            seed: 12,
            stars: 1.0,
            moon_size: 1.6,
            moon_phase: 0.45,
            moonlight: 1.0,
            night_sight: 1.0,
            neighbour: SkyNeighbour::default(),
            land: Color::rgb(0.12, 0.12, 0.09),
        }
    }
}

impl Sky {
    /// Not a cloud in it, and little haze.
    pub fn clear() -> Self {
        Self { clouds: 0.0, high_clouds: 0.12, haze: 0.12, ..Self::default() }
    }

    /// The sun a little above the horizon, and the clouds lit by it.
    pub fn evening() -> Self {
        Self { hour: 17.6, clouds: 0.4, high_clouds: 0.5, haze: 0.28, ..Self::default() }
    }

    /// Grey from one side to the other.
    pub fn overcast() -> Self {
        Self { clouds: 1.0, cloud_thickness: 0.8, haze: 0.3, ..Self::default() }
    }

    /// Late, with the moon up and stars between the clouds.
    pub fn night() -> Self {
        Self { hour: 22.0, clouds: 0.2, ..Self::default() }
    }

    /// Thin air full of red dust, as on Mars.
    pub fn red() -> Self {
        Self {
            sunlight: Color::rgb(0.75, 0.75, 0.75),
            sun_size: 0.66,
            air: 0.012,
            haze: 0.55,
            haze_color: Color::rgb(1.0, 0.72, 0.45),
            clouds: 0.0,
            high_clouds: 0.08,
            moon_size: 0.0,
            land: Color::rgb(0.32, 0.15, 0.07),
            ..Self::default()
        }
    }
}

/// What a sky is doing: worked out each frame, to be read. Scenes don't keep it.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.SkyState", default)]
pub struct SkyState {
    /// Toward the sun and toward the moon, whether they are up or not.
    pub sun: Vec3,
    pub moon: Vec3,
    /// How high the sun is, in degrees: less than nought once it has set.
    pub sun_height: f32,
    /// 1 by day and 0 by night, and on the way between them at dawn and dusk: what lamps and
    /// owls go by.
    pub daylight: f32,
    /// The hour, finer than the settings have it, and as they were last given it.
    #[reflect(skip)]
    clock: f64,
    #[reflect(skip)]
    given: f32,
    /// How far the wind has carried the clouds, in metres.
    #[reflect(skip)]
    carried: f64,
}

impl Component for SkyState {}

/// Which skies have been told that they are not the first.
#[derive(Default)]
struct Waiting(Vec<Entity>);

/// Every frame, once the game has had its say: the hour goes on, and the sky with it.
fn go_on(world: &mut World) {
    let skies = world.storage::<Sky>().map_or(&[][..], |all| all.entities());
    let Some(&first) = skies.first() else {
        if world.get_resource::<SkyShow>().is_some_and(|show| !show.is_empty()) {
            world.insert_resource(SkyShow::default());
        }
        return;
    };
    if skies.len() > 1 {
        let others = skies[1..].to_vec();
        let told = &mut world.resource_mut::<Waiting>().0;
        for other in others.into_iter().filter(|other| !told.contains(other)).collect::<Vec<_>>() {
            told.push(other);
            log::warn!("there is a mira.Sky already, on {first:?}: the one on {other:?} does nothing while that is there");
        }
    }
    let seconds = world.get_resource::<Time>().map_or(0.0, |time| time.delta().as_secs_f64());
    let mut state = world.get_mut::<SkyState>(first).map(std::mem::take).unwrap_or_default();
    let Some(sky) = world.get_mut::<Sky>(first) else { return };
    if sky.hour.to_bits() != state.given.to_bits() {
        // Set by somebody.
        state.clock = f64::from(if sky.hour.is_finite() { sky.hour.rem_euclid(24.0) } else { 12.0 });
        state.given = sky.hour;
    }
    if sky.day_minutes > 0.0 && sky.day_minutes.is_finite() && seconds > 0.0 {
        state.clock = (state.clock + seconds * 24.0 / (f64::from(sky.day_minutes) * 60.0).max(1.0)).rem_euclid(24.0);
        state.given = state.clock as f32;
        sky.hour = state.given;
    }
    let sky = sky.clone();
    state.carried += f64::from(look::within(sky.wind, -1e3, 1e3, 0.0)) * seconds;
    let look = Look::of(&sky);
    (state.sun, state.moon) = (look.sun(state.clock), look.moon(state.clock));
    state.sun_height = state.sun.y.clamp(-1.0, 1.0).asin().to_degrees();
    state.daylight = smoothstep(-0.1, 0.2, state.sun.y);
    let now = Moment { hour: state.clock, carried: state.carried };
    world.insert(first, state);

    let card = world.get_resource::<Gpu>().map(|gpu| gpu.device.clone());
    world.resource_mut::<SkyShow>().go_on(&sky, now, seconds, card.as_ref());
}

pub(crate) struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Sky>()
            .register_unsaved_type::<SkyState>()
            .init_resource::<SkyShow>()
            .init_resource::<Waiting>()
            .on_add::<Sky>(|world, entity| {
                world.insert(entity, SkyState::default());
            })
            .on_remove::<Sky>(|world, entity| {
                world.remove::<SkyState>(entity);
                world.resource_mut::<Waiting>().0.retain(|told| *told != entity);
            })
            .add_systems(Stage::Last, go_on)
            .add_feature(Feature::new("Sky", "Air, sun, clouds, stars and a moon from the time of day, and the light that comes of them. There is one: it takes the place of the scene's own sun while it is there.").with(Sky::default()));
    }
}
