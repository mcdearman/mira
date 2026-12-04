//! An animation graph: the states an animated model can be in (standing, walking, running,
//! jumping), what it plays in each, and when it goes from one to another, as plain data that a
//! scene saves, the engine app shows and an agent can read and change.
//!
//! A state plays one clip, or blends several by a number (a blend tree in one dimension: a
//! walk at 1 and a run at 4, blended by the character's speed), or by two (in two
//! dimensions: walks forward, back and to each side, blended by how fast the character goes
//! forward and sideways), keeping their steps in time.
//! A transition goes from a state (or from any) to another when a [signal](crate::signal) is
//! true, optionally only once enough of the state has played, cross-fading over `fade`
//! seconds. So what drives the animation is the game's own rules: `player.speed`,
//! `player.on_ground`, `player.jumped`.
//!
//! ```
//! use mira::render::{AnimationGraph, AnimationState, AnimationTransition, BlendPoint};
//! let graph = AnimationGraph::new("ground")
//!     .with_state(AnimationState::blend("ground", "player.speed", [(0.0, "Idle"), (1.5, "Walk"), (4.0, "Run")]))
//!     .with_state(AnimationState::clip("air", "Jump"))
//!     .with_transition(AnimationTransition::new("ground", "air", "player.airborne").with_fade(0.1))
//!     .with_transition(AnimationTransition::new("air", "ground", "player.on_ground"));
//! ```
//!
//! Put it beside a [`Model`](crate::asset_server::Model) (or any entity with an
//! [`Animator`]): the animator then plays what the graph says, and not a
//! [`Playing`](super::Playing). `state` says which state it is in, kept up to date; set it
//! and the graph goes there.
//!
//! With `root_motion` on, how the clips move the model's root bone over the ground moves the
//! entity instead (its `Transform`, turned and scaled as the entity is): a walk carries the
//! character exactly as far as its feet go, with no sliding, and the root stays over the
//! entity. Its rise and fall (a jump, a bob) stay in the pose.

use glam::{Quat, Vec3};

use super::animation::{AnimationClip, Animator};
use crate::{
    ecs::{Component, Entity, Local, Query, Res},
    reflect::Reflect,
    signal::Signals,
    time::Time,
    transform::{Interpolate, Transform},
};

/// What a state plays at one value of its blend.
#[derive(Clone, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.BlendPoint", default)]
pub struct BlendPoint {
    /// The value of the blend's signal at which this clip plays alone.
    pub at: f32,
    /// And the value of its second signal (`across`), in a blend of two.
    pub across: f32,
    pub clip: String,
}

/// One state of an [`AnimationGraph`].
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.AnimationState", default)]
pub struct AnimationState {
    pub name: String,
    /// The clip it plays, when it blends nothing.
    pub clip: String,
    /// The signal whose number blends `points`; empty to play `clip`.
    pub blend: String,
    /// A second signal, for a blend in two dimensions: each point is then at a value of both.
    /// Empty for a blend in one.
    pub across: String,
    /// The clips it blends, each at a value of `blend` (and of `across`).
    pub points: Vec<BlendPoint>,
    /// How fast it plays: 1 as authored.
    pub speed: f32,
}

impl Default for AnimationState {
    fn default() -> Self {
        Self { name: String::new(), clip: String::new(), blend: String::new(), across: String::new(), points: Vec::new(), speed: 1.0 }
    }
}

impl AnimationState {
    /// A state that plays one clip.
    pub fn clip(name: &str, clip: &str) -> Self {
        Self { name: name.to_owned(), clip: clip.to_owned(), ..Default::default() }
    }

    /// A state that blends clips by the number a signal holds: each clip plays alone at its
    /// value, and between two values the two are blended.
    pub fn blend<'a>(name: &str, signal: &str, points: impl IntoIterator<Item = (f32, &'a str)>) -> Self {
        let points = points.into_iter().map(|(at, clip)| BlendPoint { at, across: 0.0, clip: clip.to_owned() }).collect();
        Self { name: name.to_owned(), blend: signal.to_owned(), points, ..Default::default() }
    }

    /// A state that blends clips by two signals' numbers: each clip plays alone at its point
    /// (a value of each), and between points they are blended, the nearer the more. Points
    /// may be anywhere: forward, back and to each side, say, with standing still between.
    pub fn blend_2d<'a>(name: &str, signal: &str, across: &str, points: impl IntoIterator<Item = (f32, f32, &'a str)>) -> Self {
        let points = points.into_iter().map(|(at, along, clip)| BlendPoint { at, across: along, clip: clip.to_owned() }).collect();
        Self { name: name.to_owned(), blend: signal.to_owned(), across: across.to_owned(), points, ..Default::default() }
    }

    pub fn with_speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }
}

/// When an [`AnimationGraph`] goes from one state to another.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.AnimationTransition", default)]
pub struct AnimationTransition {
    /// The state it goes from: empty, or `*`, for any.
    pub from: String,
    pub to: String,
    /// The signal that, true, makes it go.
    pub when: String,
    /// Seconds the two states are blended over.
    pub fade: f32,
    /// How much of the state must have played (as a part of its cycle, 0 to 1) before it may
    /// go: 0 for any time, 0.9 to finish a swing first.
    pub after: f32,
}

impl Default for AnimationTransition {
    fn default() -> Self {
        Self { from: String::new(), to: String::new(), when: String::new(), fade: 0.2, after: 0.0 }
    }
}

impl AnimationTransition {
    pub fn new(from: &str, to: &str, when: &str) -> Self {
        Self { from: from.to_owned(), to: to.to_owned(), when: when.to_owned(), ..Default::default() }
    }

    pub fn with_fade(mut self, fade: f32) -> Self {
        self.fade = fade;
        self
    }

    pub fn after(mut self, part: f32) -> Self {
        self.after = part;
        self
    }
}

/// The states of an animated entity and when it goes between them. See the module.
#[derive(Clone, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.AnimationGraph", default)]
pub struct AnimationGraph {
    pub states: Vec<AnimationState>,
    pub transitions: Vec<AnimationTransition>,
    /// The state it is in, kept up to date; set it and the graph goes there. Empty: the first.
    pub state: String,
    /// Whether the clips' movement of the root bone over the ground moves the entity instead.
    pub root_motion: bool,
    /// The bone that carries it: empty for the skeleton's first root.
    pub root_bone: String,
    /// With root motion, whether how the clips turn the root bone about the up axis turns the
    /// entity too (a turn on the spot, a walk around a bend) rather than staying in the pose.
    /// Off by default: most walks sway their hips a little, which would rock the entity.
    pub root_turn: bool,
    /// More state machines played over this one, each in order over all below it: an upper
    /// body that waves or aims while the legs walk.
    pub layers: Vec<AnimationLayer>,
    #[reflect(skip)]
    run: Run,
}

impl Component for AnimationGraph {}

/// A state machine of its own played over an [`AnimationGraph`]'s, on some of the bones or all.
///
/// It has states and transitions as the graph does, and shows over what is below it by
/// `weight` (or by the number a signal holds), only on the bones named and all below each.
/// `additive`, it adds how its clips move from their first frame to what is below, rather than
/// putting its pose in that one's place: a lean, a breath, a flinch, on top of whatever plays.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.AnimationLayer", default)]
pub struct AnimationLayer {
    pub name: String,
    pub states: Vec<AnimationState>,
    pub transitions: Vec<AnimationTransition>,
    /// The state it is in, kept up to date; set it and the layer goes there. Empty: the first.
    pub state: String,
    /// How much it shows, 0 to 1.
    pub weight: f32,
    /// A signal whose number (0 to 1) is its weight instead: empty for `weight`.
    pub weight_signal: String,
    /// The bones it plays on, each with every bone below it: empty for all of them. Only the
    /// first 4096 are read.
    pub bones: Vec<String>,
    /// Whether it adds to what is below instead of replacing it.
    pub additive: bool,
    #[reflect(skip)]
    run: Run,
}

impl Default for AnimationLayer {
    fn default() -> Self {
        Self {
            name: String::new(),
            states: Vec::new(),
            transitions: Vec::new(),
            state: String::new(),
            weight: 1.0,
            weight_signal: String::new(),
            bones: Vec::new(),
            additive: false,
            run: Run::default(),
        }
    }
}

impl AnimationLayer {
    /// A layer called `name` that starts in the state `start`, on every bone.
    pub fn new(name: &str, start: &str) -> Self {
        Self { name: name.to_owned(), state: start.to_owned(), ..Default::default() }
    }

    pub fn with_state(mut self, state: AnimationState) -> Self {
        self.states.push(state);
        self
    }

    pub fn with_transition(mut self, transition: AnimationTransition) -> Self {
        self.transitions.push(transition);
        self
    }

    /// Plays only on these bones, and every bone below each.
    pub fn on_bones<'a>(mut self, bones: impl IntoIterator<Item = &'a str>) -> Self {
        self.bones = bones.into_iter().map(str::to_owned).collect();
        self
    }

    pub fn with_weight(mut self, weight: f32) -> Self {
        self.weight = weight;
        self
    }

    /// Shows as much as the number `signal` holds, 0 to 1.
    pub fn weighted_by(mut self, signal: &str) -> Self {
        self.weight_signal = signal.to_owned();
        self
    }

    pub fn additive(mut self) -> Self {
        self.additive = true;
        self
    }

    /// How much it shows now.
    fn weight_now(&self, signals: Option<&Signals>) -> f32 {
        let weight = match self.weight_signal.is_empty() {
            true => self.weight,
            // Clamped before it is made an f32, so that a number too big for one is all of it.
            false => signals.map_or(0.0, |signals| signals.number(&self.weight_signal).clamp(0.0, 1.0) as f32),
        };
        // Not a number: none of it.
        if weight.is_nan() { 0.0 } else { weight.clamp(0.0, 1.0) }
    }

    /// Advances the layer by `dt` seconds and lays it over `pose`.
    fn lay(&mut self, dt: f32, signals: Option<&Signals>, animator: &Animator, pose: &mut [(Vec3, Quat, Vec3)]) {
        if self.states.is_empty() {
            return;
        }
        let weight = self.weight_now(signals);
        let mut machine = Machine { states: &self.states, transitions: &self.transitions, state: &mut self.state, run: &mut self.run };
        let played = machine.play(dt, signals, animator, &[], false, self.additive);
        if weight <= 0.0 {
            return;
        }
        let mask = mask_of(&self.bones, &animator.skeleton);
        let on = |node: usize| mask.as_ref().is_none_or(|mask| mask.get(node).copied().unwrap_or(false));
        match played.change {
            Some(change) => {
                for (node, (below, change)) in pose.iter_mut().zip(&change).enumerate() {
                    if !on(node) {
                        continue;
                    }
                    below.0 += change.0 * weight;
                    below.1 = (below.1 * Quat::IDENTITY.slerp(change.1, weight)).normalize();
                    below.2 *= Vec3::ONE.lerp(change.2, weight);
                }
            }
            None => {
                for (node, (below, layer)) in pose.iter_mut().zip(&played.pose).enumerate() {
                    if on(node) {
                        blend(std::slice::from_mut(below), std::slice::from_ref(layer), weight);
                    }
                }
            }
        }
    }
}

/// The most bone names a layer's `bones` are read for: more than any skeleton has.
const MOST_LAYER_BONES: usize = 4096;

/// Which bones a layer plays on: those named and every one below each, or all (`None`) if it
/// names none. A name the skeleton hasn't is no bone.
fn mask_of(bones: &[String], skeleton: &super::Skeleton) -> Option<Vec<bool>> {
    if bones.is_empty() {
        return None;
    }
    // Names past the most a layer is read for are not; each is looked up once.
    let wanted: std::collections::HashSet<&str> = bones.iter().take(MOST_LAYER_BONES).map(String::as_str).collect();
    let named: Vec<bool> = skeleton.names.iter().map(|name| wanted.contains(name.as_str())).collect();
    let nodes = skeleton.parents.len();
    let mask = (0..nodes)
        .map(|node| {
            let mut at = Some(node);
            // Up through its parents, as far as there are bones (a loop in them ends).
            for _ in 0..=nodes {
                match at {
                    Some(bone) if named.get(bone).copied().unwrap_or(false) => return true,
                    Some(bone) => at = skeleton.parents.get(bone).copied().flatten(),
                    None => return false,
                }
            }
            false
        })
        .collect();
    Some(mask)
}

/// Where the graph is in its states.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Run {
    /// The state it is in, by its place, once it has started.
    current: Option<usize>,
    /// How far through its cycle the state is, 0 to 1 (kept there as it loops, so that it
    /// loses nothing to rounding however long it plays).
    phase: f32,
    /// How much of the state has played, in cycles, either way: for a transition's `after`.
    /// Held at 2, which is past any `after`.
    played: f32,
    /// The state being faded from, and how far through its cycle that is.
    previous: Option<(usize, f32)>,
    faded: f32,
    fade: f32,
}

impl AnimationGraph {
    /// A graph that starts in the state `start`.
    pub fn new(start: &str) -> Self {
        Self { state: start.to_owned(), ..Default::default() }
    }

    pub fn with_state(mut self, state: AnimationState) -> Self {
        self.states.push(state);
        self
    }

    pub fn with_transition(mut self, transition: AnimationTransition) -> Self {
        self.transitions.push(transition);
        self
    }

    /// Plays `layer` over the states, and over the layers given before it.
    pub fn with_layer(mut self, layer: AnimationLayer) -> Self {
        self.layers.push(layer);
        self
    }

    pub fn with_root_motion(mut self, bone: &str) -> Self {
        self.root_motion = true;
        self.root_bone = bone.to_owned();
        self
    }

    /// With root motion, the clips' turns about the up axis turn the entity as well.
    pub fn with_root_turn(mut self) -> Self {
        self.root_turn = true;
        self
    }

    /// The bone root motion is taken from, if there is one: the one named, or else the
    /// highest bone a clip moves from place to place (a model's armature node above its hips is
    /// usually still, and the hips are what walk).
    fn root_of(&self, animator: &Animator) -> Option<usize> {
        let skeleton = &animator.skeleton;
        if !self.root_bone.is_empty() {
            return skeleton.names.iter().position(|name| *name == self.root_bone);
        }
        let depth = |mut node: usize| {
            let mut depth = 0;
            while let Some(parent) = skeleton.parents.get(node).copied().flatten() {
                node = parent;
                depth += 1;
                if depth > skeleton.parents.len() {
                    break;
                }
            }
            depth
        };
        (0..skeleton.parents.len())
            .filter(|&node| animator.clips.iter().any(|clip| clip.moves(node)))
            .min_by_key(|&node| depth(node))
            .or_else(|| skeleton.parents.iter().position(Option::is_none))
    }

    /// Advances the graph by `dt` seconds and poses the animator: the transitions whose
    /// signals are true are taken, and the state (and the one it is fading from) sampled, and
    /// then each layer's, over it.
    /// Returns how far the root bone went over the ground meanwhile, in the model's own
    /// space, with `root_motion` on (and nothing otherwise): for the entity to be moved by.
    /// Only the graph's own states move it; layers play in place. With `root_turn` on, use
    /// [`advance_turning`](Self::advance_turning), which says how far to turn it as well.
    pub fn advance(&mut self, dt: f32, signals: Option<&Signals>, animator: &mut Animator) -> Vec3 {
        self.advance_turning(dt, signals, animator).0
    }

    /// As [`advance`](Self::advance), and how much the root bone turned about the up axis
    /// meanwhile, with `root_turn` on as well (and no turn otherwise): for the entity to be
    /// turned by, after it is moved.
    pub fn advance_turning(&mut self, dt: f32, signals: Option<&Signals>, animator: &mut Animator) -> (Vec3, Quat) {
        let layered = self.layers.iter().any(|layer| !layer.states.is_empty());
        if (self.states.is_empty() && !layered) || animator.clips.is_empty() {
            return (Vec3::ZERO, Quat::IDENTITY);
        }
        // The root's way over the ground, taken out of the pose and given to the entity.
        let bones = animator.skeleton.rest.len();
        let root = (self.root_motion && !self.states.is_empty()).then(|| self.root_of(animator)).flatten().filter(|&root| root < bones);
        let chain = root.map(|root| chain_of(&animator.skeleton, root)).unwrap_or_default();
        let turning = self.root_turn && !chain.is_empty();
        let (mut pose, moved, turned) = match self.states.is_empty() {
            true => (animator.skeleton.rest.clone(), Vec3::ZERO, Quat::IDENTITY),
            false => {
                let mut machine = Machine { states: &self.states, transitions: &self.transitions, state: &mut self.state, run: &mut self.run };
                let played = machine.play(dt, signals, animator, &chain, turning, false);
                (played.pose, played.moved, played.turned)
            }
        };
        let resting = turned_in_model(&animator.skeleton.rest, &chain);
        let kept = (!chain.is_empty()).then(|| (model_space(&pose, &chain), heading(&pose, &chain, resting)));
        for layer in &mut self.layers {
            layer.lay(dt, signals, animator, &mut pose);
        }
        // Layers play in place: the root stays over the entity (and, turning, faces as it
        // does) whatever they do to it.
        let mut moved = moved;
        if let Some((at, facing)) = kept {
            pin(&mut pose, &chain, at);
            if turning {
                face(&mut pose, &chain, facing, resting);
                // The entity turns about its own origin; the root, pinned where it is, is to
                // turn on the spot: the entity is moved for it to stay put.
                let at = Vec3::new(at.x, 0.0, at.z);
                moved += at - turned * at;
            }
        }
        animator.pose = pose;
        animator.rebuild();
        (moved, turned)
    }
}

/// A state machine, the graph's own or a layer's, as it is played.
struct Machine<'a> {
    states: &'a [AnimationState],
    transitions: &'a [AnimationTransition],
    state: &'a mut String,
    run: &'a mut Run,
}

/// What a state machine played this frame.
struct Played {
    pose: Vec<(Vec3, Quat, Vec3)>,
    /// How each bone has moved from where the clips have it at their first frames: what an
    /// additive layer adds, each state's own, blended as the states are. Only when asked for.
    change: Option<Vec<(Vec3, Quat, Vec3)>>,
    /// How far the root went over the ground.
    moved: Vec3,
    /// How much it turned about the up axis.
    turned: Quat,
}

impl Machine<'_> {
    fn find(&self, name: &str) -> Option<usize> {
        self.states.iter().position(|state| state.name == name)
    }

    /// Goes to the state at `to`, blending over `fade` seconds.
    fn go(&mut self, to: usize, fade: f32) {
        if self.run.current == Some(to) {
            return;
        }
        self.run.previous = self.run.current.map(|from| (from, self.run.phase));
        self.run.current = Some(to);
        self.run.phase = 0.0;
        self.run.played = 0.0;
        self.run.faded = 0.0;
        self.run.fade = fade.max(0.0);
        *self.state = self.states[to].name.clone();
    }

    /// Advances by `dt` seconds: the transitions whose signals are true are taken, and the
    /// state (and the one it is fading from) sampled. `chain` is the root bone and those
    /// above it, for root motion (empty for none), turning the entity as well if `turning`;
    /// `additive` asks for the change too.
    fn play(&mut self, dt: f32, signals: Option<&Signals>, animator: &Animator, chain: &[usize], turning: bool, additive: bool) -> Played {
        // States taken away from outside since: what was playing is no longer there.
        let gone = |at: usize| at >= self.states.len();
        if self.run.current.is_some_and(gone) || self.run.previous.is_some_and(|(from, _)| gone(from)) {
            *self.run = Run::default();
        }
        // Started, or sent somewhere else from outside (a scene file, an agent).
        let asked = if self.state.is_empty() { Some(0) } else { self.find(self.state) };
        match (self.run.current, asked) {
            (None, _) => {
                let start = asked.unwrap_or(0);
                self.run.current = Some(start);
                *self.state = self.states[start].name.clone();
            }
            (Some(current), Some(asked)) if asked != current => self.go(asked, 0.2),
            _ => {}
        }
        let current = self.run.current.unwrap_or(0);
        // The first transition that may be taken, is.
        let truth = |name: &str| signals.is_some_and(|signals| signals.is_true(name));
        let taken = self.transitions.iter().find_map(|transition| {
            let from_here = transition.from.is_empty() || transition.from == "*" || transition.from == self.states[current].name;
            let to = self.find(&transition.to)?;
            // How much has played, forwards or (at a speed below nothing) backwards.
            (from_here && to != current && self.run.played >= transition.after && truth(&transition.when)).then_some((to, transition.fade))
        });
        if let Some((to, fade)) = taken {
            self.go(to, fade);
        }
        let current = self.run.current.unwrap_or(0);

        // On through the cycle, at the length of what the state plays now.
        let number = |name: &str| signals.map_or(0.0, |signals| signals.number(name) as f32);
        let weights = |state: &AnimationState| -> Vec<(usize, f32)> { weights_of(state, (number(&state.blend), number(&state.across)), animator) };
        let cycle = |at: &[(usize, f32)]| at.iter().map(|&(clip, w)| animator.clips[clip].duration * w).sum::<f32>().max(1e-3);
        let now = weights(&self.states[current]);
        let speed = |state: &AnimationState| if state.speed.is_finite() { state.speed } else { 1.0 };
        let step = dt * speed(&self.states[current]) / cycle(&now);
        let was = self.run.phase;
        self.run.phase = wrap(was + step);
        let laps = laps_between(was, step, self.run.phase);
        self.run.played = (self.run.played + step.abs()).min(2.0);
        let mut pose = pose_of(&now, self.run.phase, animator);
        let mut change = additive.then(|| change_of(&pose, &pose_of(&now, 0.0, animator)));
        let rooted = !chain.is_empty();
        let (mut moved, mut turned) = (Vec3::ZERO, Quat::IDENTITY);
        if rooted {
            (moved, turned) = root_went(&now, was, self.run.phase, laps, chain, animator, turning);
            pin(&mut pose, chain, root_at(&now, 0.0, chain, animator));
            if turning {
                face(&mut pose, chain, heading_at(&now, 0.0, chain, animator), turned_in_model(&animator.skeleton.rest, chain));
            }
        }
        if let Some((from, phase)) = self.run.previous {
            self.run.faded += dt;
            let w = if self.run.fade > 0.0 { (self.run.faded / self.run.fade).min(1.0) } else { 1.0 };
            if w >= 1.0 {
                self.run.previous = None;
            } else {
                let then = weights(&self.states[from]);
                // Played on at its own speed while it fades.
                let step = dt * speed(&self.states[from]) / cycle(&then);
                let phase_now = wrap(phase + step);
                let laps = laps_between(phase, step, phase_now);
                self.run.previous = Some((from, phase_now));
                let mut old = pose_of(&then, phase_now, animator);
                let w = w * w * (3.0 - 2.0 * w);
                if rooted {
                    pin(&mut old, chain, root_at(&then, 0.0, chain, animator));
                    if turning {
                        face(&mut old, chain, heading_at(&then, 0.0, chain, animator), turned_in_model(&animator.skeleton.rest, chain));
                    }
                    // Each state carries the entity as much as it is seen: no sliding as one
                    // fades into the other.
                    let (went, turn) = root_went(&then, phase, phase_now, laps, chain, animator, turning);
                    moved = moved * w + went * (1.0 - w);
                    turned = turn.slerp(turned, w).normalize();
                }
                if let Some(change) = &mut change {
                    blend(change, &change_of(&old, &pose_of(&then, 0.0, animator)), 1.0 - w);
                }
                blend(&mut pose, &old, 1.0 - w);
            }
        }
        Played { pose, change, moved, turned }
    }
}

/// How many ends of the cycle were gone through stepping from `was` by `step` to `now` (its
/// wrapped phase): as wrapping took them, so that a step a hair back from 0, kept at 0, goes
/// through none.
fn laps_between(was: f32, step: f32, now: f32) -> f32 {
    (was + step - now).round()
}

/// A phase kept within a cycle, 0 to 1.
fn wrap(phase: f32) -> f32 {
    let wrapped = phase.rem_euclid(1.0);
    // rem_euclid of a hair below 0 can come out as 1 itself.
    if wrapped >= 1.0 { 0.0 } else { wrapped }
}

/// The root bone and those above it, the root first.
fn chain_of(skeleton: &super::Skeleton, root: usize) -> Vec<usize> {
    let mut chain = vec![root];
    while let Some(parent) = skeleton.parents.get(*chain.last().unwrap_or(&root)).copied().flatten() {
        if chain.len() > skeleton.parents.len() {
            break;
        }
        chain.push(parent);
    }
    chain
}

/// Where the root bone is in the model's space a part `f` (0 to 1) of the way through the
/// clips, weighted: through every bone above it, as each is then.
fn root_at(weights: &[(usize, f32)], f: f32, chain: &[usize], animator: &Animator) -> Vec3 {
    let rest = &animator.skeleton.rest;
    let mut at = Vec3::ZERO;
    let mut total = 0.0;
    for &(clip, w) in weights.iter().filter(|(_, w)| *w > 0.0) {
        let clip = &animator.clips[clip];
        // Just short of the end, which the clip would read as its start again.
        let time = (f.clamp(0.0, 1.0) * clip.duration).min(clip.duration * (1.0 - 1e-5)).max(0.0);
        let mut point = Vec3::ZERO;
        for &node in chain {
            let (t, r, s) = clip.sample_node(node, time, rest[node]);
            point = t + r * (s * point);
        }
        at += point * w;
        total += w;
    }
    if total > 0.0 {
        at / total
    } else {
        chain.iter().fold(Vec3::ZERO, |point, &node| {
            let (t, r, s) = rest[node];
            t + r * (s * point)
        })
    }
}

/// How far the root bone went over the ground, in the model's space, from the phase `from`
/// to the phase `to` (each 0 to 1), through `laps` ends of the cycle between (each the whole
/// cycle's way again; less than none, played backwards).
fn root_moved(weights: &[(usize, f32)], from: f32, to: f32, laps: f32, chain: &[usize], animator: &Animator) -> Vec3 {
    let at = |phase: f32| root_at(weights, phase, chain, animator);
    let lap = if laps != 0.0 { (at(1.0) - at(0.0)) * laps } else { Vec3::ZERO };
    let moved = at(to) - at(from) + lap;
    Vec3::new(moved.x, 0.0, moved.z)
}

/// The most whole cycles a frame's root motion is worked through, one by one, when it turns.
const MOST_LAPS: usize = 256;

/// Its turn about the model's up axis alone: of a rotation in the model's space.
fn about_up(rotation: Quat) -> Quat {
    let twist = Quat::from_xyzw(0.0, rotation.y, 0.0, rotation.w);
    let length = twist.length();
    if length > 1e-6 && length.is_finite() { twist / length } else { Quat::IDENTITY }
}

/// The root bone's rotation in the model's space, as `pose` has it.
fn turned_in_model(pose: &[(Vec3, Quat, Vec3)], chain: &[usize]) -> Quat {
    chain.iter().fold(Quat::IDENTITY, |rotation, &node| pose[node].1 * rotation)
}

/// How far the root bone is turned about the up axis from how it rests, as `pose` has it.
/// Measured from its rest, not from no turn at all: a root that rests pointing down (hips
/// under a Blender armature) has no turn about the up axis of its own to read.
fn heading(pose: &[(Vec3, Quat, Vec3)], chain: &[usize], rest: Quat) -> Quat {
    about_up(turned_in_model(pose, chain) * rest.inverse())
}

/// Which way the root bone faces about the model's up axis a part `f` (0 to 1) of the way
/// through the clips, weighted.
fn heading_at(weights: &[(usize, f32)], f: f32, chain: &[usize], animator: &Animator) -> Quat {
    let rest = &animator.skeleton.rest;
    let resting = turned_in_model(rest, chain);
    let mut sum = glam::Vec4::ZERO;
    for &(clip, w) in weights.iter().filter(|(_, w)| *w > 0.0) {
        let clip = &animator.clips[clip];
        let time = (f.clamp(0.0, 1.0) * clip.duration).min(clip.duration * (1.0 - 1e-5)).max(0.0);
        let turned = chain.iter().fold(Quat::IDENTITY, |rotation, &node| clip.sample_node(node, time, rest[node]).1 * rotation);
        let facing = glam::Vec4::from(about_up(turned * resting.inverse()));
        // The same way, whichever sign of it.
        sum += if sum.dot(facing) < 0.0 { -facing } else { facing } * w;
    }
    let facing = Quat::from_vec4(sum);
    if facing.length() > 1e-6 { facing.normalize() } else { Quat::IDENTITY }
}

/// How far the root bone went over the ground, and how much it turned about the up axis
/// (with `turning`), in the model's space, from the phase `from` to the phase `to` through
/// `laps` ends of the cycle between. Turning, each stretch of the way is turned as far as the
/// entity has turned by then: a walk around a bend goes around it.
fn root_went(weights: &[(usize, f32)], from: f32, to: f32, laps: f32, chain: &[usize], animator: &Animator, turning: bool) -> (Vec3, Quat) {
    if !turning {
        return (root_moved(weights, from, to, laps, chain, animator), Quat::IDENTITY);
    }
    let at = |phase: f32| root_at(weights, phase, chain, animator);
    let facing = |phase: f32| heading_at(weights, phase, chain, animator);
    let start = facing(0.0);
    // The stretches of the cycle gone through: to its end (or start, backwards) and round.
    let (end, again) = if laps < 0.0 { (0.0, 1.0) } else { (1.0, 0.0) };
    let whole = if laps.is_finite() { (laps.abs() as usize).saturating_sub(1).min(MOST_LAPS) } else { 0 };
    let (mut went, mut turned) = (Vec3::ZERO, Quat::IDENTITY);
    // Each stretch's way in the clip, as the entity faces at its start, and as far as it has
    // turned by then; and how far it turns.
    let mut go = |step: Vec3, turn: Quat| {
        let step = turned * step;
        went += Vec3::new(step.x, 0.0, step.z);
        turned = (turn * turned).normalize();
    };
    let stretch = |a: f32, b: f32| {
        let (facing_a, facing_b) = (facing(a), facing(b));
        (start * facing_a.inverse() * (at(b) - at(a)), facing_b * facing_a.inverse())
    };
    if laps == 0.0 || !laps.is_finite() {
        let (step, turn) = stretch(from, to);
        go(step, turn);
    } else {
        let (step, turn) = stretch(from, end);
        go(step, turn);
        // Every whole cycle goes the same way, worked out once.
        if whole > 0 {
            let (step, turn) = stretch(again, end);
            for _ in 0..whole {
                go(step, turn);
            }
        }
        let (step, turn) = stretch(again, to);
        go(step, turn);
    }
    (went, turned)
}

/// Turns a root bone to be turned `facing` about the model's up axis from how it rests (its
/// model-space rotation at rest is `rest`), its leaning and rolling kept.
fn face(pose: &mut [(Vec3, Quat, Vec3)], chain: &[usize], facing: Quat, rest: Quat) {
    let Some((&root, above)) = chain.split_first() else { return };
    let parent = above.iter().fold(Quat::IDENTITY, |rotation, &node| pose[node].1 * rotation);
    let now = parent * pose[root].1 * rest.inverse();
    let want = facing * about_up(now).inverse() * now * rest;
    let local = (parent.inverse() * want).normalize();
    if local.is_finite() {
        pose[root].1 = local;
    }
}

/// Where the root bone (the first of `chain`) is in the model's space, as `pose` has it.
fn model_space(pose: &[(Vec3, Quat, Vec3)], chain: &[usize]) -> Vec3 {
    chain.iter().fold(Vec3::ZERO, |point, &node| {
        let (t, r, s) = pose[node];
        t + r * (s * point)
    })
}

/// Keeps a root bone over where it starts in the model's space, across the ground: its rise
/// and fall are kept. `start` is where it starts, in the model's space.
fn pin(pose: &mut [(Vec3, Quat, Vec3)], chain: &[usize], start: Vec3) {
    let Some((&root, above)) = chain.split_first() else { return };
    // The bones above, as posed: from the root's own space to the model's.
    let parent = above.iter().fold(glam::Mat4::IDENTITY, |into, &node| {
        let (t, r, s) = pose[node];
        glam::Mat4::from_scale_rotation_translation(s, r, t) * into
    });
    let at = parent.transform_point3(pose[root].0);
    let kept = Vec3::new(start.x, at.y, start.z);
    let inverse = parent.inverse();
    if inverse.is_finite() {
        pose[root].0 = inverse.transform_point3(kept);
    }
}

/// The clips a state plays at this value of its blend (and of its second signal), each with
/// how much.
fn weights_of(state: &AnimationState, (value, across): (f32, f32), animator: &Animator) -> Vec<(usize, f32)> {
    let clip = |name: &str| animator.clip(name);
    if !state.blend.is_empty() && !state.across.is_empty() {
        let points: Vec<(glam::Vec2, usize)> = state
            .points
            .iter()
            .filter(|point| point.at.is_finite() && point.across.is_finite())
            .filter_map(|point| Some((glam::Vec2::new(point.at, point.across), clip(&point.clip)?)))
            .collect();
        if !points.is_empty() {
            let at = glam::Vec2::new(value, across);
            let at = if at.is_finite() { at } else { points[0].0 };
            return weights_2d(&points, at);
        }
    }
    let mut points: Vec<(f32, usize)> = state
        .points
        .iter()
        .filter(|point| point.at.is_finite())
        .filter_map(|point| Some((point.at, clip(&point.clip)?)))
        .collect();
    if state.blend.is_empty() || points.is_empty() {
        return clip(&state.clip).or(points.first().map(|(_, clip)| *clip)).map_or_else(|| vec![(0, 1.0)], |clip| vec![(clip, 1.0)]);
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let value = if value.is_finite() { value } else { points[0].0 };
    let after = points.partition_point(|(at, _)| *at <= value);
    match after {
        0 => vec![(points[0].1, 1.0)],
        n if n == points.len() => vec![(points[n - 1].1, 1.0)],
        n => {
            let ((a, ca), (b, cb)) = (points[n - 1], points[n]);
            let t = ((value - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
            vec![(ca, 1.0 - t), (cb, t)]
        }
    }
}

/// Weights of points in two dimensions at `at`, by gradient bands: each point weighs as much as
/// `at` is on its side of every other point (all of it at the point itself, none at or past
/// another), and the weights are made to add up to one. Points at the same place count once.
fn weights_2d(points: &[(glam::Vec2, usize)], at: glam::Vec2) -> Vec<(usize, f32)> {
    let mut weights: Vec<(usize, f32)> = points
        .iter()
        .enumerate()
        .map(|(i, &(p, clip))| {
            let w = points
                .iter()
                .enumerate()
                .filter(|&(j, &(q, _))| j != i && q.distance_squared(p) > 1e-12)
                .map(|(_, &(q, _))| {
                    let edge = q - p;
                    (1.0 - (at - p).dot(edge) / edge.length_squared()).clamp(0.0, 1.0)
                })
                .fold(1.0_f32, f32::min);
            (clip, w)
        })
        .collect();
    let total: f32 = weights.iter().map(|(_, w)| w).sum();
    if total <= 1e-6 {
        // Nowhere near any (which gradient bands don't leave, but be safe): the nearest.
        let nearest = points.iter().min_by(|a, b| a.0.distance_squared(at).total_cmp(&b.0.distance_squared(at))).map_or(0, |(_, clip)| *clip);
        return vec![(nearest, 1.0)];
    }
    for (_, w) in &mut weights {
        *w /= total;
    }
    weights.retain(|(_, w)| *w > 0.0);
    weights
}

/// The pose of these clips, weighted, each at the same part of its own cycle: so a walk and a
/// run blended put their feet down together.
fn pose_of(weights: &[(usize, f32)], phase: f32, animator: &Animator) -> Vec<(Vec3, Quat, Vec3)> {
    let rest = &animator.skeleton.rest;
    let sample = |clip: &AnimationClip| {
        let mut pose = rest.clone();
        clip.sample(phase.rem_euclid(1.0) * clip.duration, &mut pose);
        pose
    };
    let mut weights = weights.iter().filter(|(_, w)| *w > 0.0);
    let Some(&(first, mut total)) = weights.next() else {
        return rest.clone();
    };
    let mut pose = sample(&animator.clips[first]);
    for &(clip, w) in weights {
        let other = sample(&animator.clips[clip]);
        total += w;
        blend(&mut pose, &other, w / total);
    }
    pose
}

/// How each bone of `pose` has moved from `first`: by how much, turned by what in its own
/// space, and grown by how many times (not at all where it was nothing, or that is no number).
fn change_of(pose: &[(Vec3, Quat, Vec3)], first: &[(Vec3, Quat, Vec3)]) -> Vec<(Vec3, Quat, Vec3)> {
    pose.iter()
        .zip(first)
        .map(|(now, first)| {
            let grown = now.2 / first.2;
            let grown = Vec3::select(grown.is_finite_mask(), grown, Vec3::ONE);
            (now.0 - first.0, (first.1.inverse() * now.1).normalize(), grown)
        })
        .collect()
}

/// Moves `pose` toward `other` by `w`, 0 leaving it and 1 making it `other`.
fn blend(pose: &mut [(Vec3, Quat, Vec3)], other: &[(Vec3, Quat, Vec3)], w: f32) {
    for (p, o) in pose.iter_mut().zip(other) {
        p.0 = p.0.lerp(o.0, w);
        p.1 = p.1.slerp(o.1, w).normalize();
        p.2 = p.2.lerp(o.2, w);
    }
}

/// Where a graph is in its states, and each of its layers by name.
type Places = (Run, Vec<(String, Run)>);

/// An animated entity, as the graph system reaches it: placed and interpolated if it is.
type Graphed = (Entity, &'static mut AnimationGraph, &'static mut Animator, Option<&'static mut Transform>, Option<&'static mut Interpolate>);

/// Advances every animation graph and poses its animator.
///
/// Where each graph is in its states is kept here too: a graph set from outside (by an
/// agent, the inspector or a script, which each make the component again from its data) has
/// lost its place, and is given it back, so that setting its `state` fades there as a
/// transition does, and changing a transition doesn't start the clip again.
pub(crate) fn run_animation_graphs(
    time: Res<Time>,
    signals: Option<Res<Signals>>,
    mut graphs: Query<Graphed>,
    mut runs: Local<std::collections::HashMap<Entity, Places>>,
) {
    let dt = time.delta_secs();
    let mut seen = std::collections::HashMap::with_capacity(runs.len());
    for (entity, mut graph, mut animator, placed, interpolated) in &mut graphs {
        if let Some((run, layers)) = runs.remove(&entity) {
            if graph.run.current.is_none() {
                graph.run = run;
            }
            // Each layer's by its name, so that layers added, taken away or put in another
            // order keep theirs; a name two layers share, by where it is as well.
            let alone = |name: &str, among: &mut dyn Iterator<Item = &str>| among.filter(|other| *other == name).count() == 1;
            let names: Vec<String> = graph.layers.iter().map(|layer| layer.name.clone()).collect();
            for (at, layer) in graph.layers.iter_mut().enumerate().filter(|(_, layer)| layer.run.current.is_none()) {
                let own = alone(&layer.name, &mut names.iter().map(String::as_str)) && alone(&layer.name, &mut layers.iter().map(|(name, _)| name.as_str()));
                let found = match own {
                    true => layers.iter().find(|(name, _)| *name == layer.name),
                    false => layers.get(at).filter(|(name, _)| *name == layer.name),
                };
                if let Some((_, run)) = found {
                    layer.run = run.clone();
                }
            }
        }
        let (moved, mut turned) = graph.advance_turning(dt, signals.as_deref(), &mut animator);
        // Mirrored across the up axis, its model turns the other way in the world.
        if placed.as_ref().is_some_and(|placed| placed.scale.x * placed.scale.z < 0.0) {
            turned = turned.inverse();
        }
        let moves = moved != Vec3::ZERO && moved.is_finite();
        let turns = turned != Quat::IDENTITY && turned.is_finite();
        if let Some(mut placed) = placed.filter(|_| moves || turns) {
            let step = if moves { placed.rotation * (moved * placed.scale) } else { Vec3::ZERO };
            placed.translation += step;
            if turns {
                placed.rotation = (placed.rotation * turned).normalize();
            }
            // An entity drawn between its fixed steps is put back to them each frame: they
            // move (and turn) with it, or the step would be undone.
            if let Some(mut interpolated) = interpolated {
                interpolated.shift(step);
                if turns {
                    interpolated.turn(turned);
                }
            }
        }
        let layers = graph.layers.iter().map(|layer| (layer.name.clone(), layer.run.clone())).collect();
        seen.insert(entity, (graph.run.clone(), layers));
    }
    // Those of graphs gone are let go.
    *runs = seen;
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glam::Mat4;

    use super::*;
    use crate::render::{animation::Channel, animation::Property, Skeleton};

    /// One bone, and clips that each hold it at a height: `name` at `height`, over `length`
    /// seconds, rising by `rise` through the clip.
    fn clip(name: &str, height: f32, length: f32, rise: f32) -> Arc<AnimationClip> {
        Arc::new(AnimationClip {
            name: name.to_owned(),
            duration: length,
            channels: vec![Channel {
                node: 0,
                property: Property::Translation,
                times: vec![0.0, length],
                values: vec![[0.0, height, 0.0, 0.0], [0.0, height + rise, 0.0, 0.0]],
                step: false,
            }],
        })
    }

    fn animator() -> Animator {
        let skeleton = Skeleton {
            names: vec!["root".into()],
            parents: vec![None],
            rest: vec![(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)],
            order: vec![0],
            joints: vec![0],
            inverse_bind: vec![Mat4::IDENTITY],
        };
        Animator::new(Arc::new(skeleton), vec![clip("Idle", 0.0, 1.0, 0.0), clip("Walk", 1.0, 1.0, 0.0), clip("Run", 3.0, 0.5, 0.0), clip("Jump", 10.0, 2.0, 0.0)])
    }

    /// Sets a signal, and has the signals worked out again, as a frame does.
    fn say(signals: &mut Signals, name: &str, value: impl Into<crate::signal::Signal>) {
        signals.set(name, value);
        signals.update(&mut crate::ecs::World::new(), 0.0);
    }

    fn height(animator: &Animator) -> f32 {
        animator.pose[0].0.y
    }

    fn graph() -> AnimationGraph {
        AnimationGraph::new("ground")
            .with_state(AnimationState::blend("ground", "speed", [(0.0, "Idle"), (1.0, "Walk"), (3.0, "Run")]))
            .with_state(AnimationState::clip("air", "Jump"))
            .with_transition(AnimationTransition::new("ground", "air", "airborne").with_fade(0.0))
            .with_transition(AnimationTransition::new("air", "ground", "landed").with_fade(0.5).after(0.5))
    }

    #[test]
    fn a_blend_follows_its_signal_between_its_clips() {
        let (mut graph, mut animator, mut signals) = (graph(), animator(), Signals::default());
        for (speed, expected) in [(0.0, 0.0), (1.0, 1.0), (2.0, 2.0), (3.0, 3.0), (9.0, 3.0), (-1.0, 0.0)] {
            say(&mut signals, "speed", speed);
            graph.advance(0.01, Some(&signals), &mut animator);
            assert!((height(&animator) - expected).abs() < 1e-4, "at speed {speed}: {}", height(&animator));
        }
        assert_eq!(graph.state, "ground");
    }

    #[test]
    fn a_transition_is_taken_when_its_signal_is_true_and_after_enough_has_played() {
        let (mut graph, mut animator, mut signals) = (graph(), animator(), Signals::default());
        say(&mut signals, "speed", 1.0);
        graph.advance(0.1, Some(&signals), &mut animator);
        say(&mut signals, "airborne", true);
        graph.advance(0.1, Some(&signals), &mut animator);
        assert_eq!(graph.state, "air");
        assert!((height(&animator) - 10.0).abs() < 1e-4, "no fade: straight to the jump");
        // Landed early: not until half the jump has played.
        say(&mut signals, "airborne", false);
        say(&mut signals, "landed", true);
        graph.advance(0.5, Some(&signals), &mut animator);
        assert_eq!(graph.state, "air", "a quarter of the jump");
        graph.advance(0.6, Some(&signals), &mut animator);
        graph.advance(0.01, Some(&signals), &mut animator);
        assert_eq!(graph.state, "ground");
        // Faded over half a second, from the jump's height to the walk's.
        let mid = height(&animator);
        assert!(mid > 1.5 && mid < 10.0, "fading: {mid}");
        for _ in 0..60 {
            graph.advance(0.02, Some(&signals), &mut animator);
        }
        assert!((height(&animator) - 1.0).abs() < 1e-3, "{}", height(&animator));
    }

    #[test]
    fn setting_the_state_from_outside_goes_there() {
        let (mut graph, mut animator) = (graph(), animator());
        graph.advance(0.1, None, &mut animator);
        graph.state = "air".to_owned();
        for _ in 0..30 {
            graph.advance(0.02, None, &mut animator);
        }
        assert!((height(&animator) - 10.0).abs() < 1e-3);
        // A state that isn't there leaves it where it is.
        graph.state = "swimming".to_owned();
        graph.advance(0.02, None, &mut animator);
        assert!((height(&animator) - 10.0).abs() < 1e-3);
    }

    /// Clips of different lengths blended keep in step: the blend's cycle is between theirs.
    #[test]
    fn clips_blended_keep_in_step() {
        let mut animator = animator();
        animator.clips = vec![clip("Walk", 0.0, 1.0, 1.0), clip("Run", 0.0, 0.5, 1.0)];
        let mut graph = AnimationGraph::new("go").with_state(AnimationState::blend("go", "speed", [(0.0, "Walk"), (1.0, "Run")]));
        let mut signals = Signals::default();
        say(&mut signals, "speed", 0.5);
        // Halfway through the blended cycle of 0.75 s, both clips are halfway through theirs.
        graph.advance(0.375, Some(&signals), &mut animator);
        assert!((height(&animator) - 0.5).abs() < 1e-3, "{}", height(&animator));
    }

    /// A state played backwards still leaves by its transitions: how much of it has played
    /// counts, whichever way.
    #[test]
    fn a_state_played_backwards_still_leaves() {
        let mut graph = AnimationGraph::new("rewind")
            .with_state(AnimationState::clip("rewind", "Walk").with_speed(-1.0))
            .with_state(AnimationState::clip("idle", "Idle"))
            .with_transition(AnimationTransition::new("rewind", "idle", "stop").with_fade(0.0));
        let (mut animator, mut signals) = (animator(), Signals::default());
        graph.advance(0.5, Some(&signals), &mut animator);
        say(&mut signals, "stop", true);
        graph.advance(0.01, Some(&signals), &mut animator);
        assert_eq!(graph.state, "idle");
    }

    /// The state faded from plays on at its own speed, so a run doesn't slow as it fades.
    #[test]
    fn the_state_faded_from_keeps_its_speed() {
        let mut animator = animator();
        animator.clips = vec![clip("Rise", 0.0, 1.0, 1.0), clip("Still", 0.0, 1.0, 0.0)];
        let mut graph = AnimationGraph::new("fast")
            .with_state(AnimationState::clip("fast", "Rise").with_speed(2.0))
            .with_state(AnimationState::clip("still", "Still"))
            .with_transition(AnimationTransition::new("fast", "still", "stop").with_fade(1.0));
        let mut signals = Signals::default();
        graph.advance(0.1, Some(&signals), &mut animator);
        say(&mut signals, "stop", true);
        graph.advance(0.0, Some(&signals), &mut animator);
        let at = |graph: &AnimationGraph| graph.run.previous.expect("fading").1;
        let before = at(&graph);
        graph.advance(0.1, Some(&signals), &mut animator);
        assert!((at(&graph) - before - 0.2).abs() < 1e-5, "{} after {before}", at(&graph));
    }

    /// A graph made again from its data, as setting it from outside does, is given back its
    /// place by the system that runs it: its `state` set elsewhere is faded to, not jumped to.
    #[test]
    fn a_graph_set_from_outside_keeps_its_place() {
        use crate::{app::App, time::Time};
        let mut app = App::new();
        app.init_resource::<Time>().add_systems(crate::app::Stage::PostUpdate, run_animation_graphs);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(20)));
        let entity = app.world.spawn((graph(), animator()));
        for _ in 0..5 {
            app.update();
        }
        assert!(app.world.get::<AnimationGraph>(entity).unwrap().run.current.is_some());
        let mut value = app.world.get::<AnimationGraph>(entity).unwrap().to_value();
        if let crate::reflect::Value::Map(fields) = &mut value {
            fields.retain(|(key, _)| key != "state");
            fields.push(("state".to_owned(), crate::reflect::Value::Text("air".to_owned())));
        }
        app.world.insert(entity, AnimationGraph::from_value(&value).unwrap());
        app.update();
        let graph = app.world.get::<AnimationGraph>(entity).unwrap();
        assert_eq!(graph.state, "air");
        assert!(graph.run.previous.is_some(), "fading from where it was");
        let height = app.world.get::<Animator>(entity).unwrap().pose[0].0.y;
        assert!(height < 9.9, "not yet all the way to the jump: {height}");
    }

    /// Four walks blended in two dimensions: each plays alone at its point, halfway between
    /// two they share, and in the middle of all four each has a quarter.
    #[test]
    fn a_blend_in_two_dimensions_follows_both_signals() {
        let mut animator = animator();
        animator.clips = vec![clip("Forward", 1.0, 1.0, 0.0), clip("Back", -1.0, 1.0, 0.0), clip("Left", 2.0, 1.0, 0.0), clip("Right", -2.0, 1.0, 0.0)];
        let mut graph = AnimationGraph::new("move").with_state(AnimationState::blend_2d(
            "move",
            "forward",
            "sideways",
            [(1.0, 0.0, "Forward"), (-1.0, 0.0, "Back"), (0.0, -1.0, "Left"), (0.0, 1.0, "Right")],
        ));
        let mut signals = Signals::default();
        for ((forward, sideways), expected) in [((1.0, 0.0), 1.0), ((-1.0, 0.0), -1.0), ((0.0, -1.0), 2.0), ((0.0, 1.0), -2.0), ((0.0, 0.0), 0.0), ((3.0, 0.0), 1.0)] {
            say(&mut signals, "forward", forward);
            say(&mut signals, "sideways", sideways);
            graph.advance(0.01, Some(&signals), &mut animator);
            assert!((height(&animator) - expected).abs() < 1e-3, "at ({forward}, {sideways}): {}", height(&animator));
        }
        let state = &graph.states[0];
        let weights = weights_of(state, (0.5, 0.5), &animator);
        let total: f32 = weights.iter().map(|(_, w)| w).sum();
        assert!((total - 1.0).abs() < 1e-5);
        assert!(weights.iter().all(|&(clip, _)| clip == 0 || clip == 3), "forward and right only: {weights:?}");
        // A signal that is no number leaves it at a point, not nowhere.
        say(&mut signals, "forward", f64::NAN);
        graph.advance(0.01, Some(&signals), &mut animator);
        assert!(height(&animator).is_finite());
    }

    /// With root motion, the walk's way over the ground moves the entity, a whole cycle's way
    /// for each cycle played, and the root bone stays over it; its rise is kept.
    #[test]
    fn root_motion_moves_the_entity_and_not_the_root() {
        // A walk that carries the root 2 m forward (along z) over its second, rising 1 m.
        let walking = || {
            let mut animator = animator();
            animator.clips = vec![Arc::new(AnimationClip {
                name: "Walk".to_owned(),
                duration: 1.0,
                channels: vec![Channel {
                    node: 0,
                    property: Property::Translation,
                    times: vec![0.0, 1.0],
                    values: vec![[0.0, 0.0, 0.0, 0.0], [0.0, 1.0, 2.0, 0.0]],
                    step: false,
                }],
            })];
            animator
        };
        let mut animator = walking();
        let mut graph = AnimationGraph::new("walk").with_state(AnimationState::clip("walk", "Walk")).with_root_motion("");
        let mut went = Vec3::ZERO;
        for _ in 0..25 {
            went += graph.advance(0.1, None, &mut animator);
        }
        // Two and a half cycles: 5 m, though the clip itself starts again twice.
        assert!((went.z - 5.0).abs() < 1e-3, "{went}");
        assert_eq!(went.y, 0.0);
        let root = animator.pose[0].0;
        assert!(root.z.abs() < 1e-5, "the root stays over the entity: {root}");
        assert!((root.y - 0.5).abs() < 1e-3, "its rise is kept: {root}");

        // Run by the engine, the entity is moved, turned as it is.
        use crate::{app::App, time::Time};
        let mut app = App::new();
        app.init_resource::<Time>().add_systems(crate::app::Stage::PostUpdate, run_animation_graphs);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(100)));
        let turned = Transform { rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), ..Transform::IDENTITY };
        let fresh = AnimationGraph::new("walk").with_state(AnimationState::clip("walk", "Walk")).with_root_motion("");
        let walker = app.world.spawn((fresh, walking(), turned));
        for _ in 0..10 {
            app.update();
        }
        let at = app.world.get::<Transform>(walker).unwrap().translation;
        assert!((at.x - 2.0).abs() < 0.25 && at.z.abs() < 1e-3, "turned a quarter, forward is +x: {at}");
    }

    /// A walk whose root goes 2 m forward (along z) a second, rising 1 m.
    fn walk_clip(name: &str, node: usize, by: Vec3) -> Arc<AnimationClip> {
        Arc::new(AnimationClip {
            name: name.to_owned(),
            duration: 1.0,
            channels: vec![Channel {
                node,
                property: Property::Translation,
                times: vec![0.0, 1.0],
                values: vec![[0.0, 0.0, 0.0, 0.0], [by.x, by.y, by.z, 0.0]],
                step: false,
            }],
        })
    }

    /// A root bone below a still armature node that is turned and scaled, as a model from
    /// Blender has: the motion is read in the model's space, through the node above, and the
    /// bone a clip moves is the one taken when none is named.
    #[test]
    fn root_motion_is_read_through_the_bones_above() {
        let skeleton = Skeleton {
            names: vec!["Armature".into(), "Hips".into()],
            parents: vec![None, Some(0)],
            rest: vec![(Vec3::ZERO, Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2), Vec3::splat(0.01)), (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)],
            order: vec![0, 1],
            joints: vec![0, 1],
            inverse_bind: vec![Mat4::IDENTITY, Mat4::IDENTITY],
        };
        // In the hips' own space, forward is +y (turned to +z... -90 about x takes +y to -z).
        let mut animator = Animator::new(Arc::new(skeleton), vec![walk_clip("Walk", 1, Vec3::new(0.0, 200.0, 0.0))]);
        let mut graph = AnimationGraph::new("walk").with_state(AnimationState::clip("walk", "Walk")).with_root_motion("");
        let mut went = Vec3::ZERO;
        for _ in 0..10 {
            went += graph.advance(0.1, None, &mut animator);
        }
        let expected = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2) * Vec3::new(0.0, 2.0, 0.0);
        assert!((went - Vec3::new(expected.x, 0.0, expected.z)).length() < 1e-3, "{went} for {expected}");
        // The hips are kept over the entity, in the model's space.
        let hips = animator.skeleton.globals(&animator.pose)[1].transform_point3(Vec3::ZERO);
        assert!(hips.x.abs() < 1e-4 && hips.z.abs() < 1e-4, "{hips}");
    }

    /// Fading from a walk to standing, the entity slows as the walk fades, rather than
    /// stopping dead while the legs still walk.
    #[test]
    fn root_motion_fades_with_the_states() {
        let mut animator = animator();
        animator.clips = vec![walk_clip("Walk", 0, Vec3::new(0.0, 0.0, 2.0)), clip("Idle", 0.0, 1.0, 0.0)];
        let mut graph = AnimationGraph::new("walk")
            .with_state(AnimationState::clip("walk", "Walk"))
            .with_state(AnimationState::clip("idle", "Idle"))
            .with_transition(AnimationTransition::new("walk", "idle", "stop").with_fade(1.0))
            .with_root_motion("");
        let mut signals = Signals::default();
        graph.advance(0.25, Some(&signals), &mut animator);
        say(&mut signals, "stop", true);
        let mut went = Vec3::ZERO;
        for _ in 0..5 {
            went += graph.advance(0.1, Some(&signals), &mut animator);
        }
        assert!(went.z > 0.4 && went.z < 1.0, "half a second of a fading walk: {}", went.z);
    }

    /// Played for days, a state keeps its pace: its phase is kept within a cycle.
    #[test]
    fn root_motion_keeps_its_pace_however_long_it_plays() {
        let mut animator = animator();
        animator.clips = vec![walk_clip("Walk", 0, Vec3::new(0.0, 0.0, 2.0))];
        let mut graph = AnimationGraph::new("walk").with_state(AnimationState::clip("walk", "Walk")).with_root_motion("");
        let dt = 1.0 / 60.0;
        // Ten minutes of frames, summed as the entity would be moved.
        let frames = 36_000;
        let mut went = 0.0_f64;
        for _ in 0..frames {
            went += f64::from(graph.advance(dt, None, &mut animator).z);
            assert!((0.0..1.0).contains(&graph.run.phase));
        }
        let expected = 2.0 * f64::from(dt) * f64::from(frames);
        assert!((went - expected).abs() < 0.001 * expected, "{went} for {expected}");
    }

    /// An entity drawn between fixed steps (`Interpolate`) is moved by root motion too, not
    /// put back to its steps each frame.
    #[test]
    fn root_motion_moves_an_interpolated_entity() {
        use crate::{app::App, transform::{Interpolate, TransformPlugin}};
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(TransformPlugin).add_systems(crate::app::Stage::PostUpdate, run_animation_graphs);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(16)));
        let mut animator = animator();
        animator.clips = vec![walk_clip("Walk", 0, Vec3::new(0.0, 0.0, 2.0))];
        let graph = AnimationGraph::new("walk").with_state(AnimationState::clip("walk", "Walk")).with_root_motion("");
        let walker = app.world.spawn((graph, animator, Transform::IDENTITY, Interpolate::default()));
        for _ in 0..30 {
            app.update();
        }
        let at = app.world.get::<Transform>(walker).unwrap().translation;
        assert!(at.z > 0.5, "{at}");
    }

    /// A body (`root`) with an arm below it and a tail beside it.
    fn body() -> Animator {
        let skeleton = Skeleton {
            names: vec!["root".into(), "arm".into(), "hand".into()],
            parents: vec![None, Some(0), Some(1)],
            rest: vec![(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE); 3],
            order: vec![0, 1, 2],
            joints: vec![0, 1, 2],
            inverse_bind: vec![Mat4::IDENTITY; 3],
        };
        Animator::new(Arc::new(skeleton), vec![pose_clip("Walk", [1.0, 5.0, 5.0], 0.0), pose_clip("Wave", [7.0, 9.0, 9.0], 0.0), pose_clip("Lean", [0.0, 0.0, 0.0], 2.0)])
    }

    /// A clip of a second holding each bone at a height, all rising by `rise` through it.
    fn pose_clip(name: &str, heights: [f32; 3], rise: f32) -> Arc<AnimationClip> {
        let channels = heights
            .iter()
            .enumerate()
            .map(|(node, &height)| Channel {
                node,
                property: Property::Translation,
                times: vec![0.0, 1.0],
                values: vec![[0.0, height, 0.0, 0.0], [0.0, height + rise, 0.0, 0.0]],
                step: false,
            })
            .collect();
        Arc::new(AnimationClip { name: name.to_owned(), duration: 1.0, channels })
    }

    fn heights(animator: &Animator) -> [f32; 3] {
        [animator.pose[0].0.y, animator.pose[1].0.y, animator.pose[2].0.y]
    }

    fn near(got: [f32; 3], expected: [f32; 3]) -> bool {
        got.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    fn walking() -> AnimationGraph {
        AnimationGraph::new("walk").with_state(AnimationState::clip("walk", "Walk"))
    }

    /// A layer on the arm waves it, and everything below it, and leaves the rest walking.
    #[test]
    fn a_layer_plays_on_its_bones_and_those_below() {
        let mut animator = body();
        let mut graph = walking().with_layer(AnimationLayer::new("arms", "wave").with_state(AnimationState::clip("wave", "Wave")).on_bones(["arm"]));
        graph.advance(0.1, None, &mut animator);
        assert!(near(heights(&animator), [1.0, 9.0, 9.0]), "{:?}", heights(&animator));
        // On every bone, it is all that shows.
        graph.layers[0].bones.clear();
        graph.advance(0.1, None, &mut animator);
        assert!(near(heights(&animator), [7.0, 9.0, 9.0]), "{:?}", heights(&animator));
        // On a bone there is none of: on nothing.
        graph.layers[0].bones = vec!["wing".into()];
        graph.advance(0.1, None, &mut animator);
        assert!(near(heights(&animator), [1.0, 5.0, 5.0]), "{:?}", heights(&animator));
    }

    /// A layer shows as much as its weight, or as its signal's number, and never more than all
    /// of it or less than none.
    #[test]
    fn a_layer_shows_by_its_weight() {
        let mut animator = body();
        let wave = AnimationLayer::new("arms", "wave").with_state(AnimationState::clip("wave", "Wave")).on_bones(["arm"]);
        let mut graph = walking().with_layer(wave.clone().with_weight(0.5));
        graph.advance(0.1, None, &mut animator);
        assert!(near(heights(&animator), [1.0, 7.0, 7.0]), "{:?}", heights(&animator));
        let mut graph = walking().with_layer(wave.weighted_by("aiming"));
        let mut signals = Signals::default();
        // A number too big for an f32 is all of it, not none.
        for (aiming, arm) in [(0.0, 5.0), (0.25, 6.0), (1.0, 9.0), (3.0, 9.0), (-1.0, 5.0), (f64::NAN, 5.0), (f64::INFINITY, 9.0), (1e39, 9.0), (f64::NEG_INFINITY, 5.0)] {
            say(&mut signals, "aiming", aiming);
            graph.advance(0.1, Some(&signals), &mut animator);
            assert!(near(heights(&animator), [1.0, arm, arm]), "aiming {aiming}: {:?}", heights(&animator));
        }
        // No signals at all: not shown.
        graph.advance(0.1, None, &mut animator);
        assert!(near(heights(&animator), [1.0, 5.0, 5.0]), "{:?}", heights(&animator));
    }

    /// An additive layer adds how its clip has moved since its first frame, by its weight, to
    /// what is below.
    #[test]
    fn an_additive_layer_adds_its_movement() {
        let mut animator = body();
        let lean = AnimationLayer::new("lean", "lean").with_state(AnimationState::clip("lean", "Lean")).additive();
        let mut graph = walking().with_layer(lean.with_weight(0.5));
        graph.advance(0.5, None, &mut animator);
        // Halfway through, the lean has risen 1; half of that is added.
        assert!(near(heights(&animator), [1.5, 5.5, 5.5]), "{:?}", heights(&animator));
    }

    /// An additive layer adds turns as turns: what it turns by from its first frame.
    #[test]
    fn an_additive_layer_adds_turns() {
        let mut animator = body();
        let turn = |name: &str, from: Quat, to: Quat| {
            Arc::new(AnimationClip {
                name: name.to_owned(),
                duration: 1.0,
                channels: vec![Channel {
                    node: 0,
                    property: Property::Rotation,
                    times: vec![0.0, 1.0],
                    values: vec![from.to_array(), to.to_array()],
                    step: false,
                }],
            })
        };
        let quarter = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let eighth = Quat::from_rotation_x(std::f32::consts::FRAC_PI_4);
        let sixteenth = Quat::from_rotation_x(std::f32::consts::FRAC_PI_8);
        // The walk faces a quarter turn about y. Each nod turns an eighth about x through its
        // second, from wherever it starts: halfway, a sixteenth is added to the walk's turn.
        for (from, to) in [(Quat::IDENTITY, eighth), (eighth.inverse(), Quat::IDENTITY), (quarter, quarter * eighth)] {
            animator.clips = vec![turn("Walk", quarter, quarter), turn("Nod", from, to)];
            let mut graph = walking().with_layer(AnimationLayer::new("nod", "nod").with_state(AnimationState::clip("nod", "Nod")).additive());
            graph.advance(0.5, None, &mut animator);
            let expected = quarter * sixteenth;
            assert!(animator.pose[0].1.angle_between(expected) < 1e-3, "from {from:?}: {:?}", animator.pose[0].1);
        }
    }

    /// A layer goes between its own states on its own signals, fading, whatever the states
    /// below do.
    #[test]
    fn a_layer_has_its_own_states() {
        let mut animator = body();
        let arms = AnimationLayer::new("arms", "down")
            .with_state(AnimationState::clip("down", "Walk"))
            .with_state(AnimationState::clip("wave", "Wave"))
            .with_transition(AnimationTransition::new("down", "wave", "greet").with_fade(0.5))
            .on_bones(["arm"]);
        let mut graph = walking().with_layer(arms);
        let mut signals = Signals::default();
        graph.advance(0.1, Some(&signals), &mut animator);
        assert!(near(heights(&animator), [1.0, 5.0, 5.0]));
        say(&mut signals, "greet", true);
        graph.advance(0.25, Some(&signals), &mut animator);
        assert_eq!(graph.layers[0].state, "wave");
        assert_eq!(graph.state, "walk", "the states below are not moved");
        let arm = heights(&animator)[1];
        assert!(arm > 5.0 && arm < 9.0, "fading: {arm}");
        for _ in 0..10 {
            graph.advance(0.1, Some(&signals), &mut animator);
        }
        assert!(near(heights(&animator), [1.0, 9.0, 9.0]), "{:?}", heights(&animator));
    }

    /// A layer plays in place: the entity is carried by the states below only.
    #[test]
    fn a_layer_does_not_carry_the_entity() {
        let mut animator = body();
        animator.clips.push(walk_clip("Stride", 0, Vec3::new(0.0, 0.0, 2.0)));
        animator.clips.push(walk_clip("Drift", 0, Vec3::new(5.0, 0.0, 0.0)));
        let mut graph = AnimationGraph::new("walk")
            .with_state(AnimationState::clip("walk", "Stride"))
            .with_root_motion("root")
            .with_layer(AnimationLayer::new("drift", "drift").with_state(AnimationState::clip("drift", "Drift")).with_weight(0.5));
        let went = graph.advance(0.5, None, &mut animator);
        assert!((went - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-3, "{went}");
        // Nor do they carry the root bone away from over it, replacing or adding.
        assert!(animator.pose[0].0.x.abs() < 1e-3 && animator.pose[0].0.z.abs() < 1e-3, "{}", animator.pose[0].0);
        graph.layers[0].additive = true;
        graph.advance(0.25, None, &mut animator);
        assert!(animator.pose[0].0.x.abs() < 1e-3 && animator.pose[0].0.z.abs() < 1e-3, "{}", animator.pose[0].0);
    }

    /// Only layers, and no states of its own: the layers play over the skeleton at rest.
    #[test]
    fn a_graph_of_layers_alone_plays() {
        let mut animator = body();
        let mut graph = AnimationGraph::default().with_layer(AnimationLayer::new("arms", "wave").with_state(AnimationState::clip("wave", "Wave")).on_bones(["arm"]));
        graph.advance(0.1, None, &mut animator);
        assert!(near(heights(&animator), [0.0, 9.0, 9.0]), "{:?}", heights(&animator));
    }

    /// Each layer is given its place back when the graph is made again from its data, by name,
    /// even with the layers in another order.
    #[test]
    fn layers_keep_their_place_when_the_graph_is_set_from_outside() {
        use crate::{app::App, time::Time};
        let mut app = App::new();
        app.init_resource::<Time>().add_systems(crate::app::Stage::PostUpdate, run_animation_graphs);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(20)));
        let arms = AnimationLayer::new("arms", "down").with_state(AnimationState::clip("down", "Walk")).with_state(AnimationState::clip("wave", "Wave")).on_bones(["arm"]);
        let lean = AnimationLayer::new("lean", "lean").with_state(AnimationState::clip("lean", "Lean")).additive().with_weight(0.0);
        let entity = app.world.spawn((walking().with_layer(arms).with_layer(lean), body()));
        for _ in 0..5 {
            app.update();
        }
        let mut graph = app.world.get::<AnimationGraph>(entity).unwrap().clone();
        graph.layers.reverse();
        let arms = graph.layers.iter().position(|layer| layer.name == "arms").unwrap();
        graph.layers[arms].state = "wave".into();
        let value = graph.to_value();
        app.world.insert(entity, AnimationGraph::from_value(&value).unwrap());
        app.update();
        let graph = app.world.get::<AnimationGraph>(entity).unwrap();
        let arms = graph.layers.iter().find(|layer| layer.name == "arms").unwrap();
        assert!(arms.run.previous.is_some(), "the arms fade from where they were");
        let arm = app.world.get::<Animator>(entity).unwrap().pose[1].0.y;
        assert!(arm > 5.0 && arm < 9.0, "not yet all the way to the wave: {arm}");
        let lean = graph.layers.iter().find(|layer| layer.name == "lean").unwrap();
        assert!(lean.run.phase > 0.05, "the lean went on from where it was: {}", lean.run.phase);
    }

    /// Two layers of one name (or none, as JSON leaves them) are each given back their own
    /// place, by where they are, not each other's.
    #[test]
    fn layers_of_one_name_keep_their_own_places() {
        use crate::{app::App, time::Time};
        let mut app = App::new();
        app.init_resource::<Time>().add_systems(crate::app::Stage::PostUpdate, run_animation_graphs);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(20)));
        let mut first = AnimationLayer::new("", "a1").with_state(AnimationState::clip("a0", "Walk")).with_state(AnimationState::clip("a1", "Lean")).with_weight(0.0);
        first.name.clear();
        let second = AnimationLayer::new("", "b0").with_state(AnimationState::clip("b0", "Walk")).with_state(AnimationState::clip("b1", "Wave")).on_bones(["arm"]);
        let entity = app.world.spawn((walking().with_layer(first).with_layer(second), body()));
        for _ in 0..30 {
            app.update();
        }
        let was = app.world.get::<AnimationGraph>(entity).unwrap().layers[1].run.phase;
        let value = app.world.get::<AnimationGraph>(entity).unwrap().to_value();
        app.world.insert(entity, AnimationGraph::from_value(&value).unwrap());
        app.update();
        let graph = app.world.get::<AnimationGraph>(entity).unwrap();
        assert!(graph.layers[1].run.previous.is_none(), "not faded from the other layer's state");
        assert!(graph.layers[1].run.phase > was, "went on from where it was: {} after {was}", graph.layers[1].run.phase);
        let arm = app.world.get::<Animator>(entity).unwrap().pose[1].0.y;
        assert!((arm - 5.0).abs() < 1e-3, "{arm}");
    }

    /// An additive layer fading to a state whose clip starts at nothing grows only as its
    /// clips do, frame by frame: each state's change is its own, and they are blended.
    #[test]
    fn an_additive_layer_fading_grows_no_more_than_its_clips() {
        let mut animator = body();
        let scaled = |name: &str, from: f32, to: f32| {
            Arc::new(AnimationClip {
                name: name.to_owned(),
                duration: 1.0,
                channels: vec![Channel { node: 0, property: Property::Scale, times: vec![0.0, 1.0], values: vec![[from; 4], [to; 4]], step: false }],
            })
        };
        animator.clips = vec![pose_clip("Walk", [1.0, 5.0, 5.0], 0.0), scaled("Still", 1.0, 1.0), scaled("Pop", 0.0, 1.0)];
        let layer = AnimationLayer::new("pop", "still")
            .with_state(AnimationState::clip("still", "Still"))
            .with_state(AnimationState::clip("pop", "Pop"))
            .with_transition(AnimationTransition::new("still", "pop", "pop").with_fade(0.5))
            .additive();
        let mut graph = walking().with_layer(layer);
        let mut signals = Signals::default();
        graph.advance(0.1, Some(&signals), &mut animator);
        say(&mut signals, "pop", true);
        for frame in 0..100 {
            graph.advance(0.0099, Some(&signals), &mut animator);
            let scale = animator.pose[0].2;
            assert!(scale.is_finite() && scale.max_element() < 2.0 + 1e-3, "frame {frame}: {scale}");
        }
    }

    /// A layer naming one bone over and over costs no more than naming it once: only so many
    /// names are read, each looked up once.
    #[test]
    fn a_long_list_of_bones_costs_little() {
        let names: Vec<String> = (0..200).map(|i| format!("b{i}")).collect();
        let skeleton = Skeleton {
            names: names.clone(),
            parents: (0..200_usize).map(|i| i.checked_sub(1)).collect(),
            rest: vec![(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE); 200],
            order: (0..200).collect(),
            joints: (0..200).collect(),
            inverse_bind: vec![Mat4::IDENTITY; 200],
        };
        let mask = mask_of(&vec!["b199".to_owned(); 20_000], &skeleton).unwrap();
        assert!(mask[199] && !mask[198]);
        let mask = mask_of(&vec!["b0".to_owned(); 20_000], &skeleton).unwrap();
        assert!(mask.iter().all(|on| *on), "all below the first");
        // Past the most read, a name is not.
        let mut late = vec!["nothing".to_owned(); MOST_LAYER_BONES];
        late.push("b0".to_owned());
        assert!(mask_of(&late, &skeleton).unwrap().iter().all(|on| !on));
        let mut animator = Animator::new(Arc::new(skeleton), vec![pose_clip("Walk", [1.0, 5.0, 5.0], 0.0)]);
        let mut graph = AnimationGraph::new("walk").with_state(AnimationState::clip("walk", "Walk")).with_layer(
            AnimationLayer::new("arms", "walk").with_state(AnimationState::clip("walk", "Walk")).on_bones(vec!["b199"; 20_000]),
        );
        let started = std::time::Instant::now();
        graph.advance(0.1, None, &mut animator);
        assert!(started.elapsed() < std::time::Duration::from_millis(250), "{:?}", started.elapsed());
    }

    /// Layers are saved and read with the graph; a layer read with fields left out shows all of
    /// it, on every bone.
    #[test]
    fn layers_are_saved_and_read_as_data() {
        let graph = walking().with_layer(AnimationLayer::new("arms", "wave").with_state(AnimationState::clip("wave", "Wave")).on_bones(["arm"]).weighted_by("aiming").additive());
        let back = AnimationGraph::from_value(&graph.to_value()).unwrap();
        assert_eq!(back.layers, graph.layers);
        let read = crate::reflect::json::parse(r#"{"states": [], "layers": [{"name": "arms", "states": [{"name": "wave", "clip": "Wave"}]}]}"#).unwrap();
        let read = AnimationGraph::from_value(&read).unwrap();
        assert_eq!(read.layers[0].weight, 1.0);
        assert!(read.layers[0].bones.is_empty() && !read.layers[0].additive);
    }

    /// A second of the root walking a quarter of a circle of radius `radius`, turning as it
    /// goes so that it always faces along the way: from facing +z to facing +x.
    fn bend_clip(radius: f32) -> Arc<AnimationClip> {
        let keys = 64;
        let at = |i: usize| i as f32 / (keys - 1) as f32;
        let angle = |i: usize| at(i) * std::f32::consts::FRAC_PI_2;
        let times: Vec<f32> = (0..keys).map(at).collect();
        Arc::new(AnimationClip {
            name: "Bend".into(),
            duration: 1.0,
            channels: vec![
                Channel {
                    node: 0,
                    property: Property::Translation,
                    times: times.clone(),
                    values: (0..keys).map(|i| [radius * (1.0 - angle(i).cos()), 0.0, radius * angle(i).sin(), 0.0]).collect(),
                    step: false,
                },
                Channel { node: 0, property: Property::Rotation, times, values: (0..keys).map(|i| Quat::from_rotation_y(angle(i)).to_array()).collect(), step: false },
            ],
        })
    }

    /// A turn on the spot turns the entity, and the root keeps facing the way the entity does;
    /// without `root_turn` the turn stays in the pose.
    #[test]
    fn root_turn_turns_the_entity_and_not_the_root() {
        let mut animator = animator();
        animator.clips = vec![bend_clip(0.0)];
        let mut graph = AnimationGraph::new("turn").with_state(AnimationState::clip("turn", "Bend")).with_root_motion("root").with_root_turn();
        let mut facing = Quat::IDENTITY;
        for _ in 0..50 {
            let (went, turned) = graph.advance_turning(0.01, None, &mut animator);
            assert!(went.length() < 1e-4, "{went}");
            facing = turned * facing;
            assert!(about_up(animator.pose[0].1).angle_between(Quat::IDENTITY) < 1e-3, "the root faces as the entity: {:?}", animator.pose[0].1);
        }
        let half = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4);
        assert!(facing.angle_between(half) < 1e-2, "half the turn: {facing:?}");
        // Without it, nothing turns but the pose.
        let mut graph = AnimationGraph::new("turn").with_state(AnimationState::clip("turn", "Bend")).with_root_motion("root");
        let (_, turned) = graph.advance_turning(0.5, None, &mut animator);
        assert_eq!(turned, Quat::IDENTITY);
        assert!(about_up(animator.pose[0].1).angle_between(half) < 1e-2, "{:?}", animator.pose[0].1);
    }

    /// Four quarters of a circle walked, frame by frame, come back to where they started,
    /// facing all the way round: each stretch goes the way the entity faces by then.
    #[test]
    fn a_walk_around_a_bend_goes_around_it() {
        let mut animator = animator();
        animator.clips = vec![bend_clip(2.0)];
        let mut graph = AnimationGraph::new("bend").with_state(AnimationState::clip("bend", "Bend")).with_root_motion("root").with_root_turn();
        let (mut at, mut facing) = (Vec3::ZERO, Quat::IDENTITY);
        let dt = 1.0 / 120.0;
        for frame in 0..480 {
            let (went, turned) = graph.advance_turning(dt, None, &mut animator);
            at += facing * went;
            facing = (facing * turned).normalize();
            if frame == 119 {
                assert!((at - Vec3::new(2.0, 0.0, 2.0)).length() < 0.05, "a quarter round: {at}");
                assert!(facing.angle_between(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)) < 0.02);
            }
        }
        assert!(at.length() < 0.1, "all the way round: {at}");
        assert!(facing.angle_between(Quat::IDENTITY) < 0.03, "{facing:?}");
        // A frame many cycles long, forwards or back, is worked through within bounds.
        for dt in [1e6, -1e6, f32::MAX] {
            let (went, turned) = graph.advance_turning(dt, None, &mut animator);
            assert!(went.is_finite() && turned.is_finite(), "{dt}");
        }
    }

    /// Run by the engine, a turning walk turns the entity's `Transform`, and its recorded steps
    /// when it is drawn between them.
    #[test]
    fn root_turn_turns_an_interpolated_entity() {
        use crate::{app::App, transform::{Interpolate, TransformPlugin}};
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(TransformPlugin).add_systems(crate::app::Stage::PostUpdate, run_animation_graphs);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(16)));
        let mut animator = animator();
        animator.clips = vec![bend_clip(0.0)];
        let graph = AnimationGraph::new("turn").with_state(AnimationState::clip("turn", "Bend")).with_root_motion("root").with_root_turn();
        let turner = app.world.spawn((graph, animator, Transform::IDENTITY, Interpolate::default()));
        for _ in 0..30 {
            app.update();
        }
        let rotation = app.world.get::<Transform>(turner).unwrap().rotation;
        assert!(rotation.angle_between(Quat::IDENTITY) > 0.05, "{rotation:?}");
    }

    /// A clip of a second moving and turning bone `node` as `f` says at each part of the way.
    fn moving_clip(name: &str, node: usize, f: impl Fn(f32) -> (Vec3, Quat)) -> Arc<AnimationClip> {
        let keys = 64;
        let times: Vec<f32> = (0..keys).map(|i| i as f32 / (keys - 1) as f32).collect();
        let translation = times.iter().map(|&t| f(t).0).map(|v| [v.x, v.y, v.z, 0.0]).collect();
        let rotation = times.iter().map(|&t| f(t).1.to_array()).collect();
        Arc::new(AnimationClip {
            name: name.into(),
            duration: 1.0,
            channels: vec![
                Channel { node, property: Property::Translation, times: times.clone(), values: translation, step: false },
                Channel { node, property: Property::Rotation, times, values: rotation, step: false },
            ],
        })
    }

    /// Hips under a Blender armature turned to stand up, pointing down as such hips do: a walk
    /// that sways them a little doesn't rock the entity, and a turn turns it as far.
    #[test]
    fn root_turn_is_read_from_how_the_root_rests() {
        use std::f32::consts::{FRAC_PI_2, PI, TAU};
        let armature = Quat::from_rotation_x(-FRAC_PI_2);
        let skeleton = Skeleton {
            names: vec!["Armature".into(), "Hips".into()],
            parents: vec![None, Some(0)],
            rest: vec![(Vec3::ZERO, armature, Vec3::ONE), (Vec3::ZERO, armature.inverse() * Quat::from_rotation_x(PI), Vec3::ONE)],
            order: vec![0, 1],
            joints: vec![0, 1],
            inverse_bind: vec![Mat4::IDENTITY; 2],
        };
        let sway = 3_f32.to_radians();
        let walk = moving_clip("Walk", 1, |t| {
            let model = Quat::from_rotation_z(sway * (TAU * t).sin()) * Quat::from_rotation_x(sway * (TAU * t).cos()) * Quat::from_rotation_x(PI);
            (armature.inverse() * Vec3::new(0.0, 1.0, t), (armature.inverse() * model).normalize())
        });
        let turn = moving_clip("Turn", 1, |t| (armature.inverse() * Vec3::Y, (armature.inverse() * Quat::from_rotation_y(t * FRAC_PI_2) * Quat::from_rotation_x(PI)).normalize()));
        let mut animator = Animator::new(Arc::new(skeleton), vec![walk, turn]);
        let mut graph = AnimationGraph::new("walk")
            .with_state(AnimationState::clip("walk", "Walk"))
            .with_state(AnimationState::clip("turn", "Turn"))
            .with_root_motion("Hips")
            .with_root_turn();
        for _ in 0..60 {
            let (_, turned) = graph.advance_turning(1.0 / 60.0, None, &mut animator);
            assert!(turned.angle_between(Quat::IDENTITY) < 0.5_f32.to_radians(), "rocked {} degrees", turned.angle_between(Quat::IDENTITY).to_degrees());
        }
        graph.state = "turn".into();
        graph.run = Run::default();
        let mut facing = Quat::IDENTITY;
        for _ in 0..30 {
            facing *= graph.advance_turning(1.0 / 60.0, None, &mut animator).1;
        }
        let turned = facing.angle_between(Quat::IDENTITY).to_degrees();
        assert!((turned - 45.0).abs() < 2.0, "half of a quarter turn: {turned}");
    }

    /// Turning on the spot about hips in front of the entity's origin, the hips stay put: the
    /// entity is turned about them, not about its origin.
    #[test]
    fn a_turn_on_the_spot_turns_about_the_root() {
        let mut animator = animator();
        animator.clips = vec![moving_clip("Turn", 0, |t| (Vec3::new(0.0, 1.0, 0.3), Quat::from_rotation_y(t * std::f32::consts::FRAC_PI_2)))];
        let mut graph = AnimationGraph::new("turn").with_state(AnimationState::clip("turn", "Turn")).with_root_motion("root").with_root_turn();
        let (mut at, mut facing) = (Vec3::ZERO, Quat::IDENTITY);
        let hips = |at: Vec3, facing: Quat, animator: &Animator| {
            let hips = at + facing * animator.pose[0].0;
            Vec3::new(hips.x, 0.0, hips.z)
        };
        graph.advance_turning(0.0, None, &mut animator);
        let before = hips(at, facing, &animator);
        for _ in 0..59 {
            let (went, turned) = graph.advance_turning(1.0 / 60.0, None, &mut animator);
            at += facing * went;
            facing = (facing * turned).normalize();
        }
        assert!(facing.angle_between(Quat::IDENTITY) > 1.0, "it turned");
        let after = hips(at, facing, &animator);
        assert!((after - before).length() < 0.05, "the hips slid {} m", (after - before).length());
    }

    /// A state played backwards ever so slowly stays where it is: a step a hair back from the
    /// start of the cycle, kept at the start, goes through no end of it.
    #[test]
    fn a_hair_backwards_goes_through_no_end_of_the_cycle() {
        let mut animator = animator();
        animator.clips = vec![bend_clip(2.0)];
        for turning in [true, false] {
            let mut graph = AnimationGraph::new("bend").with_state(AnimationState::clip("bend", "Bend").with_speed(-1e-7)).with_root_motion("root");
            graph.root_turn = turning;
            for _ in 0..3 {
                let (went, turned) = graph.advance_turning(1.0 / 60.0, None, &mut animator);
                assert!(went.length() < 1e-3 && turned.angle_between(Quat::IDENTITY) < 1e-3, "turning {turning}: {went}, {turned:?}");
            }
        }
    }

    /// An entity mirrored across the up axis walks the mirrored way around a bend, turning or
    /// not.
    #[test]
    fn a_mirrored_entity_walks_the_mirrored_way() {
        use crate::{app::App, time::Time};
        for turning in [false, true] {
            let mut app = App::new();
            app.init_resource::<Time>().add_systems(crate::app::Stage::PostUpdate, run_animation_graphs);
            app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_micros(8333)));
            let mut animator = animator();
            animator.clips = vec![bend_clip(2.0)];
            let mut graph = AnimationGraph::new("bend").with_state(AnimationState::clip("bend", "Bend")).with_root_motion("root");
            graph.root_turn = turning;
            let walker = app.world.spawn((graph, animator, Transform { scale: Vec3::new(-1.0, 1.0, 1.0), ..Transform::IDENTITY }));
            for _ in 0..119 {
                app.update();
            }
            let at = app.world.get::<Transform>(walker).unwrap().translation;
            assert!((at - Vec3::new(-2.0, 0.0, 2.0)).length() < 0.1, "turning {turning}: {at}");
        }
    }

    /// A frame many cycles long, with a root deep in a big skeleton, costs about what one cycle
    /// does: the whole cycles go the same way, worked out once.
    #[test]
    fn many_cycles_in_a_frame_cost_little() {
        let bones = 60;
        let skeleton = Skeleton {
            names: (0..bones).map(|i| format!("b{i}")).collect(),
            parents: (0..bones).map(|i: usize| i.checked_sub(1)).collect(),
            rest: vec![(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE); bones],
            order: (0..bones).collect(),
            joints: (0..bones).collect(),
            inverse_bind: vec![Mat4::IDENTITY; bones],
        };
        let times: Vec<f32> = (0..30).map(|i| i as f32 / 29.0).collect();
        let mut channels = Vec::new();
        for node in 0..bones {
            channels.push(Channel { node, property: Property::Translation, times: times.clone(), values: times.iter().map(|&t| [0.0, 0.0, t, 0.0]).collect(), step: false });
            channels.push(Channel { node, property: Property::Rotation, times: times.clone(), values: times.iter().map(|&t| Quat::from_rotation_y(t).to_array()).collect(), step: false });
        }
        let clip = Arc::new(AnimationClip { name: "Walk".into(), duration: 1.0, channels });
        let mut animator = Animator::new(Arc::new(skeleton), vec![clip]);
        let mut graph = AnimationGraph::new("walk").with_state(AnimationState::clip("walk", "Walk").with_speed(1e6)).with_root_motion("b40").with_root_turn();
        let started = std::time::Instant::now();
        for _ in 0..20 {
            let (went, turned) = graph.advance_turning(1.0 / 60.0, None, &mut animator);
            assert!(went.is_finite() && turned.is_finite());
        }
        assert!(started.elapsed() < std::time::Duration::from_millis(200), "{:?} for 20 frames", started.elapsed());
    }

    #[test]
    fn root_turn_is_saved_and_read() {
        let graph = AnimationGraph::new("walk").with_root_motion("Hips").with_root_turn();
        assert!(AnimationGraph::from_value(&graph.to_value()).unwrap().root_turn);
        let read = crate::reflect::json::parse(r#"{"root_motion": true}"#).unwrap();
        assert!(!AnimationGraph::from_value(&read).unwrap().root_turn, "off unless asked for");
    }

    #[test]
    fn a_graph_is_saved_and_read_as_data() {
        let graph = graph();
        let value = graph.to_value();
        let back = AnimationGraph::from_value(&value).unwrap();
        assert_eq!(back.states, graph.states);
        assert_eq!(back.transitions, graph.transitions);
        assert_eq!(back.state, "ground");
    }
}
