//! Bindings for writing mira native plugins in Rust.
//!
//! A plugin is a `cdylib` crate that depends on this one (and not on the engine, so it builds
//! in a second or two) and calls [`export_plugin!`]:
//!
//! ```ignore
//! use mira_plugin::{App, Component, Error, Stage, System, Transform};
//!
//! static mut TRANSFORM: Option<Component<Transform>> = None;
//!
//! fn load(app: &mut App) -> Result<(), Error> {
//!     let transform = app.lookup::<Transform>("mira.Transform")?;
//!     app.add_system("rise", Stage::Update, &[transform.write()], rise)
//! }
//!
//! fn rise(system: &mut System) {
//!     let dt = system.delta();
//!     while let Some((_entity, [transform])) = system.next() {
//!         let transform = unsafe { &mut *transform.cast::<Transform>() };
//!         transform.translation[1] += dt;
//!     }
//! }
//!
//! mira_plugin::export_plugin!(load);
//! ```
//!
//! `load` runs when the plugin is first loaded and again after every hot reload. Component
//! values and [`App::state`] blocks survive a reload; the plugin's own statics do not.
//!
//! The interface itself is C (see `include/mira.h` and [`sys`]); this crate is a thin layer
//! over it, and plugins in other languages use the header directly.

pub mod sys;

use std::{
    ffi::c_void,
    fmt,
    marker::PhantomData,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::atomic::{AtomicPtr, Ordering},
};

pub use sys::{
    MiraBody as Body, MiraCamera as Camera, MiraCollider as Collider, MiraContact as Contact,
    MiraLight as Light, MiraMaterial as Material, MiraQuat as Quat, MiraRayHit as RayHit,
    MiraTransform as Transform, MiraVertex as Vertex,
};

static API: AtomicPtr<sys::MiraApi> = AtomicPtr::new(std::ptr::null_mut());

fn api() -> &'static sys::MiraApi {
    let api = API.load(Ordering::Relaxed);
    assert!(
        !api.is_null(),
        "the mira API is only available while the plugin is loaded"
    );
    // SAFETY: the engine keeps the table alive until `mira_plugin_unload` returns.
    unsafe { &*api }
}

#[derive(Debug)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Self(message.to_owned())
    }
}

/// An entity handle. Valid until the entity is despawned.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Entity(pub u64);

/// When in the frame a system runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Once, the first time the plugin is loaded (not again on reload).
    Startup = sys::MIRA_STAGE_STARTUP as isize,
    First = sys::MIRA_STAGE_FIRST as isize,
    PreUpdate = sys::MIRA_STAGE_PRE_UPDATE as isize,
    /// Fixed timestep: zero or more times per frame.
    FixedUpdate = sys::MIRA_STAGE_FIXED_UPDATE as isize,
    Update = sys::MIRA_STAGE_UPDATE as isize,
    PostUpdate = sys::MIRA_STAGE_POST_UPDATE as isize,
    Last = sys::MIRA_STAGE_LAST as isize,
}

/// A component whose values are `T`.
pub struct Component<T> {
    id: sys::MiraComponent,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Clone for Component<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Component<T> {}

impl<T> Component<T> {
    pub fn id(self) -> sys::MiraComponent {
        self.id
    }

    fn term(self, access: u32) -> Term {
        Term(sys::MiraTerm {
            component: self.id,
            access,
        })
    }

    /// Visit entities that have this component, and get a pointer to read it.
    pub fn read(self) -> Term {
        self.term(sys::MIRA_READ)
    }

    /// Visit entities that have this component, and get a pointer to change it.
    pub fn write(self) -> Term {
        self.term(sys::MIRA_WRITE)
    }

    /// Only visit entities that have this component.
    pub fn with(self) -> Term {
        self.term(sys::MIRA_WITH)
    }

    /// Only visit entities that don't have this component.
    pub fn without(self) -> Term {
        self.term(sys::MIRA_WITHOUT)
    }

    /// Get a pointer to this component, or null on an entity that hasn't it, without
    /// keeping any entity out.
    pub fn maybe_read(self) -> Term {
        self.term(sys::MIRA_MAYBE_READ)
    }

    /// As [`maybe_read`](Self::maybe_read), to change it.
    pub fn maybe_write(self) -> Term {
        self.term(sys::MIRA_MAYBE_WRITE)
    }

    /// Only visit entities whose component was added or changed since the system last ran.
    pub fn changed(self) -> Term {
        self.term(sys::MIRA_CHANGED)
    }

    /// Only visit entities whose component was added since the system last ran.
    pub fn added(self) -> Term {
        self.term(sys::MIRA_ADDED)
    }
}

/// One part of a system's query. Made by the methods on [`Component`].
#[repr(transparent)]
#[derive(Clone, Copy, Debug)]
pub struct Term(sys::MiraTerm);

/// What one field of a component holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldType {
    F32 = sys::MIRA_FIELD_F32 as isize,
    F64 = sys::MIRA_FIELD_F64 as isize,
    I32 = sys::MIRA_FIELD_I32 as isize,
    I64 = sys::MIRA_FIELD_I64 as isize,
    U8 = sys::MIRA_FIELD_U8 as isize,
    U32 = sys::MIRA_FIELD_U32 as isize,
    /// One byte; zero is false.
    Bool = sys::MIRA_FIELD_BOOL as isize,
    /// An [`Entity`]. Scenes keep it pointing at the right entity.
    Entity = sys::MIRA_FIELD_ENTITY as isize,
}

/// One field of a component, for [`App::describe`]: `count` values of one type (more than one
/// for a vector or an array) starting `offset` bytes in. Use `std::mem::offset_of!` for the
/// offset.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub name: &'static str,
    pub field_type: FieldType,
    pub count: u32,
    pub offset: usize,
}

impl Field {
    pub fn new(name: &'static str, field_type: FieldType, offset: usize) -> Self {
        Self {
            name,
            field_type,
            count: 1,
            offset,
        }
    }

    /// `count` values in a row: a vector or an array.
    pub fn array(name: &'static str, field_type: FieldType, count: u32, offset: usize) -> Self {
        Self {
            name,
            field_type,
            count,
            offset,
        }
    }
}

/// An image, from [`System::load_image`]. Just a number, so it can be kept in [`App::state`].
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image(pub u32);

/// A sound, from [`System::sound_tone`] or [`System::load_sound`].
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound(pub u32);

/// What `System::action` says of an action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActionState {
    /// Held down now.
    pub held: bool,
    /// Pressed this frame.
    pub pressed: bool,
    /// Let go this frame.
    pub released: bool,
}

/// A sound that is playing, from [`System::play_sound`].
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Voice(pub u64);

/// An event type whose events are `T`, from [`App::event`].
pub struct Event<T> {
    id: sys::MiraEvent,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Clone for Event<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Event<T> {}

impl Default for Camera {
    fn default() -> Self {
        Self {
            fov_y: 60f32.to_radians(),
            near: 0.1,
            active: 1,
        }
    }
}

impl Default for Light {
    fn default() -> Self {
        Self {
            color: [1.0; 3],
            intensity: 3.0,
            shadows: 1,
        }
    }
}

impl Collider {
    fn of(shape: u32, size: [f32; 3]) -> Self {
        Self {
            shape,
            size,
            friction: 0.5,
            restitution: 0.0,
            sensor: 0,
        }
    }

    pub fn sphere(radius: f32) -> Self {
        Self::of(sys::MIRA_COLLIDER_SPHERE, [radius, 0.0, 0.0])
    }

    /// A box with the given half extents.
    pub fn cuboid(half: [f32; 3]) -> Self {
        Self::of(sys::MIRA_COLLIDER_BOX, half)
    }

    /// An upright capsule.
    pub fn capsule(height: f32, radius: f32) -> Self {
        Self::of(sys::MIRA_COLLIDER_CAPSULE, [radius, height, 0.0])
    }

    /// Everything below the entity's position.
    pub fn ground() -> Self {
        Self::of(sys::MIRA_COLLIDER_GROUND, [0.0; 3])
    }
}

impl Body {
    fn of(kind: u32) -> Self {
        Self {
            kind,
            mass: 0.0,
            velocity: [0.0; 3],
            lock_rotation: 0,
        }
    }

    /// Moved by gravity, forces and collisions.
    pub fn dynamic() -> Self {
        Self::of(sys::MIRA_BODY_DYNAMIC)
    }

    /// Moved only by its velocity; pushes other bodies and is never pushed.
    pub fn kinematic() -> Self {
        Self::of(sys::MIRA_BODY_KINEMATIC)
    }

    /// Moved by setting its transform; pushes other bodies and is never pushed.
    pub fn animated() -> Self {
        Self::of(sys::MIRA_BODY_ANIMATED)
    }
}

/// A further query of a system, from [`App::add_query`].
#[derive(Clone, Copy, Debug)]
pub struct Query {
    index: u32,
    pointers: usize,
}

/// A key, by its position on a US keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key(pub u32);

impl Key {
    pub const SPACE: Key = Key(sys::MIRA_KEY_SPACE);
    pub const ENTER: Key = Key(sys::MIRA_KEY_ENTER);
    pub const ESCAPE: Key = Key(sys::MIRA_KEY_ESCAPE);
    pub const TAB: Key = Key(sys::MIRA_KEY_TAB);
    pub const BACKSPACE: Key = Key(sys::MIRA_KEY_BACKSPACE);
    pub const LEFT: Key = Key(sys::MIRA_KEY_LEFT);
    pub const RIGHT: Key = Key(sys::MIRA_KEY_RIGHT);
    pub const UP: Key = Key(sys::MIRA_KEY_UP);
    pub const DOWN: Key = Key(sys::MIRA_KEY_DOWN);
    pub const LEFT_SHIFT: Key = Key(sys::MIRA_KEY_LEFT_SHIFT);
    pub const RIGHT_SHIFT: Key = Key(sys::MIRA_KEY_RIGHT_SHIFT);
    pub const LEFT_CONTROL: Key = Key(sys::MIRA_KEY_LEFT_CONTROL);
    pub const RIGHT_CONTROL: Key = Key(sys::MIRA_KEY_RIGHT_CONTROL);
    pub const LEFT_ALT: Key = Key(sys::MIRA_KEY_LEFT_ALT);
    pub const RIGHT_ALT: Key = Key(sys::MIRA_KEY_RIGHT_ALT);

    /// A letter key, `'a'..='z'` in either case.
    pub fn letter(letter: char) -> Option<Key> {
        let letter = letter.to_ascii_lowercase();
        letter
            .is_ascii_lowercase()
            .then(|| Key(sys::MIRA_KEY_A + (letter as u32 - 'a' as u32)))
    }

    /// A key on the digit row, 0 to 9.
    pub fn digit(digit: u32) -> Option<Key> {
        (digit <= 9).then(|| Key(sys::MIRA_KEY_0 + digit))
    }

    /// F1 to F12.
    pub fn function(number: u32) -> Option<Key> {
        (1..=12)
            .contains(&number)
            .then(|| Key(sys::MIRA_KEY_F1 + number - 1))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left = sys::MIRA_MOUSE_LEFT as isize,
    Right = sys::MIRA_MOUSE_RIGHT as isize,
    Middle = sys::MIRA_MOUSE_MIDDLE as isize,
}

/// A mesh, shared between the entities drawn with it. Create it once and keep the handle in
/// [`App::state`]; it is just a number, so it survives a reload there.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mesh(pub u32);

impl Default for Material {
    fn default() -> Self {
        Self {
            color: [1.0; 4],
            emissive: [0.0; 3],
            roughness: 0.8,
            metallic: 0.0,
        }
    }
}

/// Types that are valid as any bit pattern, including all zeros, so the engine can hand out
/// zeroed memory for them.
///
/// # Safety
/// Every bit pattern of the right size must be a valid value: no references, no `bool`, no
/// enums, no padding-sensitive invariants.
pub unsafe trait Plain: Copy + 'static {}

macro_rules! impl_plain {
    ($($t:ty),*) => { $(unsafe impl Plain for $t {})* };
}
impl_plain!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize, f32, f64);
unsafe impl Plain for Mesh {}
unsafe impl Plain for Image {}
unsafe impl<T: Plain, const N: usize> Plain for [T; N] {}

/// The app being set up. Only exists inside the plugin's `load` function.
pub struct App {
    raw: *mut sys::MiraApp,
}

struct Callback {
    run: fn(&mut System),
    pointers: usize,
}

impl App {
    /// Says the game needs a part of the engine not every game has: `voxels`. Ask the first
    /// time the plugin loads.
    pub fn require(&mut self, part: &str) -> Result<(), Error> {
        // SAFETY: called during load with the engine's pointer; the engine copies the name.
        let status = unsafe { (api().require)(self.raw, part.as_ptr(), part.len()) };
        if status == 0 { Ok(()) } else { Err(Error(format!("there is no part of the engine called `{part}`"))) }
    }

    /// Sets one of the engine's settings, before the game runs: `view_mode` (`sys::MIRA_VIEW_`),
    /// `ray_tracing`, `multisampling`, `taa`, `bloom`, `vignette`, `grain`, `sharpen`,
    /// `exposure`, `contrast`, `saturation`, `render_scale`, `mouse_as_finger`,
    /// `swipe_distance`. See `setting` in `include/mira.h`.
    pub fn setting(&mut self, name: &str, value: f64) -> Result<(), Error> {
        // SAFETY: called during load with the engine's pointer; the engine copies the name.
        let status = unsafe { (api().setting)(self.raw, name.as_ptr(), name.len(), value) };
        if status == 0 { Ok(()) } else { Err(Error(format!("the setting `{name}` can't be {value}"))) }
    }

    /// Binds an action to a key, button or gesture by its name (`KeyW`, `MouseLeft`,
    /// `SwipeUp`, `Tap`, `PadSouth`), besides what it is bound to already.
    pub fn bind_action(&mut self, action: &str, binding: &str) -> Result<(), Error> {
        // SAFETY: as above.
        let status = unsafe { (api().action_bind)(self.raw, action.as_ptr(), action.len(), binding.as_ptr(), binding.len()) };
        if status == 0 { Ok(()) } else { Err(Error(format!("`{action}` can't be bound to `{binding}`"))) }
    }

    /// Binds an axis to a pair: `less` pulls it toward -1, `more` toward 1.
    pub fn bind_axis(&mut self, axis: &str, less: &str, more: &str) -> Result<(), Error> {
        // SAFETY: as above.
        let status = unsafe {
            (api().action_bind_axis)(self.raw, axis.as_ptr(), axis.len(), less.as_ptr(), less.len(), more.as_ptr(), more.len())
        };
        if status == 0 { Ok(()) } else { Err(Error(format!("`{axis}` can't be bound to `{less}` and `{more}`"))) }
    }

    /// Defines a component stored as the bytes of `T`, or finds it if this plugin defined it
    /// before a reload (its values are kept as long as `T`'s size and alignment are unchanged).
    pub fn register<T: Copy + 'static>(&mut self, name: &str) -> Result<Component<T>, Error> {
        // SAFETY: called inside `load` with the engine's app pointer.
        let id = unsafe {
            (api().component_register)(
                self.raw,
                name.as_ptr(),
                name.len(),
                size_of::<T>(),
                align_of::<T>(),
                None,
            )
        };
        if id == 0 {
            return Err(format!("could not register component `{name}`").into());
        }
        Ok(Component {
            id,
            _marker: PhantomData,
        })
    }

    /// Finds a component defined by the engine or another plugin. Fails if it doesn't exist
    /// or `T` isn't the size and alignment the engine reports for it.
    pub fn lookup<T: 'static>(&mut self, name: &str) -> Result<Component<T>, Error> {
        let (mut size, mut align) = (0, 0);
        // SAFETY: as above; the out pointers are valid.
        let id = unsafe {
            (api().component_lookup)(self.raw, name.as_ptr(), name.len(), &mut size, &mut align)
        };
        if id == 0 {
            return Err(format!("no component named `{name}`").into());
        }
        if (size, align) != (size_of::<T>(), align_of::<T>()) {
            return Err(format!(
                "component `{name}` is {size} bytes aligned to {align}, but the plugin's type is \
                 {} bytes aligned to {}",
                size_of::<T>(),
                align_of::<T>()
            )
            .into());
        }
        Ok(Component {
            id,
            _marker: PhantomData,
        })
    }

    /// A zero-initialized `T` owned by the engine that survives reloads. The pointer stays
    /// valid until the plugin is unloaded; fetch it again in each `load`.
    pub fn state<T: Plain>(&mut self, name: &str) -> *mut T {
        // SAFETY: as above.
        let block = unsafe {
            (api().state)(
                self.raw,
                name.as_ptr(),
                name.len(),
                size_of::<T>(),
                align_of::<T>(),
            )
        };
        block.cast()
    }

    /// Says what fields a component this plugin registered has, so the engine can save it in
    /// scenes, load it back and show it in an inspector. Bytes no field covers aren't saved.
    pub fn describe<T>(&mut self, component: Component<T>, fields: &[Field]) -> Result<(), Error> {
        let raw: Vec<sys::MiraField> = fields
            .iter()
            .map(|field| sys::MiraField {
                name: field.name.as_ptr(),
                name_len: field.name.len(),
                field_type: field.field_type as u32,
                count: field.count,
                offset: field.offset,
            })
            .collect();
        // SAFETY: called inside `load`; `raw` and the names it points to outlive the call.
        let status =
            unsafe { (api().component_describe)(self.raw, component.id, raw.as_ptr(), raw.len()) };
        if status != 0 {
            return Err("could not describe the component (see the engine's log)".into());
        }
        Ok(())
    }

    /// Defines an event type whose events are the bytes of `T`, or finds the one this name
    /// already has. Any plugin that knows the name can send and read it; the engine's own
    /// events are found the same way (`"mira.Contact"` is a [`Contact`]).
    pub fn event<T: Copy + 'static>(&mut self, name: &str) -> Result<Event<T>, Error> {
        // SAFETY: called inside `load` with the engine's app pointer.
        let id =
            unsafe { (api().event_register)(self.raw, name.as_ptr(), name.len(), size_of::<T>()) };
        if id == 0 {
            return Err(format!("could not register event `{name}` (is it another size?)").into());
        }
        Ok(Event {
            id,
            _marker: PhantomData,
        })
    }

    /// Gives the system called `system` (added earlier in this `load`) another query. Two
    /// queries of one system may only reach the same component if neither writes it, or if
    /// `with`/`without` terms guarantee they never match the same entity.
    pub fn add_query(&mut self, system: &str, terms: &[Term]) -> Result<Query, Error> {
        // SAFETY: called inside `load`; `Term` is a transparent wrapper over `MiraTerm`.
        let index = unsafe {
            (api().system_add_query)(
                self.raw,
                system.as_ptr(),
                system.len(),
                terms.as_ptr().cast(),
                terms.len(),
            )
        };
        if index < 0 {
            return Err(format!("could not add a query to system `{system}`").into());
        }
        Ok(Query {
            index: index as u32,
            pointers: pointer_count(terms),
        })
    }

    /// Says that the system added as `system` runs before another, within their stage.
    /// `other` is another of this plugin's systems by the name it was added under, or any
    /// system or set by its full name (`"otherplugin::system"`, `"signals"`).
    pub fn run_before(&mut self, system: &str, other: &str) -> Result<(), Error> {
        self.order(system, sys::MIRA_BEFORE, other)
    }

    /// Says that the system added as `system` runs after another. See [`App::run_before`].
    pub fn run_after(&mut self, system: &str, other: &str) -> Result<(), Error> {
        self.order(system, sys::MIRA_AFTER, other)
    }

    fn order(&mut self, system: &str, relation: u32, other: &str) -> Result<(), Error> {
        // SAFETY: called during load with the engine's pointer; the engine copies the names.
        let status = unsafe {
            (api().system_order)(
                self.raw,
                system.as_ptr(),
                system.len(),
                relation,
                other.as_ptr(),
                other.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(Error(format!("there is no system `{system}` to order")))
        }
    }

    /// Adds a system that visits every entity matching `terms`.
    pub fn add_system(
        &mut self,
        name: &str,
        stage: Stage,
        terms: &[Term],
        run: fn(&mut System),
    ) -> Result<(), Error> {
        let pointers = pointer_count(terms);
        // Leaked on purpose: the engine may call the system until the library is unloaded,
        // and a few bytes per system per reload is not worth tracking.
        let callback = Box::into_raw(Box::new(Callback { run, pointers }));
        let desc = sys::MiraSystemDesc {
            name: name.as_ptr(),
            name_len: name.len(),
            stage: stage as u32,
            reserved: 0,
            run: Some(trampoline),
            user: callback.cast(),
            terms: terms.as_ptr().cast(),
            term_count: terms.len(),
        };
        // SAFETY: `desc` and everything it points to live for the call, which is all the
        // engine needs; `Term` is a transparent wrapper over `MiraTerm`.
        if unsafe { (api().system_add)(self.raw, &desc) } != 0 {
            return Err(format!("could not add system `{name}`").into());
        }
        Ok(())
    }

    /// Has `run` called the moment `component` arrives on an entity that hadn't one (not one
    /// replaced), by anything: a system of this plugin's or another's, the engine, a scene.
    /// The hook's [`System`] has no query: it may queue work (done when the hook returns), set
    /// signals, read and set components by name, and fail. A plugin reloaded gives its hooks
    /// again; the old version's are never called once it is gone.
    pub fn on_add<T>(&mut self, component: Component<T>, run: fn(&mut System, Entity)) -> Result<(), Error> {
        self.hook(component.id, sys::MIRA_HOOK_ADDED, run)
    }

    /// Has `run` called the moment `component` is about to leave an entity: removed, or the
    /// entity despawned (it is still there to be read). See [`App::on_add`].
    pub fn on_remove<T>(&mut self, component: Component<T>, run: fn(&mut System, Entity)) -> Result<(), Error> {
        self.hook(component.id, sys::MIRA_HOOK_REMOVED, run)
    }

    fn hook(&mut self, component: sys::MiraComponent, when: u32, run: fn(&mut System, Entity)) -> Result<(), Error> {
        // Leaked on purpose, as a system's is: the engine may call the hook until the library
        // is unloaded.
        let callback = Box::into_raw(Box::new(run));
        // SAFETY: called during load with the engine's pointer; `callback` outlives the
        // library's use of it.
        let status = unsafe { (api().hook_add)(self.raw, component, when, Some(hook_trampoline), callback.cast()) };
        if status == 0 {
            return Ok(());
        }
        // SAFETY: refused, so the engine never holds it.
        drop(unsafe { Box::from_raw(callback) });
        Err(Error("could not add a hook: an unknown component, or more than 1024 hooks".to_owned()))
    }
}

/// How many pointers the engine writes for one entity of a query: one for each term that
/// gives one (a read or a write, of a component that must or may be there).
fn pointer_count(terms: &[Term]) -> usize {
    terms
        .iter()
        .filter(|t| matches!(t.0.access, sys::MIRA_READ | sys::MIRA_WRITE | sys::MIRA_MAYBE_READ | sys::MIRA_MAYBE_WRITE))
        .count()
}

unsafe extern "C" fn trampoline(system: *mut sys::MiraSystem, user: *mut c_void) {
    // SAFETY: `user` is the `Callback` leaked in `add_system`.
    let callback = &*user.cast::<Callback>();
    let mut system = System {
        raw: system,
        pointers: callback.pointers,
    };
    let raw = system.raw;
    guarded(raw, || (callback.run)(&mut system));
}

unsafe extern "C" fn hook_trampoline(system: *mut sys::MiraSystem, entity: sys::MiraEntity, user: *mut c_void) {
    // SAFETY: `user` is the function leaked in `App::hook`.
    let run = *user.cast::<fn(&mut System, Entity)>();
    // A hook's run has no query: nothing for it to point at.
    let mut hooked = System { raw: system, pointers: 0 };
    guarded(system, || run(&mut hooked, Entity(entity)));
}

/// Runs a plugin's function for the engine. A panic must not unwind into the engine: it is
/// caught here, and the engine told, as of a system that failed.
unsafe fn guarded(raw: *mut sys::MiraSystem, run: impl FnOnce()) {
    failure::watch(true);
    let result = catch_unwind(AssertUnwindSafe(run));
    failure::watch(false);
    if let Err(payload) = result {
        let message = if let Some(text) = payload.downcast_ref::<&str>() {
            (*text).to_owned()
        } else if let Some(text) = payload.downcast_ref::<String>() {
            text.clone()
        } else {
            "a panic with a value that isn't text".to_owned()
        };
        let trace = failure::take();
        // SAFETY: still inside the system; the engine copies both strings.
        (api().system_fail)(raw, message.as_ptr(), message.len(), trace.as_ptr(), trace.len());
    }
}

/// Remembers where a system panicked, for the engine to show.
mod failure {
    use std::{
        backtrace::Backtrace,
        cell::{Cell, RefCell},
        sync::Once,
    };

    thread_local! {
        static WATCHING: Cell<bool> = const { Cell::new(false) };
        static TRACE: RefCell<String> = const { RefCell::new(String::new()) };
    }

    /// Turns recording on or off for this thread. While it is on, a panic is recorded
    /// instead of printed.
    pub fn watch(on: bool) {
        static HOOK: Once = Once::new();
        HOOK.call_once(|| {
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                if !WATCHING.with(Cell::get) {
                    return previous(info);
                }
                let at = info.location().map_or(String::new(), |l| format!("at {l}\n"));
                let stack = Backtrace::force_capture().to_string();
                TRACE.with(|trace| *trace.borrow_mut() = format!("{at}{stack}"));
            }));
        });
        if on {
            TRACE.with(|trace| trace.borrow_mut().clear());
        }
        WATCHING.with(|watching| watching.set(on));
    }

    pub fn take() -> String {
        TRACE.with(|trace| std::mem::take(&mut *trace.borrow_mut()))
    }
}

/// How a signal is worked out from its inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SignalOp {
    And,
    Or,
    Not,
    /// How many inputs are true.
    Count,
    Sum,
    /// The second input if the first is true, otherwise the third.
    Select,
    /// Seconds the first input has been true; a true second input resets it.
    Timer,
    /// True once the input has been true this many seconds without a break.
    HeldFor(f64),
    Less,
    LessOrEqual,
    Equal,
    GreaterOrEqual,
    Greater,
    /// A setting: a number that stands until it is changed, in the graph or the rules' text.
    Number(f64),
    /// A setting that is true or false.
    Truth(bool),
}

impl SignalOp {
    fn code(self) -> (u32, f64) {
        match self {
            SignalOp::And => (sys::MIRA_SIGNAL_AND, 0.0),
            SignalOp::Or => (sys::MIRA_SIGNAL_OR, 0.0),
            SignalOp::Not => (sys::MIRA_SIGNAL_NOT, 0.0),
            SignalOp::Count => (sys::MIRA_SIGNAL_COUNT, 0.0),
            SignalOp::Sum => (sys::MIRA_SIGNAL_SUM, 0.0),
            SignalOp::Select => (sys::MIRA_SIGNAL_SELECT, 0.0),
            SignalOp::Timer => (sys::MIRA_SIGNAL_TIMER, 0.0),
            SignalOp::HeldFor(seconds) => (sys::MIRA_SIGNAL_HELD_FOR, seconds),
            SignalOp::Less => (sys::MIRA_SIGNAL_LESS, 0.0),
            SignalOp::LessOrEqual => (sys::MIRA_SIGNAL_LESS_OR_EQUAL, 0.0),
            SignalOp::Equal => (sys::MIRA_SIGNAL_EQUAL, 0.0),
            SignalOp::GreaterOrEqual => (sys::MIRA_SIGNAL_GREATER_OR_EQUAL, 0.0),
            SignalOp::Greater => (sys::MIRA_SIGNAL_GREATER, 0.0),
            SignalOp::Number(value) => (sys::MIRA_SIGNAL_NUMBER, value),
            SignalOp::Truth(value) => (sys::MIRA_SIGNAL_TRUTH, value as u8 as f64),
        }
    }
}

/// One run of a system. Only exists inside the system's function.
pub struct System {
    raw: *mut sys::MiraSystem,
    pointers: usize,
}

impl System {
    /// The kind of block with a name (`"stone"`), or `None`. Air is 0.
    pub fn voxel_block(&self, name: &str) -> Option<u32> {
        // SAFETY: called inside the system; the engine copies the name.
        let block = unsafe { (api().voxel_block)(self.raw, name.as_ptr(), name.len()) };
        (block != sys::MIRA_BLOCK_UNKNOWN).then_some(block)
    }

    /// The kind of block at a place, or `None` where the world is not made yet.
    pub fn voxel(&self, at: [i32; 3]) -> Option<u32> {
        // SAFETY: called inside the system.
        let block = unsafe { (api().voxel_get)(self.raw, at[0], at[1], at[2]) };
        (block != sys::MIRA_BLOCK_UNKNOWN).then_some(block)
    }

    /// Puts a kind of block at a place (0, air, takes one away), when this system returns.
    pub fn set_voxel(&mut self, at: [i32; 3], block: u32) {
        // SAFETY: called inside the system.
        unsafe { (api().voxel_set)(self.raw, at[0], at[1], at[2], block) }
    }

    /// Whether the block at a place is solid, or the world is not made there yet.
    pub fn voxel_solid(&self, at: [i32; 3]) -> bool {
        // SAFETY: called inside the system.
        unsafe { (api().voxel_solid)(self.raw, at[0], at[1], at[2]) != 0 }
    }

    /// The first solid block along a ray within `reach`.
    pub fn voxel_raycast(&self, origin: [f32; 3], direction: [f32; 3], reach: f32) -> Option<sys::MiraVoxelHit> {
        let mut hit = sys::MiraVoxelHit::default();
        // SAFETY: called inside the system; the arrays and `hit` are valid for the call.
        let found = unsafe { (api().voxel_raycast)(self.raw, origin.as_ptr(), direction.as_ptr(), reach, &mut hit) };
        (found != 0).then_some(hit)
    }

    /// Makes the entity the one the world is made around, when this system returns.
    pub fn set_chunk_viewer(&mut self, entity: Entity) {
        // SAFETY: called inside the system.
        unsafe { (api().set_chunk_viewer)(self.raw, entity.0) }
    }

    /// Holds the pointer to the window and hides it, or lets it go.
    pub fn set_cursor_grabbed(&mut self, grabbed: bool) {
        // SAFETY: called inside the system.
        unsafe { (api().set_cursor_grabbed)(self.raw, grabbed as u32) }
    }

    /// Whether the pointer is held.
    pub fn cursor_grabbed(&self) -> bool {
        // SAFETY: called inside the system.
        unsafe { (api().cursor_grabbed)(self.raw) != 0 }
    }

    /// Ends the game after this frame.
    pub fn quit(&mut self) {
        // SAFETY: called inside the system.
        unsafe { (api().quit)(self.raw) }
    }

    /// An image made from `width` x `height` RGBA pixels, row by row from the top, kept
    /// under `name`: the same name gives the same image, its pixels made anew. `flags` is
    /// `sys::MIRA_IMAGE_PIXELATED` and `sys::MIRA_IMAGE_LINEAR`. None if it can't be made.
    pub fn create_image(&mut self, name: &str, width: u32, height: u32, rgba: &[u8], flags: u32) -> Option<Image> {
        if rgba.len() < width as usize * height as usize * 4 {
            return None;
        }
        // SAFETY: called inside the system; the engine copies the name and the pixels, and
        // reads no more than the length checked above.
        let image = unsafe { (api().image_create)(self.raw, name.as_ptr(), name.len(), width, height, rgba.as_ptr(), flags) };
        (image != 0).then_some(Image(image))
    }

    /// Draws the entity only where its picture's alpha reaches `cutoff`, as a sprite cut out
    /// of its background; None draws it all. When this system returns.
    pub fn set_alpha_cutoff(&mut self, entity: Entity, cutoff: Option<f32>) {
        // SAFETY: called inside the system.
        unsafe { (api().set_alpha_cutoff)(self.raw, entity.0, cutoff.unwrap_or(-1.0)) }
    }

    /// A sound made from samples from -1 to 1, `channels` (1 or 2) to a frame, `rate` frames
    /// a second, kept under `name`: the first time it is made, and the same sound after.
    pub fn create_sound(&mut self, name: &str, rate: u32, channels: u32, samples: &[f32]) -> Option<Sound> {
        // SAFETY: called inside the system; the engine copies the name and the samples.
        let sound = unsafe {
            (api().sound_create)(self.raw, name.as_ptr(), name.len(), rate, channels, samples.as_ptr(), samples.len())
        };
        (sound != 0).then_some(Sound(sound))
    }

    /// An action's state: held, pressed this frame, let go this frame.
    pub fn action(&self, action: &str) -> ActionState {
        // SAFETY: called inside the system; the engine copies the name.
        let bits = unsafe { (api().action_state)(self.raw, action.as_ptr(), action.len()) };
        ActionState {
            held: bits & sys::MIRA_ACTION_DOWN != 0,
            pressed: bits & sys::MIRA_ACTION_PRESSED != 0,
            released: bits & sys::MIRA_ACTION_RELEASED != 0,
        }
    }

    /// Where the pointer (the mouse, or else the first finger) points on the level plane at
    /// `height`, as the camera sees it; None with no pointer or camera.
    /// Sets a component the engine registered, by its name (`mira.AnimationGraph`), to `json`:
    /// the component as a scene file writes it. Takes effect when the system's work is
    /// applied. False if no such component is registered or `json` is not JSON.
    pub fn set_value(&self, entity: Entity, component: &str, json: &str) -> bool {
        // SAFETY: called inside the system, with lengths that are the strings'.
        unsafe { (api().component_set_value)(self.raw, entity.0, component.as_ptr(), component.len(), json.as_ptr(), json.len()) == 0 }
    }

    /// An entity's component, by its name, as JSON; none if it has no such component.
    pub fn value(&self, entity: Entity, component: &str) -> Option<String> {
        let mut out = vec![0u8; 256];
        loop {
            // SAFETY: as above; the engine writes no more than `out.len()` bytes.
            let whole = unsafe { (api().component_get_value)(self.raw, entity.0, component.as_ptr(), component.len(), out.as_mut_ptr(), out.len()) };
            let whole = usize::try_from(whole).ok()?;
            if whole <= out.len() {
                out.truncate(whole);
                return String::from_utf8(out).ok();
            }
            out.resize(whole, 0);
        }
    }

    pub fn pointer_on_ground(&self, height: f32) -> Option<[f32; 3]> {
        let mut at = [0.0f32; 3];
        // SAFETY: called inside the system; the engine writes three floats into `at`.
        let found = unsafe { (api().pointer_on_ground)(self.raw, height, at.as_mut_ptr()) };
        (found != 0).then_some(at)
    }

    /// Where an axis is, from -1 to 1.
    pub fn axis(&self, axis: &str) -> f32 {
        // SAFETY: as above.
        unsafe { (api().action_value)(self.raw, axis.as_ptr(), axis.len()) }
    }

    /// Writes a small file into the folder the game's own files are kept in for the person
    /// playing, at once and whole. `name` has no folders in it.
    pub fn write_file(&mut self, game: &str, name: &str, data: &[u8]) -> Result<(), Error> {
        // SAFETY: called inside the system; the engine reads `data` and copies nothing else.
        let status = unsafe {
            (api().file_write)(self.raw, game.as_ptr(), game.len(), name.as_ptr(), name.len(), data.as_ptr(), data.len())
        };
        if status == 0 { Ok(()) } else { Err(Error(format!("`{name}` could not be written"))) }
    }

    /// Reads such a file whole, if there is one.
    pub fn read_file(&mut self, game: &str, name: &str) -> Option<Vec<u8>> {
        let read = |out: &mut [u8]| {
            // SAFETY: called inside the system; the engine writes no more than `out`'s length.
            unsafe {
                (api().file_read)(self.raw, game.as_ptr(), game.len(), name.as_ptr(), name.len(), out.as_mut_ptr(), out.len())
            }
        };
        let length = usize::try_from(read(&mut [])).ok()?;
        let mut out = vec![0; length];
        // Read again into room for it all: a file that grew in between is cut at what was asked.
        let read_now = usize::try_from(read(&mut out)).ok()?;
        out.truncate(read_now.min(length));
        Some(out)
    }

    /// Saves the whole world under `slot` among `game`'s saved games, with a few words to
    /// show in a list of them, when the system's work is applied, in place of a save there.
    pub fn save_game(&mut self, game: &str, slot: &str, note: &str) -> Result<(), Error> {
        // SAFETY: called inside the system; the engine copies the names and the note.
        let status = unsafe {
            (api().save_game)(self.raw, game.as_ptr(), game.len(), slot.as_ptr(), slot.len(), note.as_ptr(), note.len())
        };
        if status == 0 { Ok(()) } else { Err(Error(format!("`{slot}` can't name a save of `{game}`"))) }
    }

    /// Makes the world what was saved under `slot`, when the system's work is applied.
    pub fn load_game(&mut self, game: &str, slot: &str) -> Result<(), Error> {
        // SAFETY: as above.
        let status = unsafe { (api().load_game)(self.raw, game.as_ptr(), game.len(), slot.as_ptr(), slot.len()) };
        if status == 0 { Ok(()) } else { Err(Error(format!("`{game}` has no save `{slot}`"))) }
    }

    /// `game`'s saved games, the latest first, as JSON: `slot`, `note`, `saved_at` (seconds
    /// since 1970), `played` (seconds) and `entities` of each.
    pub fn saved_games(&self, game: &str) -> Option<String> {
        let mut out = vec![0u8; 1024];
        loop {
            // SAFETY: called inside the system; the engine writes no more than `out.len()` bytes.
            let whole = unsafe { (api().saved_games)(self.raw, game.as_ptr(), game.len(), out.as_mut_ptr(), out.len()) };
            let whole = usize::try_from(whole).ok()?;
            if whole <= out.len() {
                out.truncate(whole);
                return String::from_utf8(out).ok();
            }
            out.resize(whole, 0);
        }
    }

    /// The way over the navigation grid from `from` to `to`, round what is in the way: the
    /// points to walk through in turn, the last at `to`. `None` with no grid or no way.
    pub fn nav_path(&self, from: [f32; 3], to: [f32; 3]) -> Option<Vec<[f32; 3]>> {
        let mut out: Vec<[f32; 3]> = vec![[0.0; 3]; 64];
        loop {
            // SAFETY: called inside the system; the engine writes no more than `out.len()` points.
            let whole = unsafe { (api().nav_path)(self.raw, from.as_ptr(), to.as_ptr(), out.as_mut_ptr().cast(), out.len()) };
            let whole = usize::try_from(whole).ok()?;
            if whole <= out.len() {
                out.truncate(whole);
                return Some(out);
            }
            out.resize(whole, [0.0; 3]);
        }
    }

    /// The machine's clock, in milliseconds since 1970 UTC, and how many minutes the place it
    /// is set to is ahead of UTC: add them for the date and time a person there reads.
    pub fn wall_clock(&self) -> (i64, i32) {
        let mut offset = 0i32;
        // SAFETY: called inside the system; the engine writes one integer into `offset`.
        let millis = unsafe { (api().wall_clock)(self.raw, &mut offset) };
        (millis, offset)
    }

    /// What the game is drawn into: its width and height in pixels, and pixels a point.
    /// `None` with no window.
    pub fn screen_size(&self) -> Option<[f32; 3]> {
        let mut size = [0.0f32; 3];
        // SAFETY: called inside the system; the engine writes three floats into `size`.
        let found = unsafe { (api().screen_size)(self.raw, size.as_mut_ptr()) };
        (found != 0).then_some(size)
    }

    /// Seconds since the last frame (or the fixed timestep, in `FixedUpdate`).
    pub fn delta(&self) -> f32 {
        // SAFETY: called inside the system with the engine's pointer.
        unsafe { (api().delta_seconds)(self.raw) }
    }

    /// Seconds since the app started.
    pub fn elapsed(&self) -> f64 {
        // SAFETY: as above.
        unsafe { (api().elapsed_seconds)(self.raw) }
    }

    fn check<const N: usize>(&self) {
        assert!(
            N == self.pointers,
            "this system has {} pointer-giving terms (read, write, maybe read, maybe write), but {N} pointers were asked for",
            self.pointers
        );
    }

    /// The next matching entity, with one pointer per `read`/`write` term in the order the
    /// terms were given. The pointers are valid until the system returns; cast each to the
    /// component's type, and only write through those from `write` terms.
    #[allow(clippy::should_implement_trait)]
    pub fn next<const N: usize>(&mut self) -> Option<(Entity, [*mut c_void; N])> {
        self.check::<N>();
        let mut entity = sys::MIRA_ENTITY_NONE;
        let mut pointers = [std::ptr::null_mut(); N];
        // SAFETY: `pointers` has room for every pointer-giving term (checked above).
        let found = unsafe { (api().query_next)(self.raw, &mut entity, pointers.as_mut_ptr()) };
        (found != 0).then_some((Entity(entity), pointers))
    }

    /// Looks one entity up directly. `None` if it doesn't match the system's terms.
    pub fn get<const N: usize>(&mut self, entity: Entity) -> Option<[*mut c_void; N]> {
        self.check::<N>();
        let mut pointers = [std::ptr::null_mut(); N];
        // SAFETY: as in `next`.
        let found = unsafe { (api().query_get)(self.raw, entity.0, pointers.as_mut_ptr()) };
        (found != 0).then_some(pointers)
    }

    /// As [`System::next`], for a further query of this system. Each query keeps its own place.
    pub fn next_in<const N: usize>(&mut self, query: Query) -> Option<(Entity, [*mut c_void; N])> {
        assert!(
            N == query.pointers,
            "this query has {} pointer-giving terms (read, write, maybe read, maybe write)",
            query.pointers
        );
        let mut entity = sys::MIRA_ENTITY_NONE;
        let mut pointers = [std::ptr::null_mut(); N];
        // SAFETY: `pointers` has room for every pointer-giving term (checked above).
        let found = unsafe {
            (api().query_next_in)(self.raw, query.index, &mut entity, pointers.as_mut_ptr())
        };
        (found != 0).then_some((Entity(entity), pointers))
    }

    /// As [`System::get`], for a further query of this system.
    pub fn get_in<const N: usize>(
        &mut self,
        query: Query,
        entity: Entity,
    ) -> Option<[*mut c_void; N]> {
        assert!(
            N == query.pointers,
            "this query has {} pointer-giving terms (read, write, maybe read, maybe write)",
            query.pointers
        );
        let mut pointers = [std::ptr::null_mut(); N];
        // SAFETY: as in `next_in`.
        let found =
            unsafe { (api().query_get_in)(self.raw, query.index, entity.0, pointers.as_mut_ptr()) };
        (found != 0).then_some(pointers)
    }

    /// Starts a query again from its first entity. `None` rewinds the system's own query.
    pub fn rewind(&mut self, query: Option<Query>) {
        // SAFETY: called inside the system.
        unsafe { (api().query_rewind)(self.raw, query.map_or(0, |q| q.index)) }
    }

    /// Whether the key is held down.
    pub fn key_down(&self, key: Key) -> bool {
        // SAFETY: called inside the system.
        unsafe { (api().key_down)(self.raw, key.0) != 0 }
    }

    /// Whether the key went down this frame.
    pub fn key_pressed(&self, key: Key) -> bool {
        // SAFETY: as above.
        unsafe { (api().key_pressed)(self.raw, key.0) != 0 }
    }

    /// Whether the key came up this frame.
    pub fn key_released(&self, key: Key) -> bool {
        // SAFETY: as above.
        unsafe { (api().key_released)(self.raw, key.0) != 0 }
    }

    pub fn mouse_down(&self, button: MouseButton) -> bool {
        // SAFETY: as above.
        unsafe { (api().mouse_down)(self.raw, button as u32) != 0 }
    }

    pub fn mouse_pressed(&self, button: MouseButton) -> bool {
        // SAFETY: as above.
        unsafe { (api().mouse_pressed)(self.raw, button as u32) != 0 }
    }

    /// How far the mouse moved this frame, in pixels: x, then y.
    pub fn mouse_motion(&self) -> [f32; 2] {
        let mut delta = [0.0; 2];
        // SAFETY: `delta` has room for the two floats the engine writes.
        unsafe { (api().mouse_motion)(self.raw, delta.as_mut_ptr()) };
        delta
    }

    fn shape(&mut self, shape: u32, a: f32) -> Option<Mesh> {
        // SAFETY: called inside the system.
        let mesh = unsafe { (api().mesh_shape)(self.raw, shape, a) };
        (mesh != 0).then_some(Mesh(mesh))
    }

    /// A cube with the given edge length. `None` if the app has no renderer.
    pub fn mesh_cube(&mut self, size: f32) -> Option<Mesh> {
        self.shape(sys::MIRA_SHAPE_CUBE, size)
    }

    pub fn mesh_sphere(&mut self, radius: f32) -> Option<Mesh> {
        self.shape(sys::MIRA_SHAPE_SPHERE, radius)
    }

    /// A flat square facing up, with the given edge length.
    pub fn mesh_plane(&mut self, size: f32) -> Option<Mesh> {
        self.shape(sys::MIRA_SHAPE_PLANE, size)
    }

    /// A mesh from triangles: three indices each, counter-clockwise seen from the front.
    pub fn mesh_create(&mut self, vertices: &[Vertex], indices: &[u32]) -> Option<Mesh> {
        // SAFETY: the slices are valid for the lengths given, and the engine copies them.
        let mesh = unsafe {
            (api().mesh_create)(
                self.raw,
                vertices.as_ptr(),
                vertices.len(),
                indices.as_ptr(),
                indices.len(),
            )
        };
        (mesh != 0).then_some(Mesh(mesh))
    }

    /// Draws the entity as `mesh` (it also needs a `Transform`), when this system returns.
    pub fn set_mesh(&mut self, entity: Entity, mesh: Mesh) {
        // SAFETY: called inside the system.
        unsafe { (api().set_mesh)(self.raw, entity.0, mesh.0) }
    }

    /// Sets the entity's surface, when this system returns.
    pub fn set_material(&mut self, entity: Entity, material: &Material) {
        // SAFETY: `material` is valid for the call, and the engine copies it.
        unsafe { (api().set_material)(self.raw, entity.0, material) }
    }

    /// Sends an event when this system returns. Systems later this frame, and every system
    /// next frame, can read it.
    pub fn send<T: Copy + 'static>(&mut self, event: Event<T>, value: &T) {
        // SAFETY: `value` is `size_of::<T>()` readable bytes, the size the event was
        // registered with, and the engine copies them.
        unsafe { (api().event_send)(self.raw, event.id, std::ptr::from_ref(value).cast()) }
    }

    /// The next event this system hasn't read yet. Each system reads each event once, and a
    /// reloaded system carries on where the old one stopped.
    pub fn next_event<T: Copy + 'static>(&mut self, event: Event<T>) -> Option<T> {
        let mut value = std::mem::MaybeUninit::<T>::uninit();
        // SAFETY: the engine writes exactly the event's size, which is `size_of::<T>()`.
        unsafe {
            let found = (api().event_next)(self.raw, event.id, value.as_mut_ptr().cast());
            (found != 0).then(|| value.assume_init())
        }
    }

    /// Makes the entity an orthographic camera whose view is `height` metres tall, when this
    /// system returns. It also needs a transform.
    pub fn set_camera_orthographic(&mut self, entity: Entity, height: f32, near: f32, far: f32) {
        // SAFETY: called inside the system.
        unsafe { (api().set_camera_orthographic)(self.raw, entity.0, height, near, far, 1) }
    }

    /// Makes the entity a camera (it also needs a `Transform`), when this system returns.
    pub fn set_camera(&mut self, entity: Entity, camera: &Camera) {
        // SAFETY: `camera` is valid for the call, and the engine copies it.
        unsafe { (api().set_camera)(self.raw, entity.0, camera) }
    }

    /// Makes the entity a sun-like light shining along its transform's forward direction.
    pub fn set_light(&mut self, entity: Entity, light: &Light) {
        // SAFETY: as above.
        unsafe { (api().set_light)(self.raw, entity.0, light) }
    }

    /// Sets the light arriving from every direction.
    pub fn set_ambient(&mut self, color: [f32; 3], intensity: f32) {
        // SAFETY: `color` is three floats.
        unsafe { (api().set_ambient)(self.raw, color.as_ptr(), intensity) }
    }

    pub fn set_window_title(&mut self, title: &str) {
        // SAFETY: the engine copies the text before returning.
        unsafe { (api().set_window_title)(self.raw, title.as_ptr(), title.len()) }
    }

    /// Makes the entity solid. Does nothing in an app without physics.
    pub fn set_collider(&mut self, entity: Entity, collider: &Collider) {
        // SAFETY: `collider` is valid for the call, and the engine copies it.
        unsafe { (api().set_collider)(self.raw, entity.0, collider) }
    }

    /// Makes an entity with a collider move.
    pub fn set_body(&mut self, entity: Entity, body: &Body) {
        // SAFETY: as above.
        unsafe { (api().set_body)(self.raw, entity.0, body) }
    }

    /// A sudden push on a dynamic body, in newton-seconds.
    pub fn apply_impulse(&mut self, entity: Entity, impulse: [f32; 3]) {
        // SAFETY: `impulse` is three floats.
        unsafe { (api().apply_impulse)(self.raw, entity.0, impulse.as_ptr()) }
    }

    pub fn set_velocity(&mut self, entity: Entity, velocity: [f32; 3]) {
        // SAFETY: `velocity` is three floats.
        unsafe { (api().set_velocity)(self.raw, entity.0, velocity.as_ptr()) }
    }

    /// The body's velocity, or `None` if the entity has no body.
    pub fn velocity(&self, entity: Entity) -> Option<[f32; 3]> {
        let mut velocity = [0.0; 3];
        // SAFETY: `velocity` has room for the three floats the engine writes.
        let found = unsafe { (api().velocity)(self.raw, entity.0, velocity.as_mut_ptr()) };
        (found != 0).then_some(velocity)
    }

    /// The first collider a ray meets within `max_distance`, as of the last physics step.
    pub fn raycast(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Option<RayHit> {
        let mut hit = std::mem::MaybeUninit::<RayHit>::uninit();
        // SAFETY: the engine writes `hit` whenever it returns nonzero.
        unsafe {
            let found = (api().raycast)(
                self.raw,
                origin.as_ptr(),
                direction.as_ptr(),
                max_distance,
                hit.as_mut_ptr(),
            );
            (found != 0).then(|| hit.assume_init())
        }
    }

    /// Loads an image by name: a PNG or JPEG path relative to the app's asset folder, with
    /// `?linear` appended for data such as normal maps. The same name gives the same image.
    /// It arrives a moment later; until then it draws as plain white.
    pub fn load_image(&mut self, name: &str) -> Option<Image> {
        // SAFETY: called inside the system; the engine copies the name.
        let image = unsafe { (api().image_load)(self.raw, name.as_ptr(), name.len()) };
        (image != 0).then_some(Image(image))
    }

    /// A plain tone of `hertz` lasting `seconds`. The same two numbers give the same sound.
    /// None in an app without sound.
    pub fn sound_tone(&mut self, hertz: f32, seconds: f32) -> Option<Sound> {
        // SAFETY: called inside the system.
        let sound = unsafe { (api().sound_tone)(self.raw, hertz, seconds) };
        (sound != 0).then_some(Sound(sound))
    }

    /// Loads a sound by name: a WAV or Ogg Vorbis path relative to the app's asset folder.
    /// The same name gives the same sound. None if it cannot be read.
    pub fn load_sound(&mut self, name: &str) -> Option<Sound> {
        // SAFETY: called inside the system; the engine copies the name.
        let sound = unsafe { (api().sound_load)(self.raw, name.as_ptr(), name.len()) };
        (sound != 0).then_some(Sound(sound))
    }

    /// Plays a sound at once, as loud as `volume` (1 as recorded), and says what is playing.
    pub fn play_sound(&mut self, sound: Sound, volume: f32) -> Voice {
        self.play_sound_with(sound, volume, 0.0, 1.0, false)
    }

    /// Plays a sound: `pan` from -1 (left) to 1, `pitch` 1 as recorded and 2 an octave up,
    /// and `looping` to begin again when it ends, until it is stopped.
    pub fn play_sound_with(&mut self, sound: Sound, volume: f32, pan: f32, pitch: f32, looping: bool) -> Voice {
        // SAFETY: called inside the system.
        Voice(unsafe { (api().sound_play)(self.raw, sound.0, volume, pan, pitch, looping as u32) })
    }

    /// Stops what is playing, when this system returns.
    pub fn stop_sound(&mut self, voice: Voice) {
        // SAFETY: called inside the system.
        unsafe { (api().sound_stop)(self.raw, voice.0) }
    }

    /// Whether the voice is still playing.
    pub fn sound_playing(&self, voice: Voice) -> bool {
        // SAFETY: called inside the system.
        unsafe { (api().sound_playing)(self.raw, voice.0) != 0 }
    }

    /// Makes the entity give off a sound from where it is, heard within `range` metres,
    /// when this system returns. It also needs a transform.
    pub fn set_sound_source(&mut self, entity: Entity, sound: Sound, volume: f32, range: f32, looping: bool) {
        // SAFETY: called inside the system.
        unsafe { (api().set_sound_source)(self.raw, entity.0, sound.0, volume, range, looping as u32) }
    }

    /// Makes the entity the ears that sources are heard by, when this system returns.
    pub fn set_listener(&mut self, entity: Entity) {
        // SAFETY: called inside the system.
        unsafe { (api().set_listener)(self.raw, entity.0) }
    }

    /// How loud everything is: 1 as it is, 0 silent.
    pub fn set_master_volume(&mut self, volume: f32) {
        // SAFETY: called inside the system.
        unsafe { (api().set_master_volume)(self.raw, volume) }
    }

    /// Sets the textures of the entity's material, when this system returns.
    pub fn set_textures(
        &mut self,
        entity: Entity,
        base_color: Option<Image>,
        normal: Option<Image>,
        metallic_roughness: Option<Image>,
    ) {
        let raw = |image: Option<Image>| image.map_or(0, |image| image.0);
        // SAFETY: called inside the system.
        unsafe {
            (api().set_textures)(
                self.raw,
                entity.0,
                raw(base_color),
                raw(normal),
                raw(metallic_roughness),
            )
        }
    }

    /// Spawns a glTF model by name: a new entity at `transform` with a child for each part of
    /// the model. The parts appear when this system returns.
    pub fn spawn_model(&mut self, name: &str, transform: &Transform) -> Entity {
        // SAFETY: called inside the system; the engine copies the name and the transform.
        Entity(unsafe { (api().spawn_model)(self.raw, name.as_ptr(), name.len(), transform) })
    }

    /// Sets a true-or-false signal, defining it if need be, when this system returns: how a
    /// plugin tells the signal graph a fact of its own.
    pub fn set_signal(&mut self, name: &str, value: bool) {
        // SAFETY: called inside the system; the engine copies the name.
        unsafe { (api().signal_set)(self.raw, name.as_ptr(), name.len(), value as u8 as f64, 0) }
    }

    /// Sets a numeric signal, defining it if need be, when this system returns.
    pub fn set_signal_number(&mut self, name: &str, value: f64) {
        // SAFETY: as above.
        unsafe { (api().signal_set)(self.raw, name.as_ptr(), name.len(), value, 1) }
    }

    /// A signal's value as of its last update, a truth being 1 or 0; `None` if there is no
    /// such signal.
    pub fn signal(&self, name: &str) -> Option<f64> {
        let mut value = 0.0;
        // SAFETY: called inside the system; `value` is writable.
        let found = unsafe { (api().signal_get)(self.raw, name.as_ptr(), name.len(), &mut value) };
        (found != 0).then_some(value)
    }

    /// Whether a signal is true. One that doesn't exist is not.
    pub fn signal_is_true(&self, name: &str) -> bool {
        self.signal(name).is_some_and(|value| value != 0.0)
    }

    /// Defines a signal worked out from others (a rule), or replaces its definition, when
    /// this system returns.
    pub fn define_signal(&mut self, name: &str, op: SignalOp, inputs: &[&str]) {
        let (code, param) = op.code();
        let inputs = inputs.join(" ");
        // SAFETY: called inside the system; the engine copies the strings.
        unsafe {
            (api().signal_define)(
                self.raw,
                name.as_ptr(),
                name.len(),
                code,
                param,
                inputs.as_ptr(),
                inputs.len(),
            )
        }
    }

    /// Says this run of the system has failed, as a panic in it would: in a debug build the
    /// engine pauses the game with the message on show. Return after calling it.
    pub fn fail(&mut self, message: &str) {
        // SAFETY: called inside the system; the engine copies the message.
        unsafe { (api().system_fail)(self.raw, message.as_ptr(), message.len(), std::ptr::null(), 0) }
    }

    /// Spawns an instance of a prefab by name: a new entity at `transform` with the prefab's
    /// entities below it. They appear on the next frame, and are rebuilt whenever the
    /// prefab's file is saved again.
    pub fn spawn_prefab(&mut self, name: &str, transform: &Transform) -> Entity {
        // SAFETY: called inside the system; the engine copies the name and the transform.
        Entity(unsafe { (api().spawn_prefab)(self.raw, name.as_ptr(), name.len(), transform) })
    }

    /// Puts down one of the game's features by name ("Car"), standing on the ground at
    /// `ground`. Its parts are on it when this system returns. `None` if the game has no such
    /// feature.
    pub fn place(&mut self, feature: &str, ground: &Transform) -> Option<Entity> {
        // SAFETY: called inside the system; the engine copies the name and the transform.
        let entity = unsafe { (api().feature_place)(self.raw, feature.as_ptr(), feature.len(), ground) };
        (entity != sys::MIRA_ENTITY_NONE).then_some(Entity(entity))
    }

    /// Makes `child` a child of `parent` (its transform becomes relative to the parent's),
    /// or a root again with `None`, when this system returns.
    pub fn set_parent(&mut self, child: Entity, parent: Option<Entity>) {
        let parent = parent.map_or(sys::MIRA_ENTITY_NONE, |parent| parent.0);
        // SAFETY: called inside the system.
        unsafe { (api().set_parent)(self.raw, child.0, parent) }
    }

    /// Despawns an entity and everything below it, when this system returns.
    pub fn despawn_tree(&mut self, entity: Entity) {
        // SAFETY: called inside the system.
        unsafe { (api().despawn_tree)(self.raw, entity.0) }
    }

    /// Creates an entity. It can be given components right away; it appears in queries once
    /// this system returns.
    pub fn spawn(&mut self) -> Entity {
        // SAFETY: called inside the system.
        Entity(unsafe { (api().spawn)(self.raw) })
    }

    pub fn despawn(&mut self, entity: Entity) {
        // SAFETY: as above.
        unsafe { (api().despawn)(self.raw, entity.0) }
    }

    /// Adds or replaces a component when this system returns.
    pub fn insert<T: Copy + 'static>(
        &mut self,
        entity: Entity,
        component: Component<T>,
        value: &T,
    ) {
        // SAFETY: `value` is `size_of::<T>()` readable bytes, which the engine copies.
        unsafe {
            (api().insert)(
                self.raw,
                entity.0,
                component.id,
                std::ptr::from_ref(value).cast(),
            )
        }
    }

    pub fn remove<T>(&mut self, entity: Entity, component: Component<T>) {
        // SAFETY: as above.
        unsafe { (api().remove)(self.raw, entity.0, component.id) }
    }
}

/// Writes to the engine's log. Prefer the [`info!`], [`warn!`] and [`error!`] macros.
pub fn log(level: u32, message: &str) {
    // SAFETY: the engine copies the message before returning.
    unsafe { (api().log)(level, message.as_ptr(), message.len()) }
}

#[macro_export]
macro_rules! info {
    ($($arg:tt)*) => { $crate::log($crate::sys::MIRA_LOG_INFO, &format!($($arg)*)) };
}

#[macro_export]
macro_rules! warn {
    ($($arg:tt)*) => { $crate::log($crate::sys::MIRA_LOG_WARN, &format!($($arg)*)) };
}

#[macro_export]
macro_rules! error {
    ($($arg:tt)*) => { $crate::log($crate::sys::MIRA_LOG_ERROR, &format!($($arg)*)) };
}

#[doc(hidden)]
pub unsafe fn __load(
    api: *const sys::MiraApi,
    app: *mut sys::MiraApp,
    load: fn(&mut App) -> Result<(), Error>,
) -> i32 {
    // The table grows at its end within an interface version: an engine older than these
    // bindings has a shorter one, and calling past its end would jump anywhere.
    if api.is_null()
        || (*api).abi_version != sys::MIRA_ABI_VERSION
        || ((*api).size as usize) < std::mem::size_of::<sys::MiraApi>()
    {
        return -1;
    }
    API.store(api.cast_mut(), Ordering::Relaxed);
    match catch_unwind(AssertUnwindSafe(|| load(&mut App { raw: app }))) {
        Ok(Ok(())) => 0,
        Ok(Err(err)) => {
            log(
                sys::MIRA_LOG_ERROR,
                &format!("plugin failed to load: {err}"),
            );
            -1
        }
        Err(_) => {
            log(sys::MIRA_LOG_ERROR, "plugin panicked while loading");
            -1
        }
    }
}

#[doc(hidden)]
pub fn __unload() {
    API.store(std::ptr::null_mut(), Ordering::Relaxed);
}

/// Exports the three functions the engine looks for, calling `$load` on every load and reload.
/// `$load` is a `fn(&mut App) -> Result<(), Error>`.
#[macro_export]
macro_rules! export_plugin {
    ($load:path) => {
        #[no_mangle]
        pub extern "C" fn mira_plugin_abi_version() -> u32 {
            $crate::sys::MIRA_ABI_VERSION
        }

        /// # Safety
        /// Called by the engine with its API table and the app being set up.
        #[no_mangle]
        pub unsafe extern "C" fn mira_plugin_load(
            api: *const $crate::sys::MiraApi,
            app: *mut $crate::sys::MiraApp,
        ) -> i32 {
            $crate::__load(api, app, $load)
        }

        #[no_mangle]
        pub extern "C" fn mira_plugin_unload() {
            $crate::__unload()
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every term that gives a pointer is counted, so that the engine never writes more
    /// pointers than a system's buffer has room for.
    #[test]
    fn every_term_that_gives_a_pointer_is_counted() {
        let c = |id| Component::<u32> { id, _marker: PhantomData };
        let terms = [c(1).read(), c(2).maybe_read(), c(3).maybe_write(), c(4).with(), c(5).without(), c(6).changed(), c(7).added(), c(8).write()];
        assert_eq!(pointer_count(&terms), 4);
        assert_eq!(pointer_count(&[c(1).maybe_write()]), 1);
        assert_eq!(pointer_count(&[c(1).changed(), c(2).added()]), 0);
    }
}
