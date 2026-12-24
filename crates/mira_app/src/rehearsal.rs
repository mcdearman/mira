//! A rehearsal: a small room, three marks on its floor and two actors, for directing agents
//! as actors in Mira Live (`mira-live --rehearsal`). See `docs/FILM.md`.
//!
//! The room has a door at the front left, a table in the middle and a window in the back
//! wall. Marcus (the gentleman of the Paris square) starts by the door; Lucia (its market
//! woman) at the table. Each is an engine [`Actor`] with a [`Beat`]: a person directs them by
//! typing notes in Mira Live's line ("Marcus, more hesitant, cross to the window"), which
//! change the beat at once, and the agent playing each one reads the note and writes a beat of
//! its own.
//!
//! It is a scene of the engine's own parts, so it saves to a scene file and comes back.

use std::path::{Path, PathBuf};

use mira::{
    actor::{Actor, Beat, Mark},
    asset_server::Model,
    prelude::*,
    render::Playing,
};

/// The scene's few lines, as both actors are told them.
pub const SCENE: &str = "The scene: a plain room at evening. Lucia has been waiting at the table. Marcus comes in from the door. The Senate has sent for him again, to speak against his friend. \
Lines: LUCIA: \"They sent for you again.\" MARCUS: \"I know.\" LUCIA: \"Will you go?\" MARCUS: \"I can't.\"";

const MARCUS: &str = "Marcus, a senator in his fifties. He has been asked to speak against an old friend, and he knows that if he refuses it will cost him. He is tired and ashamed, and he does not want his sister to see it.";

const LUCIA: &str = "Lucia, Marcus's younger sister. She keeps the house. She has guessed what the Senate wants and is afraid for him, but she will not beg; she asks plainly and watches his face.";

/// Where the engine's own pictures and models are: the folder Mira Live runs in if they are
/// there; else beside the program, as a release unpacks it (`bin/mira-live` with `res/`
/// beside `bin/`, or `Mira Live.app/Contents/Resources/res`); else the repository it was
/// built from.
pub fn assets_root() -> PathBuf {
    let has_actors = |root: &Path| root.join("res/paris/models/gentleman.glb").exists();
    if has_actors(Path::new(".")) {
        return PathBuf::from(".");
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
        for root in [dir.clone(), dir.join(".."), dir.join("../Resources")] {
            if has_actors(&root) {
                return root;
            }
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The rehearsal room, its marks and its actors.
pub fn scene(mut commands: Commands, mut server: ResMut<AssetServer>, mut meshes: ResMut<Assets<Mesh>>) {
    let cube = server.cube(&mut meshes, 1.0);
    let ground = server.plane(&mut meshes, 60.0);
    let paint = |r: f32, g: f32, b: f32, roughness: f32| Material { color: Color::rgb(r, g, b), roughness, ..Default::default() };
    let floor = paint(0.36, 0.27, 0.19, 0.7);
    let plaster = paint(0.72, 0.66, 0.56, 0.9);
    let wood = paint(0.3, 0.19, 0.11, 0.6);
    let tape = paint(0.85, 0.75, 0.2, 0.8);

    commands.spawn((Transform::IDENTITY, Mesh3d(ground), floor, Name::new("Floor")));
    let mut block = |name: &str, at: Vec3, size: Vec3, material: Material| {
        commands.spawn((Transform::from_translation(at).with_scale(size), Mesh3d(cube), material, Name::new(name)));
    };
    // The back wall, with a window in it: a sill, a lintel and the wall either side.
    block("Back wall left", Vec3::new(-3.0, 1.6, -3.0), Vec3::new(4.0, 3.2, 0.2), plaster);
    block("Back wall right", Vec3::new(4.0, 1.6, -3.0), Vec3::new(4.0, 3.2, 0.2), plaster);
    block("Below the window", Vec3::new(1.5, 0.45, -3.0), Vec3::new(1.0, 0.9, 0.2), plaster);
    block("Above the window", Vec3::new(1.5, 2.75, -3.0), Vec3::new(1.0, 0.9, 0.2), plaster);
    block("Sill", Vec3::new(1.5, 0.92, -2.88), Vec3::new(1.1, 0.06, 0.3), wood);
    // The side walls, the left one with a door in it.
    block("Right wall", Vec3::new(6.0, 1.6, 0.5), Vec3::new(0.2, 3.2, 7.0), plaster);
    block("Left wall back", Vec3::new(-5.0, 1.6, -1.2), Vec3::new(0.2, 3.2, 3.6), plaster);
    block("Left wall front", Vec3::new(-5.0, 1.6, 3.6), Vec3::new(0.2, 3.2, 1.8), plaster);
    block("Over the door", Vec3::new(-5.0, 2.8, 1.65), Vec3::new(0.2, 0.8, 2.1), plaster);
    // A table and a stool.
    block("Table", Vec3::new(0.5, 0.75, 0.0), Vec3::new(1.6, 0.08, 0.9), wood);
    for (x, z) in [(-0.2, -0.35), (1.2, -0.35), (-0.2, 0.35), (1.2, 0.35)] {
        block("Table leg", Vec3::new(x, 0.36, z), Vec3::new(0.07, 0.72, 0.07), wood);
    }
    block("Stool", Vec3::new(1.6, 0.45, -0.9), Vec3::new(0.4, 0.06, 0.4), wood);

    // The marks: crosses of tape on the floor, facing the way an actor turns there.
    for (name, note, at, facing) in [
        ("door", "just inside the door", Vec3::new(-3.6, 0.0, 1.7), Vec3::X),
        ("table", "behind the table, facing the room", Vec3::new(0.5, 0.0, -0.85), Vec3::Z),
        ("window", "at the window, looking out", Vec3::new(1.5, 0.0, -2.3), Vec3::NEG_Z),
    ] {
        let yaw = facing.x.atan2(facing.z);
        let mark = commands
            .spawn((Transform::from_translation(at).with_rotation(Quat::from_rotation_y(yaw)), Mark { note: note.to_owned() }, Name::new(name)))
            .id();
        for (size, turn) in [(Vec3::new(0.42, 0.01, 0.06), 0.0), (Vec3::new(0.06, 0.01, 0.42), 0.0)] {
            commands.spawn((
                Transform::from_xyz(0.0, 0.005, 0.0).with_scale(size).with_rotation(Quat::from_rotation_y(turn)),
                Mesh3d(cube),
                tape,
                NotShadowCaster,
                Parent(mark),
                Name::new(format!("{name} tape")),
            ));
        }
    }

    // Where the actors can walk: the room's floor, less the walls, the table and the stool and a
    // body's width round each.
    let mut grid = mira::nav::NavGrid::flat(Vec2::new(-5.0, -3.0), 0.25, 44, 32, 0.0);
    let (across, along) = grid.size();
    for x in 0..across {
        for z in 0..along {
            let at = grid.middle((x, z));
            let inside = |(x0, z0, x1, z1): (f32, f32, f32, f32)| at.x > x0 - 0.3 && at.x < x1 + 0.3 && at.z > z0 - 0.3 && at.z < z1 + 0.3;
            let blocked = [
                (-5.1, -3.1, 6.1, -2.9),  // the back wall
                (5.9, -3.0, 6.1, 4.0),    // the right wall
                (-5.1, -3.0, -4.9, 0.6),  // the left wall, behind the door
                (-5.1, 2.7, -4.9, 4.5),   // and in front of it
                (-0.3, -0.45, 1.3, 0.45), // the table
                (1.4, -1.1, 1.8, -0.7),   // the stool
            ]
            .into_iter()
            .any(inside);
            if blocked {
                grid.set((x, z), None);
            }
        }
    }
    commands.insert_resource(grid);

    // The actors.
    for (name, model, character, at, facing, walk) in [
        ("Marcus", "res/paris/models/gentleman.glb", MARCUS, Vec3::new(-3.6, 0.0, 1.7), Vec3::X, "walk"),
        ("Lucia", "res/paris/models/market_woman.glb", LUCIA, Vec3::new(0.5, 0.0, -0.85), Vec3::Z, "stroll"),
    ] {
        let yaw = facing.x.atan2(facing.z);
        commands.spawn((
            Transform::from_translation(at).with_rotation(Quat::from_rotation_y(yaw)),
            Model::new(model),
            Playing::new("idle"),
            Actor::new(format!("{character} {SCENE}")).with_walk(walk),
            Beat::default(),
            Name::new(name),
        ));
    }

    // Light: a low evening sun through the window, warm light inside, a little fill.
    let toward_sun = Vec3::new(0.25, 0.35, -0.9).normalize();
    commands.spawn((
        Transform::IDENTITY.looking_at(-toward_sun, Vec3::Y),
        DirectionalLight { color: Color::rgb(1.0, 0.78, 0.55), intensity: 3.2, shadows: true },
        Name::new("Sun"),
    ));
    commands.spawn((Transform::from_xyz(-1.5, 2.6, 1.0), PointLight { color: Color::rgb(1.0, 0.7, 0.42), intensity: 22.0, range: 9.0, shadows: false }, Name::new("Lamp")));
    commands.insert_resource(AmbientLight { color: Color::rgb(0.55, 0.6, 0.72), intensity: 0.35 });

    // The camera, as a 35 mm lens on a full-frame sensor, at eye height by the front of the room.
    let sensor = 24.0f32;
    let focal = 35.0f32;
    commands.spawn((
        Transform::from_xyz(-0.6, 1.6, 8.6).looking_at(Vec3::new(-0.8, 1.05, -0.6), Vec3::Y),
        Camera { fov_y: 2.0 * (sensor / (2.0 * focal)).atan(), near: 0.05, ..Default::default() },
        Name::new("Camera"),
    ));
}

/// What the assistant at Mira Live's line is told besides its usual instructions, in a
/// rehearsal.
pub const DIRECTING: &str = "This game is a rehearsal: a scene with actors to direct (mira_actors lists them, their marks and their takes). The person is the director. Notes that begin with an actor's name go to that actor without you; notes for several actors, or that name none, come to you. Pass each on with mira_actor_note (one per actor, in the director's words for that actor), or, when the note is about staging, write the beats yourself with mira_actor_beat. Takes are mira_take. Keep answers to a line: the director is watching the scene.";

/// What the agent playing `name` is told.
pub fn actor_instructions(name: &str, character: &str) -> String {
    format!(
        "You are an actor in a rehearsal, playing {name}, in a running Mira game the director is watching. {character}\n\n\
You never move the body yourself: you choose a beat, and the engine performs it every frame. Your tools: mira_actors (the actors, the marks, where everyone is, your current beat and the director's notes waiting for you) and mira_actor_beat (your new beat; give actor \"{name}\" and only the fields to change). A beat is: go_to (a mark), pace (1 your own walk; 0.6 slow, 1.4 a hurry), pause (seconds before moving), glance (who or what to look at during the pause), stops (how often you stop on the way, unsure), gaze (what to look at while walking and once there), face (what to turn to once there), line and line_when (arrive, now or after_pause), tension (0 to 1). Names to look at are actors' or marks' names, camera or floor.\n\n\
When you get a direction note: read your beat and the scene with mira_actors, decide how {name} would play the note, and write one beat with mira_actor_beat. The engine has already made a quick first guess at the note; your beat replaces it. Only ever give beats for {name}. Then answer in one short line, in {name}'s voice or as an actor would to a director (\"Slower, eyes down, a stop at the table.\"). Be quick: the director is waiting."
    )
}

/// What a line typed in a rehearsal is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Direction {
    /// Begin recording a take.
    Action,
    /// End it.
    Cut,
    /// Play a take back: this one, or the last.
    Playback(Option<u32>),
    /// A note for one actor.
    Note(Entity, String),
    /// For the assistant.
    Assistant,
}

/// What `words` is for, in a rehearsal with these actors.
pub fn direction(world: &mut World, words: &str) -> Direction {
    let said = words.trim().trim_end_matches(['.', '!']).to_lowercase();
    match said.as_str() {
        "action" | "rolling" | "roll" | "and action" => return Direction::Action,
        "cut" | "stop" | "cut it" => return Direction::Cut,
        "playback" | "play back" | "play it back" | "play the take" | "show me" => return Direction::Playback(None),
        _ => {}
    }
    if let Some(number) = said.strip_prefix("play take ").or_else(|| said.strip_prefix("play back take ")).and_then(|n| n.trim().parse().ok()) {
        return Direction::Playback(Some(number));
    }
    // A note for one actor: it starts by naming them, and names no other.
    match mira::actor::addressed(world, words) {
        Some(actor) => {
            let starts = world
                .get::<Name>(actor)
                .map(|name| name.0.to_lowercase())
                .is_some_and(|name| said.starts_with(name.split_whitespace().next().unwrap_or(&name)));
            let others = world
                .query::<(Entity, &Name, &Actor)>()
                .iter()
                .any(|(other, name, _)| other != actor && said.split(|c: char| !c.is_alphanumeric()).any(|w| w == name.0.to_lowercase()));
            if starts && !others {
                Direction::Note(actor, words.trim().to_owned())
            } else {
                Direction::Assistant
            }
        }
        None => Direction::Assistant,
    }
}

/// Whether the game in the window has actors to direct.
pub fn has_actors(world: &mut World) -> bool {
    world.query::<&Actor>().iter().next().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_typed_go_to_the_take_an_actor_or_the_assistant() {
        let mut app = App::new();
        app.add_plugins(mira::time::TimePlugin).add_plugins(mira::transform::TransformPlugin).add_plugins(mira::actor::ActorPlugin);
        let marcus = app.world.spawn((Name::new("Marcus"), Actor::default(), Beat::default(), Transform::IDENTITY));
        app.world.spawn((Name::new("Lucia"), Actor::default(), Beat::default(), Transform::IDENTITY));
        let world = &mut app.world;
        assert_eq!(direction(world, "Action!"), Direction::Action);
        assert_eq!(direction(world, "cut"), Direction::Cut);
        assert_eq!(direction(world, "play take 2"), Direction::Playback(Some(2)));
        assert_eq!(direction(world, "Play it back"), Direction::Playback(None));
        assert_eq!(
            direction(world, "Marcus, more hesitant, cross to the window"),
            Direction::Note(marcus, "Marcus, more hesitant, cross to the window".to_owned())
        );
        // Several actors, or none, or a name that doesn't lead: the assistant's.
        assert_eq!(direction(world, "Marcus and Lucia, swap places"), Direction::Assistant);
        assert_eq!(direction(world, "everyone a little faster"), Direction::Assistant);
        assert_eq!(direction(world, "I think Marcus should wait"), Direction::Assistant);
    }

    #[test]
    fn an_actor_is_told_who_they_are_and_to_give_only_their_own_beats() {
        let told = actor_instructions("Marcus", MARCUS);
        assert!(told.contains("playing Marcus") && told.contains("ashamed") && told.contains("Only ever give beats for Marcus"));
    }
}
