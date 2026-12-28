//! Whether a game is 2D or 3D, as Unity asks when a project is made: one setting that the
//! camera, the look, the physics, the sprites and the editor follow. See `docs/MODES.md`.
//!
//! ```ignore
//! app.game_mode(GameMode::TwoD);
//! commands.spawn(mira::mode::camera_2d(10.0));
//! ```

use glam::Vec3;

use crate::{
    app::{App, Plugin, Stage},
    ecs::World,
    render::{Camera, PostProcess, RayTracingSettings, ViewMode},
    transform::Transform,
};

/// Whether the game is seen in depth or flat. A resource, saved with the scene; `ThreeD`
/// unless changed.
///
/// In 2D the game's plane is X to the right and Y up, looked at down -Z as Unity does, so a
/// side-on game falls with the gravity the engine has and a top-down one turns it off. What
/// is over what is z: nearer the camera is in front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, crate::reflect::Reflect)]
#[reflect(name = "mira.GameMode", default)]
pub enum GameMode {
    /// The world in depth: a camera in perspective, light, shadow and tracing.
    #[default]
    ThreeD,
    /// A flat game: an orthographic camera, each picture in its own colours, bodies kept in
    /// their plane.
    TwoD,
}

impl GameMode {
    pub const ALL: [Self; 2] = [Self::TwoD, Self::ThreeD];

    pub fn name(self) -> &'static str {
        match self {
            Self::ThreeD => "3D",
            Self::TwoD => "2D",
        }
    }

    pub fn is_2d(self) -> bool {
        self == Self::TwoD
    }

    /// The mode named "2d" or "3d" (any case, with or without the d).
    pub fn named(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().trim_end_matches('d') {
            "2" => Some(Self::TwoD),
            "3" => Some(Self::ThreeD),
            _ => None,
        }
    }
}

/// The mode whose defaults were last put in place, so that they are put in place once for
/// each change and a game's own settings after that are left alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Applied(GameMode);

/// Whether the game in this world is 2D.
pub fn is_2d(world: &World) -> bool {
    world.get_resource::<GameMode>().is_some_and(|mode| mode.is_2d())
}

/// Makes the game the given mode, and puts that mode's look in place now: in 2D each
/// surface in its own colour with no tracing, TAA, bloom, vignette, grain or sharpening; in
/// 3D the engine's own look. Anything the game changes afterwards stays as it set it.
///
/// Ray tracing is settled when the graphics card is first taken, so turning it off here
/// counts for a game that is still loading; a running game in 2D draws unlit, which traces
/// nothing that is seen.
pub fn set(world: &mut World, mode: GameMode) {
    world.insert_resource(mode);
    apply(world, mode);
}

fn apply(world: &mut World, mode: GameMode) {
    world.insert_resource(Applied(mode));
    let engine = PostProcess::default();
    match mode {
        GameMode::TwoD => {
            world.insert_resource(ViewMode::Unlit);
            match world.get_resource_mut::<RayTracingSettings>() {
                Some(settings) => settings.enabled = false,
                None => world.insert_resource(RayTracingSettings { enabled: false, ..Default::default() }),
            }
            if !world.contains_resource::<PostProcess>() {
                world.insert_resource(engine);
            }
            let post = &mut *world.resource_mut::<PostProcess>();
            post.taa = false;
            post.bloom = 0.0;
            post.vignette = 0.0;
            post.grain = 0.0;
            post.sharpen = 0.0;
        }
        GameMode::ThreeD => {
            world.insert_resource(ViewMode::Lit);
            if let Some(settings) = world.get_resource_mut::<RayTracingSettings>() {
                settings.enabled = RayTracingSettings::default().enabled;
            }
            if let Some(post) = world.get_resource_mut::<PostProcess>() {
                post.taa = engine.taa;
                post.bloom = engine.bloom;
                post.vignette = engine.vignette;
                post.grain = engine.grain;
                post.sharpen = engine.sharpen;
            }
        }
    }
}

/// Puts a mode's defaults in place when the mode was changed some other way than [`set`]: a
/// scene opened with it, the World panel, an agent.
fn follow(world: &mut World) {
    let Some(mode) = world.get_resource::<GameMode>().copied() else {
        return;
    };
    let applied = world.get_resource::<Applied>().copied().unwrap_or_default();
    if applied.0 != mode {
        apply(world, mode);
    }
}

/// How far in front of the 2D plane a 2D camera stands, looking back at it.
pub const CAMERA_2D_DISTANCE: f32 = 10.0;

/// A 2D camera, `height` metres of the plane tall, looking down -Z at x = 0, y = 0. It sees
/// what is up to 1000 m either side of the plane.
pub fn camera_2d(height: f32) -> (Transform, Camera) {
    (
        Transform::from_xyz(0.0, 0.0, CAMERA_2D_DISTANCE),
        Camera { near: 0.01, far: 1000.0 + CAMERA_2D_DISTANCE, ..Camera::orthographic(height) },
    )
}

/// Keeps a velocity in the 2D plane and a turn about the axis out of it, as a 2D game's
/// bodies move: no z, and turning only about z.
pub(crate) fn flatten(linear: &mut Vec3, angular: &mut Vec3) {
    linear.z = 0.0;
    angular.x = 0.0;
    angular.y = 0.0;
}

impl App {
    /// Makes the game 2D or 3D, with that mode's look: see [`set`].
    pub fn game_mode(&mut self, mode: GameMode) -> &mut Self {
        set(&mut self.world, mode);
        self
    }
}

/// The mode, and its defaults followed whenever it changes.
pub struct ModePlugin;

impl Plugin for ModePlugin {
    fn build(&self, app: &mut App) {
        app.register_resource_type::<GameMode>();
        if !app.world.contains_resource::<GameMode>() {
            app.world.insert_resource(GameMode::default());
        }
        if !app.world.contains_resource::<Applied>() {
            let mode = *app.world.resource::<GameMode>();
            app.world.insert_resource(Applied(mode));
        }
        app.add_systems(Stage::First, follow);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_are_named() {
        assert_eq!(GameMode::named("2d"), Some(GameMode::TwoD));
        assert_eq!(GameMode::named("3D"), Some(GameMode::ThreeD));
        assert_eq!(GameMode::named("2"), Some(GameMode::TwoD));
        assert_eq!(GameMode::named("4d"), None);
        assert_eq!(GameMode::default(), GameMode::ThreeD);
    }

    #[test]
    fn two_d_puts_its_look_in_place_once() {
        let mut app = App::new();
        app.add_plugins(ModePlugin);
        app.insert_resource(PostProcess::default());
        app.game_mode(GameMode::TwoD);
        assert_eq!(*app.world.resource::<ViewMode>(), ViewMode::Unlit);
        assert!(!app.world.resource::<RayTracingSettings>().enabled);
        assert!(!app.world.resource::<PostProcess>().taa);
        assert_eq!(app.world.resource::<PostProcess>().bloom, 0.0);
        // The game's own choice after that stays.
        app.world.resource_mut::<PostProcess>().bloom = 0.2;
        app.update();
        app.update();
        assert_eq!(app.world.resource::<PostProcess>().bloom, 0.2);
        assert!(is_2d(&app.world));
    }

    #[test]
    fn a_mode_set_another_way_is_followed() {
        let mut app = App::new();
        app.add_plugins(ModePlugin);
        app.insert_resource(PostProcess::default());
        // As a scene opened with it would.
        app.world.insert_resource(GameMode::TwoD);
        app.update();
        assert_eq!(*app.world.resource::<ViewMode>(), ViewMode::Unlit);
        app.world.insert_resource(GameMode::ThreeD);
        app.update();
        assert_eq!(*app.world.resource::<ViewMode>(), ViewMode::Lit);
        assert!(app.world.resource::<PostProcess>().taa);
        assert_eq!(app.world.resource::<PostProcess>().bloom, PostProcess::default().bloom);
    }

    #[test]
    fn a_scene_writes_the_mode_by_its_name() {
        use crate::reflect::Reflect;
        let written = crate::reflect::json::to_string(&GameMode::TwoD.to_value());
        assert_eq!(written.trim(), "\"TwoD\"");
    }

    #[test]
    fn a_2d_camera_looks_down_the_plane() {
        let (place, camera) = camera_2d(12.0);
        assert_eq!(camera.orthographic_height, Some(12.0));
        assert_eq!(place.translation, Vec3::new(0.0, 0.0, CAMERA_2D_DISTANCE));
        assert!((place.forward() - Vec3::NEG_Z).length() < 1e-5);
    }
}
