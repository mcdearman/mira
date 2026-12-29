//! Tells Android how long a frame's work may take and how long it took, so that it runs the
//! processor as fast as that needs. Left to itself a phone runs a game that waits for its card half
//! of each frame as slowly as it can, and the game's frames are the longer for it.

use std::ffi::{c_char, c_int, c_void};

use mira::prelude::*;

/// How long the processor's work on a frame should take: less than a thirtieth of a second, as
/// the card has its own work to do after some of it.
const GOAL: i64 = 14_000_000;

type Manager = unsafe extern "C" fn() -> *mut c_void;
type Session = unsafe extern "C" fn(*mut c_void, *const i32, usize, i64) -> *mut c_void;
type Report = unsafe extern "C" fn(*mut c_void, i64) -> c_int;

extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn gettid() -> i32;
}

/// What Android gave to report to, on the thread that the game and the drawing run on.
pub struct Haste {
    session: *mut c_void,
    report: Report,
}

// SAFETY: Android's functions for this may be called from any thread.
unsafe impl Send for Haste {}
unsafe impl Sync for Haste {}

impl Haste {
    /// None on an Android from before there was such a thing (13), or a phone that will not hear of it.
    fn begin() -> Option<Self> {
        const NOW: c_int = 2;
        // SAFETY: the names and the shapes of the functions are those of `android/performance_hint.h`;
        // each is looked for, as an older Android has none, and none is called where it is missing.
        unsafe {
            let library = dlopen(c"libandroid.so".as_ptr(), NOW);
            if library.is_null() {
                return None;
            }
            let find = |name: &std::ffi::CStr| Some(dlsym(library, name.as_ptr())).filter(|found| !found.is_null());
            let manager = std::mem::transmute::<*mut c_void, Manager>(find(c"APerformanceHint_getManager")?);
            let session = std::mem::transmute::<*mut c_void, Session>(find(c"APerformanceHint_createSession")?);
            let report = std::mem::transmute::<*mut c_void, Report>(find(c"APerformanceHint_reportActualWorkDuration")?);
            let manager = Some(manager()).filter(|manager| !manager.is_null())?;
            let session = Some(session(manager, &gettid(), 1, GOAL)).filter(|session| !session.is_null())?;
            Some(Self { session, report })
        }
    }
}

/// Whether it has been asked for, and what came of it.
#[derive(Default)]
pub struct Asked(Option<Option<Haste>>);

/// Once a frame, on the thread that works at it.
pub fn tell(world: &mut World) {
    let work = parallax::work(world);
    let asked = world.resource_mut::<Asked>();
    let haste = asked.0.get_or_insert_with(|| {
        let haste = Haste::begin();
        log::info!("{}", if haste.is_some() { "Android is told how long frames take" } else { "Android will not be told how long frames take" });
        haste
    });
    if let Some(haste) = haste.as_ref().filter(|_| work > 0.0) {
        // SAFETY: the session is never closed while the game runs, and the time is more than nothing.
        unsafe { (haste.report)(haste.session, (work * 1e9) as i64) };
    }
}
