//! The hour and the weather: late on a hot, clear, dusty afternoon.

use mira::{prelude::*, render::PostProcess};

/// Toward the sun: a third of the way up the sky, to the west and a little south.
fn sun() -> Vec3 {
    let (up, round) = (27f32.to_radians(), 238f32.to_radians());
    Vec3::new(round.sin() * up.cos(), up.sin(), -round.cos() * up.cos())
}

/// The sky, with its sun: spawn `sky().sun_light()` beside it.
pub fn sky() -> Environment {
    let mut sky = Environment::clear_sky(sun());
    // The dust in the air lights the sky itself, more than clean air would.
    sky.intensity = 1.0;
    sky
}

/// The sky, the haze, the shadows and how the picture is developed, as resources. The sun
/// itself is an entity, spawned at startup.
pub fn light(app: &mut App) {
    app.insert_resource(sky())
        .insert_resource(ShadowSettings { resolution: 2048, max_distance: 240.0, first_split: 14.0, caster_reach: 260.0, ..Default::default() })
        // Dust in the air: nothing much for a few hundred metres, and the end of the land
        // not to be seen.
        .insert_resource(Fog { density: 0.00046, height_falloff: 0.0035, base_height: 0.0, start: 180.0 })
        .insert_resource(PostProcess {
            exposure: 2.0,
            bloom: 0.045,
            vignette: 0.28,
            saturation: 1.0,
            contrast: 1.45,
            shadow_tint: Color::rgb(0.98, 0.99, 1.03),
            highlight_tint: Color::rgb(1.02, 1.0, 0.97),
            temperature: 0.0,
            ..Default::default()
        })
        .add_systems(Stage::Startup, |mut commands: Commands, sky: Res<Environment>| {
            commands.spawn(sky.sun_light());
        });
}
