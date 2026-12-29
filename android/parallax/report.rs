//! What says why the game stopped, on a phone with no cable to a computer.
//!
//! What the game logs is kept in a file as well as in the phone's log, and a mark stands beside it
//! while the game is beginning. A mark that still stands the next time means that it never began,
//! and stopped too hard to say so itself, as when a graphics driver ends the app. Then, or at once
//! where the game can still speak, the phone's own "share" sheet is shown with the report in it, for
//! whoever plays to send or to throw away: nothing goes anywhere by itself.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

use jni::{
    objects::{JByteArray, JObject, JString, JValue},
    JNIEnv, JavaVM,
};
use mira::window::AndroidApp;

const LOG: &str = "log.txt";
const TRYING: &str = "trying";
const CAREFUL: &str = "careful";

pub struct Report {
    pub files: PathBuf,
    /// Whether it has ever stopped as it began.
    pub careful: bool,
}

/// Logs to the phone's log and to a file, each line at once, since there may be no later.
struct Both {
    phone: android_logger::AndroidLogger,
    file: Mutex<Option<(fs::File, usize)>>,
}

/// How much of the log is kept, in bytes: how it began is what is wanted.
const KEPT: usize = 48 * 1024;

impl log::Log for Both {
    fn enabled(&self, about: &log::Metadata) -> bool {
        self.phone.enabled(about)
    }

    fn log(&self, record: &log::Record) {
        self.phone.log(record);
        let Ok(mut file) = self.file.lock() else { return };
        if let Some((file, left)) = file.as_mut().filter(|(_, left)| *left > 0) {
            let line = format!("{} {}: {}\n", record.level(), record.target(), record.args());
            *left = left.saturating_sub(line.len());
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {}
}

pub fn trying(files: &Path) {
    let _ = fs::write(files.join(TRYING), "");
}

pub fn settled(files: &Path) {
    let _ = fs::remove_file(files.join(TRYING));
}

impl Report {
    /// To be called before anything else: tells of the last time, where it did not begin then, and
    /// begins to keep what is said this time.
    pub fn begin(activity: &AndroidApp) -> Self {
        let files = activity.internal_data_path().unwrap_or_default();
        // Closed by hand as it was starting is no fault.
        let stopped = files.join(TRYING).exists() && with_java(activity, last_reason) != Some(BY_HAND);
        let before = fs::read_to_string(files.join(LOG)).unwrap_or_default();
        if stopped {
            let _ = fs::write(files.join(CAREFUL), "");
        }
        let careful = files.join(CAREFUL).exists();
        let phone = android_logger::AndroidLogger::new(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("mira"));
        let file = fs::File::create(files.join(LOG)).ok().map(|file| (file, KEPT));
        if log::set_boxed_logger(Box::new(Both { phone, file: Mutex::new(file) })).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
        std::panic::set_hook(Box::new(|panic| log::error!("{panic}")));
        trying(&files);
        let report = Self { files, careful };
        if stopped {
            log::warn!("it did not begin the last time");
            report.share(activity, &before);
        }
        report
    }

    /// Tells of it now, as it stops.
    pub fn tell(&self, activity: &AndroidApp) {
        let _ = fs::write(self.files.join(CAREFUL), "");
        settled(&self.files);
        self.share(activity, &fs::read_to_string(self.files.join(LOG)).unwrap_or_default());
    }

    fn share(&self, activity: &AndroidApp, said: &str) {
        let shared = with_java(activity, |env, activity| {
            let phone = phone(env).unwrap_or_default();
            let ended = ended(env, activity).unwrap_or_else(|| "Android did not say how it ended.\n".into());
            let text = format!("Parallax stopped as it was starting, on {phone}.\n\nHOW IT ENDED\n{ended}\nWHAT IT SAID\n{said}");
            log::info!("a report of {} bytes is offered", text.len());
            offer(env, activity, &text)
        });
        if shared.is_none() {
            log::error!("the report could not be shown");
        }
    }
}

/// Runs something with Java at hand. What Java throws is let go, and there is then nothing.
fn with_java<R>(activity: &AndroidApp, what: impl FnOnce(&mut JNIEnv, &JObject) -> Option<R>) -> Option<R> {
    // SAFETY: the app's own virtual machine, and its activity, which outlives this call.
    let vm = unsafe { JavaVM::from_raw(activity.vm_as_ptr().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { JObject::from_raw(activity.activity_as_ptr().cast()) };
    let done = what(&mut env, &activity);
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    done
}

fn text(env: &mut JNIEnv, object: JObject) -> Option<String> {
    if object.is_null() {
        return None;
    }
    let object = JString::from(object);
    let read = env.get_string(&object).ok()?.into();
    Some(read)
}

/// Which phone it is, and which Android.
fn phone(env: &mut JNIEnv) -> Option<String> {
    let mut said = |class: &str, name: &str| {
        let object = env.get_static_field(class, name, "Ljava/lang/String;").ok()?.l().ok()?;
        text(env, object)
    };
    Some(format!("{}, Android {}", said("android/os/Build", "MODEL")?, said("android/os/Build$VERSION", "RELEASE")?))
}

/// Closed by whoever plays, as `ApplicationExitInfo` numbers it.
const BY_HAND: i32 = 10;

/// Android's list of how the app ended the last times, newest first (from Android 11 on).
fn endings<'a>(env: &mut JNIEnv<'a>, activity: &JObject) -> Option<JObject<'a>> {
    let name = env.new_string("activity").ok()?;
    let manager = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)]).ok()?.l().ok()?;
    let list = env.call_method(&manager, "getHistoricalProcessExitReasons", "(Ljava/lang/String;II)Ljava/util/List;", &[JValue::Object(&JObject::null()), JValue::Int(0), JValue::Int(2)]);
    let list = list.and_then(|list| list.l());
    if list.is_err() {
        let _ = env.exception_clear();
    }
    list.ok()
}

fn last_reason(env: &mut JNIEnv, activity: &JObject) -> Option<i32> {
    let list = endings(env, activity)?;
    if env.call_method(&list, "size", "()I", &[]).ok()?.i().ok()? == 0 {
        return None;
    }
    let info = env.call_method(&list, "get", "(I)Ljava/lang/Object;", &[JValue::Int(0)]).ok()?.l().ok()?;
    env.call_method(&info, "getReason", "()I", &[]).ok()?.i().ok()
}

/// What Android has written down of how the app ended the last times, in words.
fn ended(env: &mut JNIEnv, activity: &JObject) -> Option<String> {
    let list = endings(env, activity)?;
    let count = env.call_method(&list, "size", "()I", &[]).ok()?.i().ok()?;
    let mut out = String::new();
    for i in 0..count {
        let info = env.call_method(&list, "get", "(I)Ljava/lang/Object;", &[JValue::Int(i)]).ok()?.l().ok()?;
        let reason = env.call_method(&info, "getReason", "()I", &[]).ok()?.i().ok()?;
        let status = env.call_method(&info, "getStatus", "()I", &[]).ok()?.i().ok()?;
        let about = env.call_method(&info, "getDescription", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
        let about = text(env, about).unwrap_or_default();
        // As ApplicationExitInfo numbers them.
        let reason = match reason {
            1 => "it left by itself",
            2 => "a signal ended it",
            3 => "the phone ran low on memory",
            4 => "it crashed",
            5 => "it crashed in native code",
            6 => "it did not answer",
            BY_HAND => "it was closed by hand",
            _ => "for another reason",
        };
        out += &format!("- {reason} ({status}) {about}\n");
        if i == 0 {
            out += &trace(env, &info).unwrap_or_default();
        }
    }
    let _ = env.exception_clear();
    Some(out)
}

/// The words in the trace Android kept of a crash in native code: which signal, which library, and
/// what it was doing. It is kept packed, and only its words are taken out.
fn trace(env: &mut JNIEnv, info: &JObject) -> Option<String> {
    let stream = match env.call_method(info, "getTraceInputStream", "()Ljava/io/InputStream;", &[]).and_then(|stream| stream.l()) {
        Ok(stream) if !stream.is_null() => stream,
        _ => {
            let _ = env.exception_clear();
            return None;
        }
    };
    let part: JByteArray = env.new_byte_array(16 * 1024).ok()?;
    let mut all = vec![];
    while all.len() < 4 << 20 {
        let got = env.call_method(&stream, "read", "([B)I", &[JValue::Object(&part)]).ok()?.i().ok()?;
        if got <= 0 {
            break;
        }
        all.extend_from_slice(&env.convert_byte_array(&part).ok()?[..got as usize]);
    }
    let mut lines: Vec<String> = vec![];
    for word in all.split(|b| !(0x20..0x7f).contains(b)).filter(|word| word.len() >= 6) {
        let word = String::from_utf8_lossy(word).trim().to_owned();
        let tells = [".so", "SIG", "bort", "::", "vk", "ulkan", "compiler", "owerVR", "nhandled", "rror"].iter().any(|mark| word.contains(mark));
        if tells && !lines.contains(&word) {
            lines.push(word);
        }
        if lines.len() == 90 {
            break;
        }
    }
    Some(lines.iter().map(|line| format!("    {}\n", &line[..line.len().min(220)])).collect())
}

/// Shows the phone's "share" sheet with the report in it.
fn offer(env: &mut JNIEnv, activity: &JObject, report: &str) -> Option<()> {
    let send = env.new_string("android.intent.action.SEND").ok()?;
    let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&send)]).ok()?;
    let kind = env.new_string("text/plain").ok()?;
    env.call_method(&intent, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&kind)]).ok()?;
    for (name, value) in [("android.intent.extra.SUBJECT", "Why Parallax stopped"), ("android.intent.extra.TITLE", "Why Parallax stopped"), ("android.intent.extra.TEXT", report)] {
        // Java's text knows no character nought.
        let (name, value) = (env.new_string(name).ok()?, env.new_string(value.replace('\0', "")).ok()?);
        env.call_method(&intent, "putExtra", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&name), JValue::Object(&value)]).ok()?;
    }
    let title = env.new_string("Parallax stopped as it was starting. Copy or send this report:").ok()?;
    let sheet = env.call_static_method("android/content/Intent", "createChooser", "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[JValue::Object(&intent), JValue::Object(&title)]).ok()?.l().ok()?;
    env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&sheet)]).ok()?;
    Some(())
}
