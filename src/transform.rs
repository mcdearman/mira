use glam::{Mat3, Mat4, Quat, Vec3};

use crate::{
    app::{App, Plugin, Stage},
    ecs::{Changed, Commands, Component, Entity, EntityCommands, Local, Query, Res, ResMut, With, Without, World},
    reflect::Reflect,
    relation::{self, Related, Relation},
    time::FixedTime,
};

/// Local position, rotation and scale. Relative to `Parent` if the entity has one.
///
/// Exported to native plugins as `mira.Transform`, so its layout is fixed: it must match
/// `MiraTransform` in `include/mira.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Transform", default)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Component for Transform {}

/// Whether `Transform` has the layout `include/mira.h` promises. It does wherever glam uses
/// SIMD for quaternions (every desktop target); elsewhere the component isn't exported.
const TRANSFORM_MATCHES_HEADER: bool = {
    use mira_plugin::sys::MiraTransform;
    size_of::<Transform>() == size_of::<MiraTransform>()
        && align_of::<Transform>() == align_of::<MiraTransform>()
        && std::mem::offset_of!(Transform, rotation)
            == std::mem::offset_of!(MiraTransform, rotation)
        && std::mem::offset_of!(Transform, scale) == std::mem::offset_of!(MiraTransform, scale)
};

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub fn from_xyz(x: f32, y: f32, z: f32) -> Self {
        Self::from_translation(Vec3::new(x, y, z))
    }

    pub fn from_translation(translation: Vec3) -> Self {
        Self {
            translation,
            ..Self::IDENTITY
        }
    }

    pub fn with_rotation(mut self, rotation: Quat) -> Self {
        self.rotation = rotation;
        self
    }

    pub fn with_scale(mut self, scale: Vec3) -> Self {
        self.scale = scale;
        self
    }

    /// Rotates so that `forward()` points at `target`, with `up` as near up as it can be. Looking
    /// straight along `up` (a camera looking straight down) turns the shortest way instead;
    /// looking at the very point it is at leaves it as it was.
    pub fn looking_at(mut self, target: Vec3, up: Vec3) -> Self {
        let forward = (target - self.translation).normalize_or_zero();
        if forward == Vec3::ZERO || !forward.is_finite() {
            return self;
        }
        let right = forward.cross(up).normalize_or_zero();
        self.rotation = if right == Vec3::ZERO || !right.is_finite() {
            Quat::from_rotation_arc(Vec3::NEG_Z, forward)
        } else {
            let up = right.cross(forward);
            Quat::from_mat3(&Mat3::from_cols(right, up, -forward))
        };
        self
    }

    /// Local -Z, the conventional "forward" in a right-handed, Y-up world.
    pub fn forward(&self) -> Vec3 {
        self.rotation * Vec3::NEG_Z
    }

    pub fn right(&self) -> Vec3 {
        self.rotation * Vec3::X
    }

    pub fn up(&self) -> Vec3 {
        self.rotation * Vec3::Y
    }

    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

/// World-space matrix, computed from `Transform` and the `Parent` chain during `PostUpdate`.
/// Added automatically to anything with a `Transform`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlobalTransform(pub Mat4);

impl Component for GlobalTransform {}

impl Default for GlobalTransform {
    fn default() -> Self {
        Self(Mat4::IDENTITY)
    }
}

/// Read by name as the `Transform` it comes to in the world (where the entity is, however it
/// is parented). It is not set by name: it is worked out from `Transform`, which is what to
/// set. A turn that a matrix scaled to nothing has none of reads as no turn.
impl Reflect for GlobalTransform {
    fn type_name() -> &'static str {
        "mira.GlobalTransform"
    }

    fn to_value(&self) -> crate::reflect::Value {
        let (scale, rotation, translation) = self.0.to_scale_rotation_translation();
        let rotation = if rotation.is_finite() { rotation } else { Quat::IDENTITY };
        Transform { translation, rotation, scale }.to_value()
    }

    fn from_value(_: &crate::reflect::Value) -> Result<Self, crate::reflect::ReflectError> {
        Err(crate::reflect::ReflectError::new(
            "mira.GlobalTransform is worked out each frame from mira.Transform (and the parents'): set that instead".to_owned(),
        ))
    }

    fn schema() -> crate::reflect::Schema {
        Transform::schema()
    }
}

impl GlobalTransform {
    pub fn translation(&self) -> Vec3 {
        self.0.w_axis.truncate()
    }

    pub fn forward(&self) -> Vec3 {
        self.0.transform_vector3(Vec3::NEG_Z).normalize()
    }
}

#[cfg(test)]
mod global_tests {
    use super::*;

    /// Where an entity is in the world is read by name, never set: it is worked out from
    /// `Transform`. One scaled to nothing reads as no turn, not as no number.
    #[test]
    fn world_positions_are_read_and_never_set_by_name() {
        let placed = GlobalTransform(Mat4::from_scale_rotation_translation(Vec3::ZERO, Quat::from_rotation_y(1.0), Vec3::X));
        let read = Transform::from_value(&placed.to_value()).unwrap();
        assert_eq!(read.rotation, Quat::IDENTITY);
        assert_eq!(read.translation, Vec3::X);
        let err = GlobalTransform::from_value(&Transform::IDENTITY.to_value()).unwrap_err();
        assert!(format!("{err}").contains("mira.Transform"), "{err}");
    }
}

/// What an entity is called, for people: in the app's tree, in logs, in what an agent is
/// told. Nothing in the engine goes by it, and two entities may have the same one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(name = "mira.Name")]
pub struct Name(pub String);

impl Component for Name {}

impl Name {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }
}

/// Makes this entity's `Transform` relative to another entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Reflect)]
#[reflect(name = "mira.Parent")]
pub struct Parent(pub Entity);

impl Component for Parent {}

impl Relation for Parent {
    fn target(&self) -> Entity {
        self.0
    }
}

/// The space an entity's `Transform` is in: that of the one it is under, or the world itself at
/// the top of the scene. For what moves an entity about the world, wherever it hangs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Within(Option<(Mat4, Mat4, Quat)>);

/// What says where an entity is that others are under, to a system: see [`Within::of`].
pub(crate) type Placed<'w> = (Query<'w, &'static GlobalTransform>, Query<'w, Entity, (With<Transform>, Without<GlobalTransform>)>);

impl Within {
    /// By what it is under, as that was last worked out. None where there is no saying: that one
    /// has only just come, and is given its place at the end of the frame, or is scaled to nothing.
    pub fn of(parent: Option<&Parent>, (placed, unplaced): &Placed) -> Option<Self> {
        let Some(Parent(parent)) = parent.copied() else { return Some(Self(None)) };
        Self::under(placed.get(parent), unplaced.contains(parent))
    }

    /// The same, of an entity of a world.
    pub fn at(world: &World, entity: Entity) -> Option<Self> {
        let Some(Parent(parent)) = world.get::<Parent>(entity).copied() else { return Some(Self(None)) };
        Self::under(world.get::<GlobalTransform>(parent), world.has::<Transform>(parent))
    }

    fn under(placed: Option<&GlobalTransform>, to_come: bool) -> Option<Self> {
        let Some(place) = placed else { return (!to_come).then_some(Self(None)) };
        let (back, turn) = (place.0.inverse(), place.0.to_scale_rotation_translation().1);
        (place.0.is_finite() && back.is_finite() && turn.is_finite()).then_some(Self(Some((place.0, back, turn.normalize()))))
    }

    /// A place in it, in the world; and a place in the world, in it.
    pub fn out(&self, at: Vec3) -> Vec3 {
        self.0.map_or(at, |(place, ..)| place.transform_point3(at))
    }

    pub fn back(&self, at: Vec3) -> Vec3 {
        self.0.map_or(at, |(_, back, _)| back.transform_point3(at))
    }

    /// The same of a turn.
    pub fn turn_out(&self, turn: Quat) -> Quat {
        self.0.map_or(turn, |(.., own)| (own * turn).normalize())
    }

    pub fn turn_back(&self, turn: Quat) -> Quat {
        self.0.map_or(turn, |(.., own)| (own.inverse() * turn).normalize())
    }
}

/// Smooths how an entity that is moved in `FixedUpdate` is drawn. Each frame it is drawn (its
/// `GlobalTransform`, and so whatever hangs under it) at a blend of the last two fixed steps, so
/// motion stays smooth when the display and simulation rates differ. Its `Transform` is not
/// touched: it stays the pose the last tick left, for the game and the simulation to read.
///
/// Only move such entities from the fixed stages, or call `Interpolate::reset` after teleporting
/// them: a write to its `Transform` from outside them is put back before the next step.
#[derive(Clone, Copy, Debug, Default, Reflect)]
#[reflect(name = "mira.Interpolate")]
pub struct Interpolate {
    /// `(previous, current)` simulated transforms. `None` until the first fixed step.
    #[reflect(skip)]
    steps: Option<(Transform, Transform)>,
    /// Where it is drawn this frame, in its parent's space: the blend of `steps`.
    #[reflect(skip)]
    shown: Option<Transform>,
    /// `reset` was called since the last tick was recorded.
    #[reflect(skip)]
    reset_since: bool,
    /// The last recorded tick came after a `reset`: the entity got there by a jump.
    #[reflect(skip)]
    jumped: bool,
}

impl Component for Interpolate {}

impl Interpolate {
    /// `(previous, current)`: the states of the last two ticks, once there have been any.
    pub fn steps(&self) -> Option<(Transform, Transform)> {
        self.steps
    }

    /// Where it is drawn this frame, in its parent's space: the blend of the last two ticks,
    /// once a frame has worked it out. Drawing, and nothing else, reads it.
    pub fn shown(&self) -> Option<Transform> {
        self.shown
    }

    /// How an entity with this `Transform` is drawn this frame, in its parent's space: where it is
    /// shown between ticks if it has an `Interpolate`, else its `Transform`.
    pub fn drawn(transform: &Transform, interpolate: Option<&Interpolate>) -> Transform {
        interpolate.and_then(|i| i.shown).unwrap_or(*transform)
    }

    /// Moves the recorded steps by `by`, for something that moves the entity outside its
    /// fixed steps (root motion) and would otherwise be put back.
    pub fn shift(&mut self, by: Vec3) {
        if let Some((previous, current)) = &mut self.steps {
            previous.translation += by;
            current.translation += by;
        }
        if let Some(shown) = &mut self.shown {
            shown.translation += by;
        }
    }

    /// Turns the recorded steps by `by`, as the entity is turned in its own space, for the
    /// same reason.
    pub fn turn(&mut self, by: Quat) {
        if let Some((previous, current)) = &mut self.steps {
            previous.rotation = (previous.rotation * by).normalize();
            current.rotation = (current.rotation * by).normalize();
        }
        if let Some(shown) = &mut self.shown {
            shown.rotation = (shown.rotation * by).normalize();
        }
    }

    /// Whether the entity has made no step since this was put on it, or was reset.
    pub(crate) fn is_new(&self) -> bool {
        self.steps.is_none()
    }

    /// Puts back recorded steps, for a restart checkpoint (`take::checkpoint`).
    pub(crate) fn set_steps(&mut self, steps: Option<(Transform, Transform)>) {
        self.steps = steps;
    }

    /// Forgets the recorded steps so the next one doesn't blend from the old location.
    pub fn reset(&mut self) {
        self.steps = None;
        self.shown = None;
        self.reset_since = true;
    }

    /// Whether the last recorded tick came after a [`Interpolate::reset`]: the entity got
    /// there by a jump (a teleport), so nothing should blend into it. A baked take marks it so.
    pub fn jumped(&self) -> bool {
        self.jumped
    }
}

fn restore_simulated_transforms(mut query: Query<(&mut Transform, &Interpolate)>) {
    for (mut transform, interpolate) in &mut query {
        if let Some((_, current)) = interpolate.steps {
            *transform = current;
        }
    }
}

pub(crate) fn record_simulated_transforms(mut query: Query<(&Transform, &mut Interpolate)>) {
    for (transform, mut interpolate) in &mut query {
        let previous = interpolate.steps.map_or(*transform, |(_, current)| current);
        interpolate.steps = Some((previous, *transform));
        interpolate.jumped = std::mem::take(&mut interpolate.reset_since);
    }
}

/// Works out where each `Interpolate` entity is drawn this frame. Only drawing reads it
/// (`propagate_transforms` puts it in `GlobalTransform`); its `Transform` stays simulated.
pub(crate) fn interpolate_transforms(
    fixed: Option<Res<FixedTime>>,
    mut query: Query<&mut Interpolate>,
) {
    // Without a fixed timestep there is nothing to blend between.
    let Some(fixed) = fixed else {
        return;
    };
    let t = fixed.overstep_fraction();
    for mut interpolate in &mut query {
        if let Some((previous, current)) = interpolate.steps {
            interpolate.shown = Some(Transform {
                translation: previous.translation.lerp(current.translation, t),
                rotation: previous.rotation.slerp(current.rotation, t),
                scale: previous.scale.lerp(current.scale, t),
            });
        }
    }
}

/// The entities whose `Parent` is this one, in entity order. The engine keeps it up to date
/// from the `Parent` components every frame; read it, and change `Parent` to change it.
/// `Parent` is a [relation](crate::relation), and this is the way back along it.
pub type Children = Related<Parent>;

/// Despawns an entity and everything below it in the hierarchy. Returns how many entities
/// were despawned.
pub fn despawn_recursive(world: &mut World, entity: Entity) -> usize {
    relation::despawn_with_related::<Parent>(world, entity)
}

/// Hierarchy operations on an entity being commanded.
pub trait HierarchyCommands {
    /// Makes this entity a child of `parent`: its `Transform` becomes relative to it.
    fn set_parent(&mut self, parent: Entity) -> &mut Self;
    /// Makes this entity a root again.
    fn remove_parent(&mut self) -> &mut Self;
    /// Despawns this entity and everything below it.
    fn despawn_recursive(&mut self);
}

impl HierarchyCommands for EntityCommands<'_> {
    fn set_parent(&mut self, parent: Entity) -> &mut Self {
        self.insert(Parent(parent))
    }

    fn remove_parent(&mut self) -> &mut Self {
        self.remove::<Parent>()
    }

    fn despawn_recursive(&mut self) {
        self.add(|world, entity| {
            despawn_recursive(world, entity);
        });
    }
}

pub(crate) fn add_global_transforms(
    mut commands: Commands,
    mut unsettled: ResMut<Unsettled>,
    query: Query<Entity, (With<Transform>, Without<GlobalTransform>)>,
) {
    for entity in &query {
        commands.entity(entity).insert(GlobalTransform::default());
        // Its matrix is to be worked out once it has one, written to or not.
        unsettled.0.push((entity, 0));
    }
}

/// Entities whose matrix is to be worked out though their `Transform` was not written: one
/// just given a `GlobalTransform`, or one a `Parent` was taken from, which stands on its own
/// now. With each, how many times it has been looked for without its matrix being there.
#[derive(Default)]
pub(crate) struct Unsettled(Vec<(Entity, u8)>);

fn unparented(world: &mut World, entity: Entity) {
    if let Some(unsettled) = world.get_resource_mut::<Unsettled>() {
        unsettled.0.push((entity, 0));
    }
}

type RootOfATree = (With<GlobalTransform>, Without<Parent>, With<Children>);
type WrittenOnItsOwn = (Changed<Transform>, Without<Parent>, Without<Children>);
type DrawnBetweenTicks = (With<Interpolate>, With<GlobalTransform>, Without<Parent>, Without<Children>);

/// Works out the world-space matrices. A tree is walked down from its root, so each entity
/// in one costs one matrix multiply however deep it is; an entity whose parent is gone, or
/// has no transform, is treated as a root. An entity that stands on its own, with no parent
/// and no children, is looked at only when its `Transform` has been written: most of a big
/// scene is such entities, and most of them at rest.
///
/// This is where things are drawn: an `Interpolate` entity is placed where it is shown this
/// frame, between its last two ticks, and what hangs under it with it.
pub(crate) fn propagate_transforms(
    roots: Query<Entity, RootOfATree>,
    parented: Query<(Entity, &Parent), With<GlobalTransform>>,
    alone: Query<Entity, WrittenOnItsOwn>,
    drawn: Query<Entity, DrawnBetweenTicks>,
    unsettled: ResMut<Unsettled>,
    nodes: Query<(&Transform, &mut GlobalTransform, Option<&Children>, Option<&Interpolate>)>,
    pending: Local<Vec<(Entity, Mat4)>>,
) {
    propagate(roots, parented, alone.iter().chain(drawn.iter()), unsettled, nodes, pending, true);
}

/// The same, for the simulation when no frame runs (`Stage::Settle`): where things are as the
/// last tick left them, with nothing blended.
fn settle_transforms(
    roots: Query<Entity, RootOfATree>,
    parented: Query<(Entity, &Parent), With<GlobalTransform>>,
    alone: Query<Entity, WrittenOnItsOwn>,
    drawn: Query<Entity, DrawnBetweenTicks>,
    unsettled: ResMut<Unsettled>,
    nodes: Query<(&Transform, &mut GlobalTransform, Option<&Children>, Option<&Interpolate>)>,
    pending: Local<Vec<(Entity, Mat4)>>,
) {
    propagate(roots, parented, alone.iter().chain(drawn.iter()), unsettled, nodes, pending, false);
}

#[allow(clippy::too_many_arguments)]
fn propagate(
    roots: Query<Entity, RootOfATree>,
    parented: Query<(Entity, &Parent), With<GlobalTransform>>,
    alone: impl Iterator<Item = Entity>,
    mut unsettled: ResMut<Unsettled>,
    mut nodes: Query<(&Transform, &mut GlobalTransform, Option<&Children>, Option<&Interpolate>)>,
    mut pending: Local<Vec<(Entity, Mat4)>>,
    shown: bool,
) {
    pending.clear();
    pending.extend(roots.iter().chain(alone).map(|entity| (entity, Mat4::IDENTITY)));
    unsettled.0.retain_mut(|(entity, looked)| {
        // One in a tree is reached from its root. One whose matrix is not there yet is looked
        // for once more, and after that is taken to be gone.
        if nodes.contains(*entity) {
            if !parented.contains(*entity) {
                pending.push((*entity, Mat4::IDENTITY));
            }
            return false;
        }
        *looked += 1;
        *looked < 2
    });
    for (entity, parent) in &parented {
        if !nodes.contains(parent.0) {
            pending.push((entity, Mat4::IDENTITY));
        }
    }
    while let Some((entity, parent_matrix)) = pending.pop() {
        let Some((transform, mut global, children, interpolate)) = nodes.get_mut(entity) else {
            continue;
        };
        let local = interpolate.and_then(|i| i.shown).filter(|_| shown).unwrap_or(*transform);
        let matrix = parent_matrix * local.matrix();
        // Only write on change so `Changed<GlobalTransform>` stays meaningful.
        if global.0 != matrix {
            global.0 = matrix;
        }
        if let Some(children) = children {
            pending.extend(children.iter().map(|child| (child, matrix)));
        }
    }
}

/// Where an entity is in the world as of the last frame, or, if it has only just come, as it is
/// about to be worked out: to the last figure the same, or it would seem to move as it is.
pub(crate) fn place_of(world: &World, entity: Entity) -> Option<Mat4> {
    let (mut below, mut over) = (entity, Vec::new());
    // No deeper than any scene is: one that goes round in a ring must not hang here.
    let top = loop {
        if let Some(global) = world.get::<GlobalTransform>(below) {
            break global.0;
        }
        let Some(own) = world.get::<Transform>(below).filter(|_| over.len() < 64) else { break Mat4::IDENTITY };
        over.push(own.matrix());
        let Some(parent) = world.get::<Parent>(below) else { break Mat4::IDENTITY };
        below = parent.0;
    };
    (world.has::<GlobalTransform>(entity) || !over.is_empty()).then(|| over.iter().rev().fold(top, |top, own| top * *own))
}

/// What puts the parts of things in their places each frame (a vehicle its wheels) just before
/// it is worked out where everything is. They are run from here, and not as systems that must
/// come first: those would hold that back, and what reads it, until after what other plugins
/// add in between.
#[derive(Default)]
pub(crate) struct Placing(pub Vec<fn(&mut World)>);

pub(crate) fn place_children(world: &mut World) {
    for place in world.get_resource::<Placing>().map_or(Vec::new(), |all| all.0.clone()) {
        place(world);
    }
}

pub struct TransformPlugin;

impl Plugin for TransformPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Transform>()
            .register_type::<Parent>()
            .register_type::<Name>()
            .register_type::<Interpolate>()
            .register_unsaved_type::<GlobalTransform>();
        if TRANSFORM_MATCHES_HEADER {
            app.world.export_component::<Transform>("mira.Transform");
        } else {
            log::warn!("Transform has an unexpected layout here; native plugins can't use it");
        }
        app.world.init_resource::<Unsettled>();
        app.world.init_resource::<Placing>();
        app.world.on_remove::<Parent>(unparented);
        app.add_systems(Stage::FixedFirst, restore_simulated_transforms)
            .add_systems(Stage::FixedLast, record_simulated_transforms)
            .add_systems(
                Stage::PostUpdate,
                (
                    place_children,
                    interpolate_transforms,
                    add_global_transforms,
                    relation::sync::<Parent>,
                    propagate_transforms,
                ),
            )
            .add_systems(Stage::Settle, (add_global_transforms, relation::sync::<Parent>, settle_transforms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;

    /// Whatever plugins come after: animation reads where things are this frame, not last.
    #[test]
    fn where_things_are_is_known_to_what_is_added_after_whatever_places_children() {
        #[derive(Default)]
        struct Seen(f32);
        fn read(children: Query<&GlobalTransform, With<Parent>>, mut seen: ResMut<Seen>) {
            seen.0 = children.iter().next().map_or(0.0, |place| place.0.w_axis.x);
        }
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(TransformPlugin).init_resource::<Seen>();
        app.add_systems(Stage::PostUpdate, read).add_plugins(crate::physics::PhysicsPlugin);
        let parent = app.world.spawn(Transform::IDENTITY);
        app.world.spawn((Transform::IDENTITY, Parent(parent)));
        for x in 1..4 {
            app.world.get_mut::<Transform>(parent).unwrap().translation.x = x as f32;
            app.update();
            assert_eq!(app.world.resource::<Seen>().0, x as f32);
        }
    }

    /// Looking straight down (along `up`), or at the point it is at, is a rotation, never NaN.
    #[test]
    fn looking_straight_down_or_at_itself_is_not_nan() {
        let down = Transform::from_xyz(0.0, 10.0, 0.0).looking_at(Vec3::ZERO, Vec3::Y);
        assert!(down.rotation.is_finite());
        assert!(down.forward().abs_diff_eq(Vec3::NEG_Y, 1e-4), "{:?}", down.forward());
        let up = Transform::from_xyz(0.0, -10.0, 0.0).looking_at(Vec3::ZERO, Vec3::Y);
        assert!(up.forward().abs_diff_eq(Vec3::Y, 1e-4));
        assert_eq!(Transform::IDENTITY.looking_at(Vec3::ZERO, Vec3::Y).rotation, Quat::IDENTITY);
        // The ordinary case is as it was.
        let ahead = Transform::from_xyz(0.0, 0.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y);
        assert!(ahead.forward().abs_diff_eq(Vec3::NEG_Z, 1e-5));
        assert!(ahead.up().abs_diff_eq(Vec3::Y, 1e-5));
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(TransformPlugin);
        app
    }

    fn children(app: &App, entity: Entity) -> Option<Vec<Entity>> {
        app.world
            .get::<Children>(entity)
            .map(|c| c.iter().collect())
    }

    fn global(app: &App, entity: Entity) -> Vec3 {
        app.world
            .get::<GlobalTransform>(entity)
            .unwrap()
            .translation()
    }

    #[test]
    fn children_follow_the_parent_links() {
        let mut app = app();
        let parent = app.world.spawn(Transform::IDENTITY);
        let other = app.world.spawn(Transform::IDENTITY);
        let kids: Vec<Entity> = (0..3)
            .map(|_| app.world.spawn((Transform::IDENTITY, Parent(parent))))
            .collect();
        app.update();
        assert_eq!(children(&app, parent), Some(kids.clone()));
        assert_eq!(children(&app, other), None);

        // Moved to another parent.
        app.world.insert(kids[1], Parent(other));
        app.update();
        assert_eq!(children(&app, parent), Some(vec![kids[0], kids[2]]));
        assert_eq!(children(&app, other), Some(vec![kids[1]]));

        // Despawned, and made a root again.
        app.world.despawn(kids[0]);
        app.world.remove::<Parent>(kids[1]);
        app.update();
        assert_eq!(children(&app, parent), Some(vec![kids[2]]));
        assert_eq!(children(&app, other), None, "the last child left");
    }

    #[test]
    fn children_only_change_when_the_links_do() {
        #[derive(Default)]
        struct Changes(usize);
        let mut app = app();
        app.init_resource::<Changes>().add_systems(
            Stage::Last,
            |changed: Query<Entity, Changed<Children>>, mut count: ResMut<Changes>| {
                count.0 += changed.count();
            },
        );
        let parent = app.world.spawn(Transform::IDENTITY);
        let child = app.world.spawn((Transform::IDENTITY, Parent(parent)));
        app.update();
        assert_eq!(app.world.resource::<Changes>().0, 1);
        for _ in 0..5 {
            app.world.get_mut::<Transform>(child).unwrap().translation.x += 1.0;
            app.update();
        }
        assert_eq!(
            app.world.resource::<Changes>().0,
            1,
            "moving things isn't a change of family"
        );
    }

    #[test]
    fn transforms_combine_down_any_depth() {
        let mut app = app();
        let root = app
            .world
            .spawn(Transform::from_xyz(1.0, 0.0, 0.0).with_scale(Vec3::splat(2.0)));
        let child = app
            .world
            .spawn((Transform::from_xyz(0.0, 1.0, 0.0), Parent(root)));
        let grandchild = app
            .world
            .spawn((Transform::from_xyz(0.0, 0.0, 1.0), Parent(child)));
        // A chain much longer than anything real, each link one unit further along X.
        let mut link = app.world.spawn(Transform::IDENTITY);
        let chain_root = link;
        for _ in 0..500 {
            link = app
                .world
                .spawn((Transform::from_xyz(1.0, 0.0, 0.0), Parent(link)));
        }
        app.update();
        assert_eq!(
            global(&app, child),
            Vec3::new(1.0, 2.0, 0.0),
            "scaled by its parent"
        );
        assert_eq!(global(&app, grandchild), Vec3::new(1.0, 2.0, 2.0));
        assert_eq!(global(&app, link), Vec3::new(500.0, 0.0, 0.0));

        // Moving a root moves everything under it, the same frame.
        app.world.get_mut::<Transform>(root).unwrap().translation.x = 10.0;
        app.world
            .get_mut::<Transform>(chain_root)
            .unwrap()
            .translation
            .y = 3.0;
        app.update();
        assert_eq!(global(&app, grandchild), Vec3::new(10.0, 2.0, 2.0));
        assert_eq!(global(&app, link), Vec3::new(500.0, 3.0, 0.0));
    }

    #[test]
    fn an_entity_whose_parent_is_gone_stands_on_its_own() {
        let mut app = app();
        let parent = app.world.spawn(Transform::from_xyz(5.0, 0.0, 0.0));
        let child = app
            .world
            .spawn((Transform::from_xyz(1.0, 0.0, 0.0), Parent(parent)));
        let no_place = app.world.spawn_empty();
        let under_nothing = app
            .world
            .spawn((Transform::from_xyz(2.0, 0.0, 0.0), Parent(no_place)));
        app.update();
        assert_eq!(global(&app, child).x, 6.0);
        assert_eq!(
            global(&app, under_nothing).x,
            2.0,
            "a parent with no transform doesn't move it"
        );

        app.world.despawn(parent);
        app.update();
        assert_eq!(global(&app, child).x, 1.0);
    }

    #[test]
    fn an_entity_on_its_own_is_worked_out_only_when_it_is_written() {
        #[derive(Default)]
        struct Written(usize);
        let mut app = app();
        app.world.init_resource::<Written>();
        app.add_systems(Stage::Last, |written: Query<Entity, crate::ecs::Changed<GlobalTransform>>, mut count: ResMut<Written>| {
            count.0 += written.count();
        });
        let alone = app.world.spawn(Transform::from_xyz(3.0, 0.0, 0.0));
        let parent = app.world.spawn(Transform::from_xyz(5.0, 0.0, 0.0));
        let child = app.world.spawn((Transform::from_xyz(1.0, 0.0, 0.0), Parent(parent)));
        // Its matrix comes a frame after it does, and is worked out though nothing wrote to it.
        app.update();
        app.update();
        assert_eq!(global(&app, alone).x, 3.0);
        // At rest, nothing is written.
        app.world.resource_mut::<Written>().0 = 0;
        app.update();
        assert_eq!(app.world.resource::<Written>().0, 0);
        // Written, it follows.
        app.world.get_mut::<Transform>(alone).unwrap().translation.x = 4.0;
        app.update();
        assert_eq!(global(&app, alone).x, 4.0);
        assert_eq!(app.world.resource::<Written>().0, 1);
        // A child whose parent is taken from it stands on its own, though it was not written.
        assert_eq!(global(&app, child).x, 6.0);
        app.world.remove::<Parent>(child);
        app.update();
        assert_eq!(global(&app, child).x, 1.0);
        // And is one of those on its own from then on.
        app.world.get_mut::<Transform>(child).unwrap().translation.x = 2.0;
        app.update();
        assert_eq!(global(&app, child).x, 2.0);
    }

    #[test]
    fn despawning_recursively_takes_the_whole_subtree() {
        let mut app = app();
        let root = app.world.spawn(Transform::IDENTITY);
        let branch = app.world.spawn((Transform::IDENTITY, Parent(root)));
        let leaf = app.world.spawn((Transform::IDENTITY, Parent(branch)));
        let bystander = app.world.spawn(Transform::IDENTITY);
        app.update();
        // Added since `Children` was last rebuilt: still part of the tree.
        let late = app.world.spawn((Transform::IDENTITY, Parent(leaf)));

        assert_eq!(despawn_recursive(&mut app.world, branch), 3);
        for gone in [branch, leaf, late] {
            assert!(!app.world.contains_entity(gone));
        }
        assert!(app.world.contains_entity(root) && app.world.contains_entity(bystander));
        app.update();
        assert_eq!(children(&app, root), None);

        // Through commands.
        let child = app.world.spawn((Transform::IDENTITY, Parent(root)));
        app.add_systems(Stage::Update, move |mut commands: Commands| {
            commands.entity(root).despawn_recursive();
        });
        app.update();
        assert!(!app.world.contains_entity(root) && !app.world.contains_entity(child));
        assert_eq!(despawn_recursive(&mut app.world, root), 0, "already gone");
    }

    #[test]
    fn parents_can_be_set_through_commands() {
        let mut app = app();
        let parent = app.world.spawn(Transform::from_xyz(0.0, 4.0, 0.0));
        let child = app.world.spawn(Transform::IDENTITY);
        app.add_systems(
            Stage::Update,
            move |mut commands: Commands, mut done: Local<bool>| {
                if !std::mem::replace(&mut *done, true) {
                    commands.entity(child).set_parent(parent);
                }
            },
        );
        app.update();
        assert_eq!(global(&app, child).y, 4.0);
        assert_eq!(children(&app, parent), Some(vec![child]));

        app.add_systems(Stage::Update, move |mut commands: Commands| {
            commands.entity(child).remove_parent();
        });
        app.update();
        assert_eq!(global(&app, child).y, 0.0);
    }
}
