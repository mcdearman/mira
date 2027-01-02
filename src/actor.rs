//! Actors to direct: characters that take a *beat* (where to go, how fast, what to look at,
//! what to say and when) and perform it, so that a person can direct them as on a set, and an
//! agent can play each one.
//!
//! Three things make a scene to rehearse:
//!
//! - A [`Mark`]: a named place on the floor (`mira.Name` says which), with the way its
//!   [`Transform`] faces being the way an actor who arrives there turns.
//! - An [`Actor`]: a character with a model (`mira.Model` and `mira.Playing` beside it), what the
//!   agent playing it is told of the character, and which of its clips walk, stand and talk.
//! - A [`Beat`]: what the actor is to do now. Change it (a scene file, a script, an agent with
//!   `mira_actor_beat`) and the actor starts on it from where it stands.
//!
//! A language model never moves a bone here. [`perform`] turns the beat into motion each tick
//! of the simulation: a pause first, a glance, a walk to the mark at the beat's pace with as
//! many hesitations on the way as it asks for, a turn to face, and the line spoken (shown, for now,
//! as words: there is no voice yet). [`look`] turns the head and neck toward what the actor is
//! looking at, after the clips have posed the body.
//!
//! [`note`] is the quick half of a direction note: common words (hesitant, faster, look at,
//! cross to) change the beat at once, before the actor's agent has read the note and written a
//! beat of its own, so the actor is seen to have heard within a frame.
//!
//! A [`Takes`] resource records takes: every frame of each actor while a take runs, and the
//! notes and beats given, so a take plays back the same, frame for frame, however long the
//! agents took. See `docs/FILM.md`.

use std::{collections::HashMap, sync::Arc};

use glam::{Quat, Vec2, Vec3};

use crate::{
    app::{App, Plugin, Stage},
    ecs::{Entity, IntoSystems, With, World},
    render::{Animator, Camera, Playing},
    time::{FixedTime, Time},
    transform::{GlobalTransform, Interpolate, Name, Transform},
};

/// A named place on the floor for an actor to go to. Its name is the entity's `mira.Name`;
/// the way its transform faces is the way an actor turns on arriving.
#[derive(Clone, Debug, Default, PartialEq, crate::reflect::Reflect)]
#[reflect(name = "mira.Mark", default)]
pub struct Mark {
    /// What the mark is, for the people and agents directing: "by the window".
    pub note: String,
}

impl crate::ecs::Component for Mark {}

/// A character to direct. Beside it: a `mira.Model` with a skeleton, a `mira.Playing` that
/// the actor sets, and a [`Beat`] that says what to do.
#[derive(Clone, Debug, PartialEq, crate::reflect::Reflect)]
#[reflect(name = "mira.Actor", default)]
pub struct Actor {
    /// Who the character is, as the agent playing them is told: their wants, their manner,
    /// the scene's lines that are theirs.
    pub character: String,
    /// The clip that walks, one that stands, and one that talks.
    pub walk_clip: String,
    pub idle_clip: String,
    pub talk_clip: String,
    /// How fast the walk covers the ground at pace 1, in metres a second; 0 to measure it from
    /// the walk clip when the model arrives.
    pub walk_speed: f32,
    /// What the actor is doing now, in words: kept up by the actor, for panes and agents.
    pub intent: String,
    /// The line being said now, shown as words while there is no voice.
    pub saying: String,
    /// Direction notes given since the actor's agent last wrote a beat, oldest first. Writing a
    /// beat with `mira_actor_beat` clears them.
    pub notes: Vec<String>,
    #[reflect(skip)]
    state: Performance,
}

impl crate::ecs::Component for Actor {}

impl Default for Actor {
    fn default() -> Self {
        Self {
            character: String::new(),
            walk_clip: "walk".to_owned(),
            idle_clip: "idle".to_owned(),
            talk_clip: "talk".to_owned(),
            walk_speed: 0.0,
            intent: String::new(),
            saying: String::new(),
            notes: Vec::new(),
            state: Performance::default(),
        }
    }
}

impl Actor {
    pub fn new(character: impl Into<String>) -> Self {
        Self { character: character.into(), ..Default::default() }
    }

    /// Walking with this clip.
    pub fn with_walk(mut self, clip: impl Into<String>) -> Self {
        self.walk_clip = clip.into();
        self
    }

    /// Walking this fast at pace 1, in metres a second, rather than as fast as its clip goes.
    pub fn with_walk_speed(mut self, speed: f32) -> Self {
        self.walk_speed = speed;
        self
    }

    /// Where it is in its beat: `waiting`, `listening`, `pausing`, `walking`, `hesitating`,
    /// `turning` or `there`.
    pub fn phase(&self) -> &'static str {
        self.state.phase.name()
    }

    /// The point it is looking at, in the world, if any.
    pub fn looking_at(&self) -> Option<Vec3> {
        self.state.look
    }

    /// The head's turn now, about the vertical and across (down is positive), in radians.
    pub fn head(&self) -> (f32, f32) {
        (self.state.yaw, self.state.pitch)
    }
}

/// What an actor is to do now. Every field has a default that leaves it be, so a beat can say
/// as little as "go to the window".
#[derive(Clone, Debug, PartialEq, crate::reflect::Reflect)]
#[reflect(name = "mira.Beat", default)]
pub struct Beat {
    /// Changed each time the beat is: the actor starts again on a beat it hasn't seen.
    pub take: u32,
    /// The mark to go to, by name; empty to stay where it stands.
    pub go_to: String,
    /// How fast it walks, 1 being its own pace: 0.6 is slow and unwilling, 1.4 a hurry.
    pub pace: f32,
    /// Seconds it waits before moving.
    pub pause: f32,
    /// What it looks at while it waits: an actor's or a mark's name, `camera`, `floor`; empty
    /// for wherever it was looking.
    pub glance: String,
    /// How many times it stops on the way, as if unsure.
    pub stops: u32,
    /// What it looks at while it walks and once there; empty for ahead.
    pub gaze: String,
    /// What it turns to face once there: an actor or mark; empty for the way the mark faces.
    pub face: String,
    /// What it says, and when: `arrive` (once there; the default), `now`, or `after_pause`.
    pub line: String,
    pub line_when: String,
    /// How held in it is, 0 to 1: the head drops and turns come slower as it rises.
    pub tension: f32,
}

impl crate::ecs::Component for Beat {}

impl Default for Beat {
    fn default() -> Self {
        Self {
            take: 0,
            go_to: String::new(),
            pace: 1.0,
            pause: 0.0,
            glance: String::new(),
            stops: 0,
            gaze: String::new(),
            face: String::new(),
            line: String::new(),
            line_when: "arrive".to_owned(),
            tension: 0.0,
        }
    }
}

impl Beat {
    /// Going to a mark.
    pub fn go_to(mark: impl Into<String>) -> Self {
        Self { go_to: mark.into(), ..Default::default() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Waiting,
    /// Has heard a note: a moment's look toward the camera before the new beat.
    Heard { left: f32 },
    Pausing { left: f32 },
    Walking,
    Hesitating { left: f32 },
    Turning,
    There,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Phase::Waiting => "waiting",
            Phase::Heard { .. } => "listening",
            Phase::Pausing { .. } => "pausing",
            Phase::Walking => "walking",
            Phase::Hesitating { .. } => "hesitating",
            Phase::Turning => "turning",
            Phase::There => "there",
        }
    }
}

/// How far into its beat an actor is: the actor's own, never saved.
#[derive(Clone, Debug, Default, PartialEq)]
struct Performance {
    phase: Phase,
    /// The beat it is on (its `take`), and whether it has started on any.
    on: Option<u32>,
    /// Whether the line has been said in this beat.
    said: bool,
    /// How far it had to go when it set off, and the stops still to make.
    from: Vec2,
    stops_left: u32,
    /// The point looked at, and the head's turn toward it now.
    look: Option<Vec3>,
    yaw: f32,
    pitch: f32,
    /// Whether the walk clips have been made to walk on the spot, and how fast they went.
    prepared: bool,
    /// A note was heard: start the next beat with a look up.
    heard: bool,
    /// Seconds left of the line being said.
    say_left: f32,
    /// Whether it has come onto its beat's mark.
    arrived: bool,
    /// The points still to walk through to the mark, round what is in the way (a `NavGrid`'s
    /// way, when the game has one; else straight there).
    way: Vec<Vec3>,
}

/// The parts of an actor's look and walk that come from words: a mark's name and the like.
#[derive(Clone, Copy)]
struct Place {
    at: Vec3,
    facing: Vec3,
    actor: bool,
}

const EYE_HEIGHT: f32 = 1.6;
/// How near a mark counts as on it, in metres.
const ON_MARK: f32 = 0.12;
/// How fast an actor turns, in radians a second, when not held in.
const TURN_RATE: f32 = 3.5;
/// How long a hesitation on the way lasts.
const HESITATION: f32 = 0.9;
/// How long an actor looks up on hearing a note.
const HEARING: f32 = 0.5;

/// Everything with a name the actors may be told to go to or look at, by name in lower case.
fn places(world: &mut World) -> HashMap<String, Place> {
    let mut places = HashMap::new();
    let found: Vec<(String, Vec3, Vec3, bool)> = world
        .query::<(&Name, Option<&GlobalTransform>, Option<&Transform>, Option<&Mark>, Option<&Actor>)>()
        .iter()
        .filter(|(_, _, _, mark, actor)| mark.is_some() || actor.is_some())
        .filter_map(|(name, global, local, _, actor)| {
            // Where it is in the world, or, in its first frame before that is worked out,
            // where its transform says.
            let at = global.map(|global| global.0).or(local.map(Transform::matrix))?;
            let facing = at.transform_vector3(Vec3::Z);
            Some((name.0.to_lowercase(), at.w_axis.truncate(), Vec3::new(facing.x, 0.0, facing.z).normalize_or(Vec3::Z), actor.is_some()))
        })
        .collect();
    for (name, at, facing, actor) in found {
        places.insert(name, Place { at, facing, actor });
    }
    places
}

/// The point to look at for a word in a beat: a name, `camera` or `floor`.
fn point(word: &str, me: Vec3, facing: Vec3, places: &HashMap<String, Place>, camera: Option<Vec3>) -> Option<Vec3> {
    let word = word.trim().to_lowercase();
    match word.as_str() {
        "" => None,
        "camera" | "director" | "me" => camera,
        "floor" | "down" | "ground" => Some(me + facing * 1.4),
        _ => find(&word, places).map(|place| if place.actor { place.at + Vec3::Y * EYE_HEIGHT } else { place.at + Vec3::Y * 1.2 }),
    }
}

/// A place by its name, or failing that by a name that holds the word or that the word holds
/// ("window" for "the window").
fn find<'a>(word: &str, places: &'a HashMap<String, Place>) -> Option<&'a Place> {
    let word = word.trim().trim_start_matches("the ").trim();
    places.get(word).or_else(|| {
        let mut near: Vec<(&String, &Place)> = places.iter().filter(|(name, _)| name.contains(word) || word.contains(name.as_str())).collect();
        near.sort_by_key(|(name, _)| (name.len(), (*name).clone()));
        near.first().map(|(_, place)| *place)
    })
}

/// Has every actor perform its beat, one tick's worth: it runs in `Stage::FixedUpdate`, so a
/// performance comes out the same at any frame rate, and in a run with no frames at all. An
/// actor is given an [`Interpolate`], so that it is shown smoothly between ticks.
pub fn perform(world: &mut World) {
    let dt = world.get_resource::<FixedTime>().map_or(0.0, FixedTime::timestep_secs);
    if world.get_resource::<Takes>().is_some_and(Takes::is_playing) {
        return;
    }
    let places = places(world);
    let grid = world.get_resource::<crate::nav::NavGrid>().cloned();
    let camera = world.query::<(&Camera, &GlobalTransform)>().iter().find(|(camera, _)| camera.active).map(|(_, at)| at.translation());
    let actors: Vec<Entity> = world.query_filtered::<Entity, With<Actor>>().iter().collect();
    for entity in actors {
        prepare(world, entity);
        if !world.has::<Interpolate>(entity) {
            world.insert(entity, Interpolate::default());
        }
        let Some(beat) = world.get::<Beat>(entity).cloned() else { continue };
        let Some(mut transform) = world.get::<Transform>(entity).copied() else { continue };
        let Some(mut actor) = world.get::<Actor>(entity).cloned() else { continue };
        let clip = step(&mut actor, &beat, &mut transform, dt, &places, camera, grid.as_ref());
        world.insert(entity, transform);
        if let Some(playing) = world.get_mut::<Playing>(entity) {
            if playing.clip != clip.0 {
                playing.clip = clip.0.clone();
            }
            if (playing.speed - clip.1).abs() > 1e-4 {
                playing.speed = clip.1;
            }
        }
        if world.get::<Actor>(entity) != Some(&actor) {
            world.insert(entity, actor);
        }
    }
}

/// Makes an actor's walk clips walk on the spot (the actor itself is moved over the ground),
/// and measures how fast they went, once its model has arrived.
fn prepare(world: &mut World, entity: Entity) {
    if world.get::<Actor>(entity).is_none_or(|actor| actor.state.prepared) {
        return;
    }
    let Some(walk) = world.get::<Actor>(entity).map(|actor| actor.walk_clip.clone()) else { return };
    let Some(animator) = world.get_mut::<Animator>(entity) else { return };
    let skeleton = animator.skeleton.clone();
    let mut speed = None;
    for clip in &mut animator.clips {
        let name = clip.name.clone();
        let walking = name == walk || name.starts_with(&format!("{walk}_")) || name.starts_with("walk") || name.starts_with("stroll") || name.starts_with("run");
        if walking {
            let measured = Arc::make_mut(clip).remove_root_motion(&skeleton);
            if (name == walk || name.starts_with(&format!("{walk}_"))) && measured > 0.1 && measured < 5.0 {
                speed = Some(measured);
            }
        }
    }
    if let Some(actor) = world.get_mut::<Actor>(entity) {
        actor.state.prepared = true;
        if actor.walk_speed <= 0.0 {
            actor.walk_speed = speed.unwrap_or(1.3);
        }
    }
}

fn heading(facing: Vec3) -> f32 {
    facing.x.atan2(facing.z)
}

fn turn_toward(rotation: &mut Quat, want: Vec3, rate: f32, dt: f32) -> f32 {
    let now = heading(rotation.mul_vec3(Vec3::Z));
    let goal = heading(want);
    let mut off = goal - now;
    while off > std::f32::consts::PI {
        off -= std::f32::consts::TAU;
    }
    while off < -std::f32::consts::PI {
        off += std::f32::consts::TAU;
    }
    let turned = off.clamp(-rate * dt, rate * dt);
    *rotation = Quat::from_rotation_y(now + turned);
    off - turned
}

/// One frame of an actor's beat: moves it, and says which clip to play and how fast.
fn step(
    actor: &mut Actor,
    beat: &Beat,
    transform: &mut Transform,
    dt: f32,
    places: &HashMap<String, Place>,
    camera: Option<Vec3>,
    grid: Option<&crate::nav::NavGrid>,
) -> (String, f32) {
    let me = transform.translation;
    let facing = transform.rotation.mul_vec3(Vec3::Z);
    let facing = Vec3::new(facing.x, 0.0, facing.z).normalize_or(Vec3::Z);
    let state = &mut actor.state;
    // A beat not seen yet: start on it from here.
    if state.on != Some(beat.take) {
        let first = state.on.is_none();
        state.on = Some(beat.take);
        state.said = false;
        state.from = Vec2::new(me.x, me.z);
        state.stops_left = beat.stops;
        state.phase = if state.heard && !first { Phase::Heard { left: HEARING } } else { Phase::Pausing { left: beat.pause.max(0.0) } };
        state.heard = false;
        actor.saying.clear();
        state.say_left = 0.0;
        state.arrived = false;
        state.way.clear();
    }
    let pace = beat.pace.clamp(0.2, 2.5);
    let tension = beat.tension.clamp(0.0, 1.0);
    let rate = TURN_RATE * (1.0 - 0.5 * tension);
    let mark = find(&beat.go_to, places).filter(|_| !beat.go_to.trim().is_empty()).copied();
    let gaze = point(&beat.gaze, me, facing, places, camera);
    let mut clip = (actor.idle_clip.clone(), 1.0);
    let line_time = (beat.line.split_whitespace().count() as f32 * 0.38 + 0.8) / pace.max(0.5);
    let say = |state: &mut Performance, saying: &mut String| {
        if !state.said && !beat.line.is_empty() {
            state.said = true;
            *saying = beat.line.clone();
            state.say_left = line_time;
        }
    };
    if beat.line_when == "now" {
        say(state, &mut actor.saying);
    }
    match state.phase {
        Phase::Waiting => {}
        Phase::Heard { left } => {
            state.look = camera;
            let left = left - dt;
            state.phase = if left <= 0.0 { Phase::Pausing { left: beat.pause.max(0.0) } } else { Phase::Heard { left } };
        }
        Phase::Pausing { left } => {
            state.look = point(&beat.glance, me, facing, places, camera).or(state.look);
            if beat.line_when == "after_pause" && left - dt <= 0.0 {
                say(state, &mut actor.saying);
            }
            let left = left - dt;
            state.phase = if left > 0.0 {
                Phase::Pausing { left }
            } else if mark.is_some_and(|mark| Vec2::new(mark.at.x - me.x, mark.at.z - me.z).length() > ON_MARK) {
                Phase::Walking
            } else if mark.is_some() || !beat.face.is_empty() {
                Phase::Turning
            } else {
                Phase::There
            };
        }
        Phase::Walking => {
            let Some(mark) = mark else {
                state.phase = Phase::There;
                return clip;
            };
            // The way there, worked out as it sets off (and again if the mark has moved).
            if state.way.last().is_none_or(|end| Vec2::new(end.x - mark.at.x, end.z - mark.at.z).length() > 0.05) {
                state.way = grid.and_then(|grid| grid.path(me, mark.at)).unwrap_or_default();
                state.way.retain(|point| Vec2::new(point.x - me.x, point.z - me.z).length() > 0.05);
                if state.way.last().is_none_or(|end| Vec2::new(end.x - mark.at.x, end.z - mark.at.z).length() > 0.05) {
                    state.way.push(mark.at);
                }
            }
            while state.way.len() > 1 && Vec2::new(state.way[0].x - me.x, state.way[0].z - me.z).length() < 0.3 {
                state.way.remove(0);
            }
            let next = state.way.first().copied().unwrap_or(mark.at);
            let left = Vec2::new(mark.at.x - me.x, mark.at.z - me.z).length();
            let mut to = Vec2::new(next.x - me.x, next.z - me.z).normalize_or_zero();
            // Round the others in the room rather than through them.
            for place in places.values().filter(|place| place.actor) {
                let away = Vec2::new(me.x - place.at.x, me.z - place.at.z);
                let d = away.length();
                if d > 0.05 && d < 0.9 {
                    to += away / d * (0.9 - d) * 1.5;
                }
            }
            if left <= ON_MARK {
                state.phase = Phase::Turning;
                state.way.clear();
            } else {
                let off = turn_toward(&mut transform.rotation, Vec3::new(to.x, 0.0, to.y), rate, dt).abs();
                // Slows while it turns hard, and as it comes onto the mark.
                let speed = actor.walk_speed.max(0.1) * pace * (1.0 - (off / std::f32::consts::PI).min(1.0) * 0.8) * (left / 0.6).clamp(0.35, 1.0);
                let ahead = transform.rotation.mul_vec3(Vec3::Z);
                let stride = (speed * dt).min(left);
                transform.translation += Vec3::new(ahead.x, 0.0, ahead.z).normalize_or(Vec3::Z) * stride;
                clip = (actor.walk_clip.clone(), pace * (1.0 - (off / std::f32::consts::PI).min(1.0) * 0.8) * (left / 0.6).clamp(0.35, 1.0));
                state.look = gaze;
                // The stops, spread evenly along the way.
                let whole = (Vec2::new(mark.at.x, mark.at.z) - state.from).length().max(1e-3);
                let gone = 1.0 - (left - stride) / whole;
                let made = beat.stops - state.stops_left;
                if state.stops_left > 0 && gone >= (made + 1) as f32 / (beat.stops + 1) as f32 {
                    state.stops_left -= 1;
                    state.phase = Phase::Hesitating { left: HESITATION * (0.7 + 0.6 * tension) };
                }
            }
        }
        Phase::Hesitating { left } => {
            state.look = point("floor", me, facing, places, camera);
            let left = left - dt;
            state.phase = if left > 0.0 { Phase::Hesitating { left } } else { Phase::Walking };
        }
        Phase::Turning => {
            let face = if beat.face.trim().is_empty() { None } else { point(&beat.face, me, facing, places, camera) };
            let want = face.map(|at| at - me).or(mark.map(|mark| mark.facing)).unwrap_or(facing);
            let want = Vec3::new(want.x, 0.0, want.z);
            if let Some(mark) = mark {
                // Settle exactly onto the mark.
                let to = Vec3::new(mark.at.x - me.x, 0.0, mark.at.z - me.z);
                transform.translation += to * (dt * 4.0).min(1.0);
            }
            let off = if want.length_squared() < 1e-6 { 0.0 } else { turn_toward(&mut transform.rotation, want, rate * 0.8, dt).abs() };
            state.look = gaze;
            if off < 0.05 {
                state.phase = Phase::There;
                state.arrived = true;
            }
        }
        Phase::There => {
            // A mark that wasn't there to go to when the beat began (a scene still arriving).
            if !state.arrived && mark.is_some_and(|mark| Vec2::new(mark.at.x - me.x, mark.at.z - me.z).length() > ON_MARK) {
                state.phase = Phase::Walking;
            }
            state.look = gaze.or(state.look.filter(|_| !beat.glance.is_empty()));
            if beat.line_when.is_empty() || beat.line_when == "arrive" {
                say(state, &mut actor.saying);
            }
        }
    }
    // The line, while it is being said: talking where it would stand still.
    if state.say_left > 0.0 {
        state.say_left -= dt;
        if clip.0 == actor.idle_clip {
            clip = (actor.talk_clip.clone(), 1.0);
        }
        if state.say_left <= 0.0 {
            actor.saying.clear();
        }
    }
    actor.intent = if actor.saying.is_empty() { intent(actor.state.phase, beat, pace) } else { format!("saying \u{201c}{}\u{201d}", actor.saying) };
    clip
}

/// What an actor is doing, in a few words.
fn intent(phase: Phase, beat: &Beat, pace: f32) -> String {
    let manner = if pace < 0.8 {
        ", slowly"
    } else if pace > 1.25 {
        ", in a hurry"
    } else {
        ""
    };
    let held = if beat.tension >= 0.6 { ", held in" } else { "" };
    let mark = beat.go_to.trim();
    match phase {
        Phase::Waiting => "waiting for a beat".to_owned(),
        Phase::Heard { .. } => "listening to the note".to_owned(),
        Phase::Pausing { .. } if !beat.glance.is_empty() => format!("pausing, looking at {}{held}", beat.glance),
        Phase::Pausing { .. } => format!("pausing{held}"),
        Phase::Walking => format!("crossing to {mark}{manner}{held}"),
        Phase::Hesitating { .. } => format!("stopping on the way to {mark}, unsure"),
        Phase::Turning if !beat.face.is_empty() => format!("turning to {}", beat.face),
        Phase::Turning => format!("settling on {mark}"),
        Phase::There if !mark.is_empty() => format!("at {mark}{held}"),
        Phase::There => format!("standing{held}"),
    }
}

/// Turns each actor's neck and head toward what it is looking at, after the clips have posed
/// the body: easing there, as far as a neck goes, the head dropping as the beat's tension rises.
pub fn look(world: &mut World) {
    let dt = world.get_resource::<Time>().map_or(0.0, Time::delta_secs);
    let actors: Vec<Entity> = world.query_filtered::<Entity, With<Actor>>().iter().collect();
    for entity in actors {
        let tension = world.get::<Beat>(entity).map_or(0.0, |beat| beat.tension.clamp(0.0, 1.0));
        let Some(global) = world.get::<GlobalTransform>(entity).copied() else { continue };
        let Some(actor) = world.get::<Actor>(entity) else { continue };
        let (target, mut yaw, mut pitch) = (actor.state.look, actor.state.yaw, actor.state.pitch);
        let playing_back = world.get_resource::<Takes>().is_some_and(Takes::is_playing);
        let Some(animator) = world.get_mut::<Animator>(entity) else { continue };
        let (Some(neck), Some(head)) = (bone(animator, "neck"), bone(animator, "head")) else { continue };
        if !playing_back {
            let (want_yaw, want_pitch) = match target {
                Some(target) => {
                    let local = global.0.inverse().transform_point3(target);
                    let eye = animator.globals()[head].w_axis.truncate();
                    let to = local - eye;
                    let across = Vec2::new(to.x, to.z).length().max(1e-3);
                    (to.x.atan2(to.z).clamp(-1.2, 1.2), (-to.y).atan2(across).clamp(-0.5, 0.7))
                }
                None => (0.0, 0.0),
            };
            let ease = (dt * 6.0 * (1.0 - 0.4 * tension)).min(1.0);
            yaw += (want_yaw - yaw) * ease;
            pitch += (want_pitch + 0.3 * tension - pitch) * ease;
        }
        if yaw.abs() + pitch.abs() > 1e-4 {
            animator.turn(neck, Quat::from_rotation_y(yaw * 0.4) * Quat::from_rotation_x(pitch * 0.4));
            animator.turn(head, Quat::from_rotation_y(yaw * 0.6) * Quat::from_rotation_x(pitch * 0.6));
            animator.rebuild();
        }
        if let Some(actor) = world.get_mut::<Actor>(entity) {
            actor.state.yaw = yaw;
            actor.state.pitch = pitch;
        }
    }
}

/// The bone whose name ends in `part` ("Bip01 Head", "mixamorig:Neck"), in any case.
fn bone(animator: &Animator, part: &str) -> Option<usize> {
    animator.skeleton.names.iter().position(|name| {
        let name = name.to_lowercase();
        name.ends_with(part) || name.ends_with(&format!("{part}1")) && !name.contains("top")
    })
}

/// What a direction note changed at once, before the actor's agent reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Noted {
    /// The changes made, in words.
    pub changes: Vec<String>,
}

/// Takes in a direction note for an actor: words it knows change the beat at once (the
/// actor looks up as it hears, then goes on with the beat changed), and the note is kept in
/// the actor's `notes` for its agent. `marks` and `names` are what it may be told to go to or
/// look at.
pub fn note(actor: &mut Actor, beat: &mut Beat, words: &str, marks: &[String], names: &[String]) -> Noted {
    let said = words.to_lowercase();
    let has = |any: &[&str]| any.iter().any(|word| said.split(|c: char| !c.is_alphanumeric()).any(|w| w == *word));
    let mut changes = Vec::new();
    if has(&["hesitant", "hesitate", "unsure", "reluctant", "nervous", "afraid", "timid"]) {
        beat.pace = (beat.pace * 0.65).max(0.35);
        beat.pause = beat.pause.max(0.0) + 1.0;
        beat.stops = beat.stops.max(1);
        beat.tension = beat.tension.max(0.7);
        if beat.gaze.is_empty() {
            beat.gaze = "floor".to_owned();
        }
        changes.push("slower, a pause before moving, a stop on the way, eyes down".to_owned());
    }
    if has(&["confident", "sure", "bold", "decisive", "certain"]) {
        beat.pace = (beat.pace * 1.15).min(1.6);
        beat.pause = 0.0;
        beat.stops = 0;
        beat.tension = beat.tension.min(0.2);
        if beat.gaze == "floor" {
            beat.gaze.clear();
        }
        changes.push("no pauses, head up, a firmer pace".to_owned());
    }
    if has(&["faster", "hurry", "quicker", "quickly", "rush", "run"]) {
        beat.pace = (beat.pace * 1.4).min(2.2);
        beat.pause *= 0.3;
        changes.push("faster".to_owned());
    }
    if has(&["slower", "slowly", "slow"]) && !has(&["hesitant", "hesitate"]) {
        beat.pace = (beat.pace * 0.7).max(0.3);
        changes.push("slower".to_owned());
    }
    if has(&["angry", "tense", "furious", "upset"]) {
        beat.tension = beat.tension.max(0.85);
        changes.push("more held in".to_owned());
    }
    if has(&["calm", "relaxed", "easy", "loose"]) {
        beat.tension = beat.tension.min(0.15);
        changes.push("looser".to_owned());
    }
    let after = |keys: &[&str]| -> Option<String> {
        for key in keys {
            if let Some(at) = said.find(key) {
                return Some(said[at + key.len()..].to_owned());
            }
        }
        None
    };
    // "cross to the window", "go to the door", "walk over to the table".
    if let Some(rest) = after(&["cross to ", "go to ", "walk to ", "move to ", "over to ", "head to ", "back to "]) {
        if let Some(mark) = matched(&rest, marks) {
            beat.go_to = mark.clone();
            changes.push(format!("goes to {mark}"));
        }
    }
    // "look at Lucia", "glance at the door".
    if let Some(rest) = after(&["look at ", "glance at ", "looks at ", "eyes on ", "toward ", "towards "]) {
        if let Some(name) = matched(&rest, names).or_else(|| matched(&rest, marks)) {
            beat.glance = name.clone();
            beat.gaze = name.clone();
            changes.push(format!("looks at {name}"));
        } else if rest.starts_with("camera") || rest.starts_with("me") || rest.starts_with("the camera") {
            beat.gaze = "camera".to_owned();
            changes.push("looks at the camera".to_owned());
        }
    }
    if has(&["stop", "stay", "hold"]) && !has(&["stops"]) && after(&["cross to ", "go to ", "walk to "]).is_none() {
        beat.go_to.clear();
        changes.push("stays where they are".to_owned());
    }
    actor.notes.push(words.trim().to_owned());
    if !changes.is_empty() {
        beat.take = beat.take.wrapping_add(1);
        actor.state.heard = true;
    }
    Noted { changes }
}

/// The name among `names` that the start of `rest` means.
fn matched<'a>(rest: &str, names: &'a [String]) -> Option<&'a String> {
    let rest = rest.trim().trim_start_matches("the ").trim();
    let first: String = rest.split(|c: char| !c.is_alphanumeric() && c != ' ').next().unwrap_or("").to_owned();
    names
        .iter()
        .filter(|name| {
            let name = name.to_lowercase();
            first.starts_with(&name) || name.starts_with(first.split(' ').next().unwrap_or("")) && !first.is_empty()
        })
        .max_by_key(|name| name.len())
}

/// One actor in one frame of a take.
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    pub entity: Entity,
    pub translation: Vec3,
    pub rotation: Quat,
    pub clip: String,
    pub clip_time: f32,
    pub speed: f32,
    pub head: (f32, f32),
    pub saying: String,
    pub intent: String,
}

/// One take: what each actor did, frame by frame, and the notes and beats given during it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Take {
    /// Its number: 1 for the first.
    pub number: u32,
    /// Each frame: the seconds into the take, and every actor then.
    pub frames: Vec<(f32, Vec<Pose>)>,
    /// What was said and given during it: seconds in, the actor, and the note or beat.
    pub log: Vec<(f32, String, String)>,
}

impl Take {
    /// How long it ran, in seconds.
    pub fn seconds(&self) -> f32 {
        self.frames.last().map_or(0.0, |(t, _)| *t)
    }
}

/// The takes of the scene: the one being recorded, those kept, and the one playing back.
#[derive(Default)]
pub struct Takes {
    pub recording: Option<Take>,
    pub kept: Vec<Take>,
    /// The take playing back (by its place in `kept`) and how far in it is.
    pub playing: Option<(usize, f32)>,
    /// When the take being recorded began, in game seconds: its first frame.
    started: Option<f32>,
}

impl Takes {
    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Begins recording a take, numbered after the last.
    pub fn start(&mut self, now: f32) -> u32 {
        let number = self.kept.last().map_or(0, |take| take.number) + 1;
        self.playing = None;
        self.recording = Some(Take { number, ..Default::default() });
        self.started = None;
        let _ = now;
        number
    }

    /// Ends the take being recorded and keeps it.
    pub fn stop(&mut self) -> Option<&Take> {
        let take = self.recording.take()?;
        self.kept.push(take);
        self.kept.last()
    }

    /// Notes what was given during the take being recorded.
    pub fn log(&mut self, now: f32, actor: &str, what: impl Into<String>) {
        let started = self.started.unwrap_or(now);
        if let Some(take) = &mut self.recording {
            take.log.push(((now - started).max(0.0), actor.to_owned(), what.into()));
        }
    }

    /// Plays back a kept take, by its number, from its start.
    pub fn play(&mut self, number: u32) -> Result<&Take, String> {
        let at = self.kept.iter().position(|take| take.number == number).ok_or_else(|| format!("there is no take {number}"))?;
        self.recording = None;
        self.playing = Some((at, 0.0));
        Ok(&self.kept[at])
    }
}

/// Records each frame of the take being recorded: every actor's place, clip and head.
pub fn record_take(world: &mut World) {
    let Some(now) = world.get_resource::<Time>().map(Time::elapsed_secs) else { return };
    if world.get_resource::<Takes>().is_none_or(|takes| takes.recording.is_none()) {
        return;
    }
    let poses: Vec<Pose> = world
        .query::<(Entity, &Actor, &Transform, Option<&Animator>)>()
        .iter()
        .map(|(entity, actor, transform, animator)| Pose {
            entity,
            translation: transform.translation,
            rotation: transform.rotation,
            clip: animator.map_or_else(String::new, |a| a.playing().to_owned()),
            clip_time: animator.map_or(0.0, Animator::time),
            speed: animator.map_or(1.0, |a| a.speed),
            head: actor.head(),
            saying: actor.saying.clone(),
            intent: actor.intent.clone(),
        })
        .collect();
    let takes = world.resource_mut::<Takes>();
    let started = *takes.started.get_or_insert(now);
    if let Some(take) = &mut takes.recording {
        take.frames.push(((now - started).max(0.0), poses));
    }
}

/// Plays back the take that is playing: each actor put where it was, playing what it played,
/// looking as it looked, at the same seconds into the take.
pub fn play_take(world: &mut World) {
    let dt = world.get_resource::<Time>().map_or(0.0, Time::delta_secs);
    let Some((at, t)) = world.get_resource::<Takes>().and_then(|takes| takes.playing) else { return };
    let Some(take) = world.get_resource::<Takes>().and_then(|takes| takes.kept.get(at).cloned()) else { return };
    let Some(frame) = take.frames.iter().rposition(|(when, _)| *when <= t + 1e-4).or(if take.frames.is_empty() { None } else { Some(0) }) else {
        world.resource_mut::<Takes>().playing = None;
        return;
    };
    for pose in &take.frames[frame].1 {
        if let Some(transform) = world.get_mut::<Transform>(pose.entity) {
            transform.translation = pose.translation;
            transform.rotation = pose.rotation;
        }
        // Put where the take had it, from outside the ticks: not blended back to where the last
        // tick left it.
        if let Some(between) = world.get_mut::<Interpolate>(pose.entity) {
            between.reset();
        }
        if let Some(playing) = world.get_mut::<Playing>(pose.entity) {
            if playing.clip != pose.clip && !pose.clip.is_empty() {
                playing.clip = pose.clip.clone();
            }
            playing.speed = pose.speed;
        }
        if let Some(animator) = world.get_mut::<Animator>(pose.entity) {
            if animator.playing() == pose.clip && (animator.time() - pose.clip_time).abs() > 0.05 {
                animator.seek(pose.clip_time);
            }
        }
        if let Some(actor) = world.get_mut::<Actor>(pose.entity) {
            actor.state.yaw = pose.head.0;
            actor.state.pitch = pose.head.1;
            actor.saying.clone_from(&pose.saying);
            actor.intent = format!("take {}: {}", take.number, pose.intent);
        }
    }
    let takes = world.resource_mut::<Takes>();
    let t = t + dt;
    takes.playing = if t > take.seconds() + 1e-4 { None } else { Some((at, t)) };
}

/// Actors, marks, beats and takes, and the systems that perform them.
pub struct ActorPlugin;

impl Plugin for ActorPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Mark>()
            .register_type::<Actor>()
            .register_type::<Beat>()
            .init_resource::<Takes>()
            .add_systems(Stage::Update, play_take)
            .add_systems(Stage::FixedUpdate, perform.before(crate::physics::STEP))
            .add_systems(Stage::Last, (look, record_take));
    }
}

/// The names of the scene's marks and actors, as given, for [`note`].
pub fn names(world: &mut World) -> (Vec<String>, Vec<String>) {
    let mut marks = Vec::new();
    let mut actors = Vec::new();
    for (name, mark, actor) in world.query::<(&Name, Option<&Mark>, Option<&Actor>)>().iter() {
        if mark.is_some() {
            marks.push(name.0.clone());
        }
        if actor.is_some() {
            actors.push(name.0.clone());
        }
    }
    marks.sort();
    actors.sort();
    (marks, actors)
}

/// The actor an entity's name or a note's first words name: "Marcus, slower" is for Marcus.
pub fn addressed(world: &mut World, words: &str) -> Option<Entity> {
    let said = words.to_lowercase();
    let mut found: Vec<(usize, Entity)> = world
        .query::<(Entity, &Name, &Actor)>()
        .iter()
        .filter_map(|(entity, name, _)| {
            let name = name.0.to_lowercase();
            let first = name.split_whitespace().next().unwrap_or(&name).to_owned();
            said.split(|c: char| !c.is_alphanumeric()).position(|word| word == first || word == name).map(|at| (at, entity))
        })
        .collect();
    found.sort_by_key(|(at, _)| *at);
    found.first().map(|(_, entity)| *entity)
}

/// The debug connection's commands for actors (and so their MCP tools, `mira_actors` and
/// the rest): `None` for a command that isn't one of them.
pub(crate) fn command(app: &mut App, name: &str, request: &crate::reflect::Value) -> Option<Result<crate::reflect::Value, String>> {
    Some(match name {
        "actors" => Ok(seen(&mut app.world)),
        "actor_beat" => set_beat(app, request),
        "actor_note" => give_note(app, request),
        "take" => take(app, request),
        _ => return None,
    })
}

use crate::reflect::{Reflect, Value};

fn fields(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Map(fields.into_iter().map(|(key, value)| (key.to_owned(), value)).collect())
}

fn xyz(v: Vec3) -> Value {
    Value::List(vec![Value::Float(f64::from(v.x)), Value::Float(f64::from(v.y)), Value::Float(f64::from(v.z))])
}

/// Every actor and mark, as an agent is told of them.
fn seen(world: &mut World) -> Value {
    let mut actors = Vec::new();
    let mut marks = Vec::new();
    for (entity, name, transform, actor, beat, mark) in world.query::<(Entity, Option<&Name>, &Transform, Option<&Actor>, Option<&Beat>, Option<&Mark>)>().iter() {
        let name = name.map_or_else(String::new, |name| name.0.clone());
        if let Some(actor) = actor {
            actors.push(fields([
                ("entity", Value::Int(entity.to_bits() as i64)),
                ("name", Value::Text(name.clone())),
                ("character", Value::Text(actor.character.clone())),
                ("doing", Value::Text(actor.intent.clone())),
                ("phase", Value::Text(actor.phase().to_owned())),
                ("saying", Value::Text(actor.saying.clone())),
                ("at", xyz(transform.translation)),
                ("beat", beat.map_or(Value::Null, Reflect::to_value)),
                ("notes", Value::List(actor.notes.iter().cloned().map(Value::Text).collect())),
            ]));
        }
        if let Some(mark) = mark {
            let facing = transform.rotation.mul_vec3(Vec3::Z);
            marks.push(fields([
                ("name", Value::Text(name)),
                ("note", Value::Text(mark.note.clone())),
                ("at", xyz(transform.translation)),
                ("facing", xyz(facing)),
            ]));
        }
    }
    let by_name = |value: &Value| value.field("name").and_then(|name| if let Value::Text(name) = name { Some(name.clone()) } else { None }).unwrap_or_default();
    actors.sort_by_key(by_name);
    marks.sort_by_key(by_name);
    let takes = world.get_resource::<Takes>().map_or(Value::Null, |takes| {
        fields([
            ("recording", takes.recording.as_ref().map_or(Value::Null, |take| Value::Int(i64::from(take.number)))),
            ("playing", takes.playing.map_or(Value::Null, |(at, _)| Value::Int(i64::from(takes.kept[at].number)))),
            ("kept", Value::List(takes.kept.iter().map(take_seen).collect())),
        ])
    });
    fields([("actors", Value::List(actors)), ("marks", Value::List(marks)), ("takes", takes)])
}

fn take_seen(take: &Take) -> Value {
    fields([
        ("number", Value::Int(i64::from(take.number))),
        ("seconds", Value::Float(f64::from(take.seconds()))),
        ("frames", Value::Int(take.frames.len() as i64)),
        (
            "given",
            Value::List(
                take.log
                    .iter()
                    .map(|(at, actor, what)| fields([("at", Value::Float(f64::from(*at))), ("actor", Value::Text(actor.clone())), ("what", Value::Text(what.clone()))]))
                    .collect(),
            ),
        ),
    ])
}

/// The actor a request names (`actor`: its name or its entity's number).
fn the_actor(world: &mut World, request: &Value) -> Result<(Entity, String), String> {
    let wanted = request.field("actor").ok_or("this needs `actor`: an actor's name or entity number")?;
    let found: Vec<(Entity, String)> = world
        .query::<(Entity, Option<&Name>, &Actor)>()
        .iter()
        .map(|(entity, name, _)| (entity, name.map_or_else(String::new, |name| name.0.clone())))
        .collect();
    let hit = match wanted {
        Value::Int(bits) => found.iter().find(|(entity, _)| entity.to_bits() == *bits as u64),
        Value::Entity(bits) => found.iter().find(|(entity, _)| entity.to_bits() == *bits),
        Value::Text(name) => found.iter().find(|(_, n)| n.eq_ignore_ascii_case(name.trim())),
        _ => return Err("`actor` is a name or an entity's number".to_owned()),
    };
    hit.cloned().ok_or_else(|| {
        let mut names: Vec<&str> = found.iter().map(|(_, name)| name.as_str()).collect();
        names.sort_unstable();
        format!("no actor is {}; the actors are: {}", wanted_words(wanted), if names.is_empty() { "none".to_owned() } else { names.join(", ") })
    })
}

fn wanted_words(value: &Value) -> String {
    match value {
        Value::Text(text) => format!("`{text}`"),
        other => format!("{other:?}"),
    }
}

/// A new beat for an actor: the fields given, over the beat it has. It starts on it from
/// where it stands, and the notes waiting for its agent are taken as read.
fn set_beat(app: &mut App, request: &Value) -> Result<Value, String> {
    let (entity, name) = the_actor(&mut app.world, request)?;
    let given = match request.field("beat") {
        Some(Value::Map(given)) => given.clone(),
        Some(_) => return Err("`beat` is an object of the fields to change, as {\"go_to\": \"window\", \"pace\": 0.6}".to_owned()),
        None => return Err("this needs `beat`: an object of the fields to change".to_owned()),
    };
    let fresh = matches!(request.field("fresh"), Some(Value::Bool(true)));
    let now = if fresh { Beat::default() } else { app.world.get::<Beat>(entity).cloned().unwrap_or_default() };
    let Value::Map(mut merged) = now.to_value() else { return Err("a beat that can't be read".to_owned()) };
    let known: Vec<String> = merged.iter().map(|(key, _)| key.clone()).collect();
    for (key, value) in given {
        if key == "take" {
            continue;
        }
        let Some(slot) = merged.iter_mut().find(|(k, _)| *k == key) else {
            return Err(format!("a beat has no `{key}`; it has {}", known.join(", ")));
        };
        slot.1 = value;
    }
    let mut beat = Beat::from_value(&Value::Map(merged)).map_err(|err| format!("{err}"))?;
    beat.take = now.take.wrapping_add(1);
    let (marks, actors) = names(&mut app.world);
    let unknown = |word: &str| {
        let w = word.trim().to_lowercase();
        !w.is_empty()
            && !["camera", "director", "me", "floor", "down", "ground"].contains(&w.as_str())
            && !marks.iter().chain(&actors).any(|name| name.to_lowercase() == w || name.to_lowercase().contains(w.trim_start_matches("the ")))
    };
    if unknown(&beat.go_to) && !beat.go_to.is_empty() {
        return Err(format!("there is no mark `{}`; the marks are: {}", beat.go_to, marks.join(", ")));
    }
    let mut warnings = Vec::new();
    for (field, word) in [("glance", &beat.glance), ("gaze", &beat.gaze), ("face", &beat.face)] {
        if unknown(word) {
            warnings.push(Value::Text(format!("`{field}`: nothing is called `{word}`, so it looks ahead")));
        }
    }
    if !["", "arrive", "now", "after_pause"].contains(&beat.line_when.as_str()) {
        return Err("`line_when` is arrive, now or after_pause".to_owned());
    }
    let now_secs = app.world.get_resource::<Time>().map_or(0.0, Time::elapsed_secs);
    if let Some(takes) = app.world.get_resource_mut::<Takes>() {
        takes.log(now_secs, &name, format!("beat: {}", crate::reflect::json::to_string(&beat.to_value())));
    }
    if let Some(actor) = app.world.get_mut::<Actor>(entity) {
        actor.notes.clear();
    }
    let told = beat.to_value();
    app.world.insert(entity, beat);
    Ok(fields([("actor", Value::Text(name)), ("beat", told), ("warnings", Value::List(warnings))]))
}

/// A direction note: what it changed at once, for whom.
fn give_note(app: &mut App, request: &Value) -> Result<Value, String> {
    let words = match request.field("note") {
        Some(Value::Text(words)) if !words.trim().is_empty() => words.clone(),
        _ => return Err("this needs `note`: the direction, in words".to_owned()),
    };
    let entity = if request.field("actor").is_some() {
        the_actor(&mut app.world, request)?.0
    } else {
        addressed(&mut app.world, &words).ok_or("the note names no actor: give `actor`, or start the note with their name")?
    };
    let name = app.world.get::<Name>(entity).map_or_else(String::new, |name| name.0.clone());
    let (marks, actors) = names(&mut app.world);
    let mut actor = app.world.get::<Actor>(entity).cloned().ok_or("not an actor")?;
    let mut beat = app.world.get::<Beat>(entity).cloned().unwrap_or_default();
    let noted = note(&mut actor, &mut beat, &words, &marks, &actors);
    let now_secs = app.world.get_resource::<Time>().map_or(0.0, Time::elapsed_secs);
    if let Some(takes) = app.world.get_resource_mut::<Takes>() {
        takes.log(now_secs, &name, format!("note: {words}"));
    }
    let told = beat.to_value();
    app.world.insert(entity, (actor, beat));
    Ok(fields([
        ("actor", Value::Text(name)),
        ("changed", Value::List(noted.changes.into_iter().map(Value::Text).collect())),
        ("beat", told),
    ]))
}

/// Takes: begun, ended, played back or listed.
fn take(app: &mut App, request: &Value) -> Result<Value, String> {
    let action = match request.field("action") {
        Some(Value::Text(action)) => action.clone(),
        None => "list".to_owned(),
        Some(_) => return Err("`action` is start, stop, play or list".to_owned()),
    };
    let now = app.world.get_resource::<Time>().map_or(0.0, Time::elapsed_secs);
    let takes = app.world.get_resource_mut::<Takes>().ok_or("this game has no takes (no ActorPlugin)")?;
    match action.as_str() {
        "start" | "action" | "record" => {
            if let Some(take) = takes.recording.take() {
                takes.kept.push(take);
            }
            let number = takes.start(now);
            Ok(fields([("recording", Value::Int(i64::from(number)))]))
        }
        "stop" | "cut" => takes.stop().map(take_seen).ok_or_else(|| "no take is being recorded".to_owned()),
        "play" => {
            let number = match request.field("number") {
                Some(value) => value.as_f64().ok_or("`number` is a take's number")? as u32,
                None => takes.kept.last().map(|take| take.number).ok_or("there are no takes to play")?,
            };
            takes.play(number).map(take_seen)
        }
        "list" => Ok(Value::List(takes.kept.iter().map(take_seen).collect())),
        other => Err(format!("`{other}` is not an action: start, stop, play or list")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;

    /// A room with three marks (the door, the table, the window facing out along +x) and two
    /// actors, stepped at 20 ms a frame.
    fn room() -> (App, Entity, Entity) {
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(crate::transform::TransformPlugin).add_plugins(ActorPlugin);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(20)));
        app.world.spawn((Name::new("door"), Mark::default(), Transform::from_xyz(0.0, 0.0, 0.0)));
        app.world.spawn((Name::new("table"), Mark::default(), Transform::from_xyz(2.0, 0.0, 2.0)));
        app.world.spawn((
            Name::new("window"),
            Mark { note: "looking out".to_owned() },
            Transform::from_xyz(4.0, 0.0, 0.0).with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)),
        ));
        let marcus = app.world.spawn((
            Name::new("Marcus"),
            Actor::new("A senator who has been asked to betray a friend.").with_walk_speed(1.3),
            Beat::default(),
            Transform::from_xyz(0.0, 0.0, 0.0),
        ));
        let lucia = app.world.spawn((Name::new("Lucia"), Actor::default().with_walk_speed(1.1), Beat::default(), Transform::from_xyz(2.0, 0.0, 3.0)));
        (app, marcus, lucia)
    }

    fn at(app: &App, entity: Entity) -> Vec3 {
        app.world.get::<Transform>(entity).unwrap().translation
    }

    fn run(app: &mut App, seconds: f32) {
        for _ in 0..(seconds / 0.02).round() as usize {
            app.update();
        }
    }


    fn ask(app: &mut App, line: &str) -> crate::reflect::Value {
        let answer = crate::remote::respond(app, line);
        crate::reflect::json::parse(&answer).unwrap()
    }

    #[test]
    fn agents_direct_actors_through_the_debug_connection() {
        let (mut app, marcus, _) = room();
        app.update();
        let told = ask(&mut app, r#"{"cmd": "actors"}"#);
        let text = crate::reflect::json::to_string(&told);
        assert!(text.contains("Marcus") && text.contains("Lucia") && text.contains("window") && text.contains("looking out"), "{text}");
        // A beat by name, only the fields changed.
        let set = ask(&mut app, r#"{"cmd": "actor_beat", "actor": "marcus", "beat": {"go_to": "window", "pace": 0.6, "gaze": "Lucia"}}"#);
        assert!(crate::reflect::json::to_string(&set).contains("\"ok\""), "{set:?}");
        let beat = app.world.get::<Beat>(marcus).unwrap();
        assert_eq!((beat.go_to.as_str(), beat.pace, beat.gaze.as_str()), ("window", 0.6, "Lucia"));
        // Refused, and said why: a mark that isn't there, a field a beat hasn't, nobody.
        for (line, why) in [
            (r#"{"cmd": "actor_beat", "actor": "Marcus", "beat": {"go_to": "balcony"}}"#, "the marks are: door, table, window"),
            (r#"{"cmd": "actor_beat", "actor": "Marcus", "beat": {"speed": 2}}"#, "a beat has no `speed`"),
            (r#"{"cmd": "actor_beat", "actor": "Brutus", "beat": {}}"#, "the actors are: Lucia, Marcus"),
            (r#"{"cmd": "actor_note", "note": "everyone, from the top"}"#, "names no actor"),
        ] {
            let said = crate::remote::respond(&mut app, line);
            assert!(said.contains(why), "{line}: {said}");
        }
        // A note names its actor; it changes the beat at once and waits for the agent.
        let noted = crate::reflect::json::to_string(&ask(&mut app, r#"{"cmd": "actor_note", "note": "Marcus, faster, look at the camera"}"#));
        assert!(noted.contains("faster"), "{noted}");
        assert_eq!(app.world.get::<Actor>(marcus).unwrap().notes.len(), 1);
        // Writing a beat takes the notes as read.
        ask(&mut app, r#"{"cmd": "actor_beat", "actor": "Marcus", "beat": {"pace": 1.2}}"#);
        assert!(app.world.get::<Actor>(marcus).unwrap().notes.is_empty());
        // A take, recorded and kept.
        ask(&mut app, r#"{"cmd": "take", "action": "start"}"#);
        run(&mut app, 1.0);
        ask(&mut app, r#"{"cmd": "actor_note", "note": "Lucia, cross to the door"}"#);
        run(&mut app, 1.0);
        let cut = crate::reflect::json::to_string(&ask(&mut app, r#"{"cmd": "take", "action": "stop"}"#));
        assert!(cut.contains("\"number\": 1") || cut.contains("\"number\":1"), "{cut}");
        assert!(cut.contains("Lucia, cross to the door"), "the note is in the take: {cut}");
        let played = crate::reflect::json::to_string(&ask(&mut app, r#"{"cmd": "take", "action": "play"}"#));
        assert!(played.contains("number"), "{played}");
        assert!(app.world.resource::<Takes>().is_playing());
    }

    #[test]
    fn an_actor_walks_round_what_a_nav_grid_says_is_in_the_way() {
        let (mut app, marcus, _) = room();
        // A table between the door and the window: from x 1.5 to 2.5 across the whole way.
        let mut grid = crate::nav::NavGrid::flat(Vec2::new(-2.0, -3.0), 0.25, 32, 28, 0.0);
        for x in 0..32 {
            for z in 0..28 {
                let middle = grid.middle((x, z));
                if (1.2..2.8).contains(&middle.x) && (-1.5..1.0).contains(&middle.z) {
                    grid.set((x, z), None);
                }
            }
        }
        app.world.insert_resource(grid);
        app.world.insert(marcus, Beat::go_to("window"));
        let mut deepest = 0.0f32;
        for _ in 0..600 {
            app.update();
            let p = at(&app, marcus);
            if (1.2..2.8).contains(&p.x) {
                deepest = deepest.max(1.0 - p.z.min(1.0)).max(if p.z < 1.0 && p.z > -1.5 { 9.0 } else { 0.0 });
            }
        }
        assert!(deepest < 9.0, "it never walked through the table");
        assert!(at(&app, marcus).distance(Vec3::new(4.0, 0.0, 0.0)) < ON_MARK, "and got there: {}", at(&app, marcus));
    }

    #[test]
    fn an_actor_walks_to_its_mark_and_turns_the_way_it_faces() {
        let (mut app, marcus, _) = room();
        app.world.insert(marcus, Beat::go_to("window"));
        run(&mut app, 6.0);
        let there = at(&app, marcus);
        assert!(there.distance(Vec3::new(4.0, 0.0, 0.0)) < ON_MARK, "{there}");
        let facing = app.world.get::<Transform>(marcus).unwrap().rotation.mul_vec3(Vec3::Z);
        assert!(facing.dot(Vec3::X) > 0.99, "faces out of the window: {facing}");
        let actor = app.world.get::<Actor>(marcus).unwrap();
        assert_eq!(actor.phase(), "there");
        assert_eq!(actor.intent, "at window");
    }

    #[test]
    fn a_slower_beat_with_a_pause_and_stops_takes_longer_and_stops_on_the_way() {
        let (mut quick, marcus, _) = room();
        quick.world.insert(marcus, Beat::go_to("window"));
        let (mut slow, slow_marcus, _) = room();
        slow.world.insert(slow_marcus, Beat { pace: 0.6, pause: 1.0, stops: 1, ..Beat::go_to("window") });
        let mut stopped = false;
        let (mut quick_arrived, mut slow_arrived) = (None, None);
        for frame in 0..800 {
            quick.update();
            slow.update();
            if quick_arrived.is_none() && quick.world.get::<Actor>(marcus).unwrap().phase() == "there" {
                quick_arrived = Some(frame);
            }
            let phase = slow.world.get::<Actor>(slow_marcus).unwrap().phase();
            stopped |= phase == "hesitating";
            if slow_arrived.is_none() && phase == "there" {
                slow_arrived = Some(frame);
            }
        }
        assert!(stopped, "it stopped on the way");
        let (quick_arrived, slow_arrived) = (quick_arrived.unwrap(), slow_arrived.unwrap());
        assert!(slow_arrived as f32 > quick_arrived as f32 * 1.5, "{quick_arrived} frames against {slow_arrived}");
    }

    #[test]
    fn a_note_changes_the_beat_at_once_and_is_kept_for_the_agent() {
        let (mut app, marcus, _) = room();
        app.world.insert(marcus, Beat::go_to("table"));
        run(&mut app, 0.4);
        let (marks, actors) = names(&mut app.world);
        let mut actor = app.world.get::<Actor>(marcus).unwrap().clone();
        let mut beat = app.world.get::<Beat>(marcus).unwrap().clone();
        let before = beat.take;
        let noted = note(&mut actor, &mut beat, "Marcus, more hesitant, cross to the window and look at Lucia", &marks, &actors);
        assert!(!noted.changes.is_empty());
        assert_eq!(beat.go_to, "window");
        assert_eq!(beat.gaze, "Lucia");
        assert!(beat.pace < 1.0 && beat.stops >= 1 && beat.tension >= 0.7, "{beat:?}");
        assert_ne!(beat.take, before, "a new beat, so the actor starts on it");
        assert_eq!(actor.notes, ["Marcus, more hesitant, cross to the window and look at Lucia"]);
        app.world.insert(marcus, (actor, beat));
        app.update();
        // It looks up as it hears, before going on.
        assert_eq!(app.world.get::<Actor>(marcus).unwrap().phase(), "listening");
        run(&mut app, 12.0);
        assert!(at(&app, marcus).distance(Vec3::new(4.0, 0.0, 0.0)) < ON_MARK);
        assert_eq!(addressed(&mut app.world, "Marcus, slower"), Some(marcus));
        assert_eq!(addressed(&mut app.world, "everyone, from the top"), None);
    }

    #[test]
    fn notes_it_does_not_know_change_nothing_but_are_still_kept() {
        let (mut app, marcus, _) = room();
        let (marks, actors) = names(&mut app.world);
        let mut actor = app.world.get::<Actor>(marcus).unwrap().clone();
        let mut beat = Beat::go_to("door");
        let was = beat.clone();
        let noted = note(&mut actor, &mut beat, "like he's remembering his father", &marks, &actors);
        assert!(noted.changes.is_empty());
        assert_eq!(beat, was);
        assert_eq!(actor.notes.len(), 1);
    }

    #[test]
    fn a_line_is_said_on_arriving_and_then_ends() {
        let (mut app, marcus, _) = room();
        app.world.insert(marcus, Beat { line: "I can't.".to_owned(), face: "Lucia".to_owned(), ..Beat::go_to("table") });
        let mut heard = false;
        for _ in 0..400 {
            app.update();
            let actor = app.world.get::<Actor>(marcus).unwrap();
            if actor.saying == "I can't." {
                heard = true;
                assert!(actor.intent.starts_with("saying"));
            }
        }
        assert!(heard);
        assert!(app.world.get::<Actor>(marcus).unwrap().saying.is_empty(), "the line ends");
    }

    #[test]
    fn a_take_plays_back_frame_for_frame_as_it_was_recorded() {
        let (mut app, marcus, lucia) = room();
        let now = app.world.resource::<Time>().elapsed_secs();
        assert_eq!(app.world.resource_mut::<Takes>().start(now), 1);
        app.world.insert(marcus, Beat { pace: 0.7, stops: 1, ..Beat::go_to("window") });
        app.world.insert(lucia, Beat { pause: 0.5, ..Beat::go_to("door") });
        let mut seen = Vec::new();
        for _ in 0..300 {
            app.update();
            seen.push((at(&app, marcus), at(&app, lucia)));
        }
        let take = app.world.resource_mut::<Takes>().stop().unwrap().clone();
        assert_eq!(take.number, 1);
        assert_eq!(take.frames.len(), 300);
        // Move them away, and play it back: each frame where it was.
        app.world.insert(marcus, (Transform::from_xyz(-5.0, 0.0, -5.0), Beat::go_to("door")));
        app.world.resource_mut::<Takes>().play(1).unwrap();
        for (frame, (m, l)) in seen.iter().enumerate() {
            app.update();
            assert_eq!(at(&app, marcus), *m, "Marcus in frame {frame}");
            assert_eq!(at(&app, lucia), *l, "Lucia in frame {frame}");
        }
        // Played out, the actors are theirs again.
        app.update();
        app.update();
        assert!(!app.world.resource::<Takes>().is_playing());
    }
}
