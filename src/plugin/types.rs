//! What each name in a script means, and the type of each part of it: what the node editor
//! draws its wires from, and writes on its boxes.
//!
//! MeadowBoot studies a script with the package it is in, as its language server does, and
//! says (`meadowboot types --json`, format `meadow-types/1`):
//!
//! - each declaration's type, by the same id its tree gives it ([`syntax`](super::syntax)),
//!   with each parameter's and the result's;
//! - each name written in it, and the declaration it means (`value:main` in the script, or
//!   one of another module's);
//! - each call, and its arguments by their place;
//! - the type of each expression;
//! - and what is wrong in it. A script with mistakes is still studied: the declarations
//!   round them are typed.
//!
//! Places are byte offsets into the text, the end not included, as in the tree, and each is
//! the span of a node of the tree (or a run of an operator chain or a pipeline, or a place
//! inside a macro's call): they are joined to the tree by the smallest node that holds them.

use std::path::Path;

use crate::reflect::{json, Value};

use super::syntax::SyntaxError;

/// The format this reads.
pub const FORMAT: &str = "meadow-types/1";

/// A declaration at the top of a script, typed.
#[derive(Clone, Debug, PartialEq)]
pub struct TypedDeclaration {
    /// Its id, as in the script's tree: `value:main`, `type:Shape`, `use:Mira as M`.
    pub id: String,
    /// `definition` or `signature`, where it is one.
    pub role: Option<String>,
    pub span: (usize, usize),
    /// Its type, written as Meadow writes one (`Int -> Float ! Process`); nothing for what
    /// has none (a `use`), or what couldn't be typed.
    pub ty: Option<String>,
    /// A function's parameters, in order.
    pub params: Vec<Parameter>,
    /// What a function gives.
    pub result: Option<String>,
}

/// A parameter of a function.
#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    /// Its name; nothing for a pattern that binds more than a name, or none.
    pub name: Option<String>,
    pub span: (usize, usize),
    pub ty: Option<String>,
}

/// A name written in a script, and what it means.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub span: (usize, usize),
    /// The id of the declaration it means: `value:greet`, `type:Shape/Circle` (a
    /// constructor), `type:Point/x` (a field), `trait:Add/(+)`.
    pub id: String,
    /// The module that declares it; nothing for one of the script's own.
    pub module: Option<String>,
    /// Its type there.
    pub ty: Option<String>,
}

/// A call: what is called, and with what.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// The whole call (for operators and pipelines, the whole chain).
    pub span: (usize, usize),
    /// What is called.
    pub callee: (usize, usize),
    pub args: Vec<Argument>,
}

/// An argument of a call, by its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Argument {
    /// From 0: which of the callee's parameters it is given to (in a pipeline, in the order
    /// the chain is written).
    pub position: usize,
    pub span: (usize, usize),
    pub ty: Option<String>,
}

/// An expression, and its type.
#[derive(Clone, Debug, PartialEq)]
pub struct Typed {
    pub span: (usize, usize),
    pub ty: Option<String>,
}

/// What MeadowBoot says of a script's types.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TypeMap {
    pub file: String,
    /// How long the text studied was: a map is only of the text it was made from.
    pub bytes: usize,
    pub declarations: Vec<TypedDeclaration>,
    /// In the order they are written.
    pub references: Vec<Reference>,
    pub calls: Vec<Call>,
    /// In the order they are written.
    pub expressions: Vec<Typed>,
    pub errors: Vec<SyntaxError>,
}

/// The most of each list read from one account: a script with more than this is not one
/// anyone wrote, and the editor would draw no more of it.
const MOST: usize = 1 << 20;

impl TypeMap {
    /// Reads MeadowBoot's account of a script's types (`meadow-types/1`).
    pub fn from_json(text: &str) -> Result<Self, String> {
        // The account is flat: lists of records, each a few levels deep.
        let value = json::parse_to_depth(text, 16).map_err(|err| format!("not JSON: {err:?}"))?;
        let format = value.field("format").and_then(text_of);
        if format != Some(FORMAT) {
            return Err(format!("the types are in the format {format:?}, and this reads {FORMAT}"));
        }
        let bytes = value.field("bytes").and_then(whole).ok_or("the account doesn't say how long the text was")?;
        let within = |span: (usize, usize)| match span.1 <= bytes {
            true => Ok(span),
            false => Err(format!("{}..{} is past the end of the text, {bytes} bytes", span.0, span.1)),
        };
        let place = |value: &Value| span_of(value).and_then(within);
        let declarations = list(&value, "decls", |decl| {
            Ok(TypedDeclaration {
                id: decl.field("id").and_then(text_of).ok_or("a declaration has no `id`")?.to_owned(),
                role: owned(decl.field("role")),
                span: place(decl)?,
                ty: owned(decl.field("type")),
                params: list(decl, "params", |param| Ok(Parameter { name: owned(param.field("name")), span: place(param)?, ty: owned(param.field("type")) }))?,
                result: owned(decl.field("result")),
            })
        })?;
        let references = list(&value, "refs", |reference| {
            Ok(Reference {
                span: place(reference)?,
                id: reference.field("id").and_then(text_of).ok_or("a name has no `id`")?.to_owned(),
                module: owned(reference.field("module")),
                ty: owned(reference.field("type")),
            })
        })?;
        let calls = list(&value, "calls", |call| {
            let callee = call.field("callee").ok_or("a call has no `callee`")?;
            Ok(Call {
                span: place(call)?,
                callee: within(pair(callee)?)?,
                args: list(call, "args", |arg| {
                    Ok(Argument {
                        position: arg.field("position").and_then(whole).ok_or("an argument has no `position`")?,
                        span: place(arg)?,
                        ty: owned(arg.field("type")),
                    })
                })?,
            })
        })?;
        let expressions = list(&value, "exprs", |expression| Ok(Typed { span: place(expression)?, ty: owned(expression.field("type")) }))?;
        let errors = list(&value, "errors", |error| {
            Ok(SyntaxError { span: place(error)?, message: error.field("message").and_then(text_of).unwrap_or_default().to_owned() })
        })?;
        Ok(Self { file: value.field("file").and_then(text_of).unwrap_or_default().to_owned(), bytes, declarations, references, calls, expressions, errors })
    }

    /// Whether this is the map of `source`, as far as can be told: of text as long, its
    /// places all on characters' edges in it.
    pub fn is_of(&self, source: &str) -> bool {
        let edge = |span: &(usize, usize)| source.is_char_boundary(span.0) && source.is_char_boundary(span.1);
        self.bytes == source.len()
            && self.declarations.iter().all(|decl| edge(&decl.span))
            && self.references.iter().all(|reference| edge(&reference.span))
            && self.calls.iter().all(|call| edge(&call.span) && edge(&call.callee) && call.args.iter().all(|arg| edge(&arg.span)))
            && self.expressions.iter().all(|expression| edge(&expression.span))
    }

    /// The typed declaration of an id: its definition, where it has a signature as well.
    pub fn declaration(&self, id: &str) -> Option<&TypedDeclaration> {
        let mut of = self.declarations.iter().filter(|decl| decl.id == id);
        let first = of.next()?;
        Some(std::iter::once(first).chain(of).find(|decl| decl.role.as_deref() != Some("signature")).unwrap_or(first))
    }
}

/// Studies the script at `path`, whose text is `text` (as it was read, or as an editor has
/// it), for its types with MeadowBoot (`meadowboot types --json`). It is studied as it is
/// built: a package of its own, in `.mira/types` beside it, with mira's bindings as the
/// package `Mira` it depends on.
pub fn read_types(path: &Path, text: &str) -> Result<TypeMap, String> {
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_stem().and_then(|stem| stem.to_str()).ok_or_else(|| format!("{} has no name", path.display()))?.to_lowercase();
    types_of_text(&name, text, &folder.join(".mira").join("types"))
}

/// Studies `text`, the script `name`, for its types, laid out as a package in the folder
/// `out` (what is written there is kept, so a second study is quicker).
pub fn types_of_text(name: &str, text: &str, out: &Path) -> Result<TypeMap, String> {
    let (package, _, _turn) = super::scripts::meadow_package(name, out, text)?;
    // MeadowBoot finds the package a file is in from the file itself: it is studied as
    // saved there, not given on standard input (where it wouldn't find `Mira`).
    let main = package.join("src").join("Main.mw");
    // Within a time: the turn at the package is held while MeadowBoot studies it, and one
    // that never finished would keep every later study of the script waiting.
    let output = output_within(std::process::Command::new(super::syntax::meadowboot()).args(["types", "--json"]).arg(&main), LONGEST_STUDY)?;
    if !output.status.success() {
        return Err(format!("MeadowBoot didn't study {name} for its types: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    let map = TypeMap::from_json(&String::from_utf8_lossy(&output.stdout))?;
    match map.is_of(text) {
        true => Ok(map),
        false => Err(format!("MeadowBoot's types for {name} are of other text than it was given")),
    }
}

/// The longest MeadowBoot is given to study a script for its types (the longest of mira's
/// take some seconds).
const LONGEST_STUDY: std::time::Duration = std::time::Duration::from_secs(90);

/// What `command` writes, once it has finished; stopped, and an error, if it hasn't within
/// `limit`.
fn output_within(command: &mut std::process::Command, limit: std::time::Duration) -> Result<std::process::Output, String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|err| format!("can't run MeadowBoot: {err}"))?;
    // Read beside the waiting, so that a full pipe can't stall it.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut said = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut said);
            }
            said
        })
    };
    let stdout = drain(child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let stderr = drain(child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let began = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if began.elapsed() < limit => std::thread::sleep(std::time::Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("MeadowBoot didn't finish within {} s, and was stopped", limit.as_secs()));
            }
            Err(err) => return Err(format!("MeadowBoot stopped: {err}")),
        }
    };
    Ok(std::process::Output { status, stdout: stdout.join().unwrap_or_default(), stderr: stderr.join().unwrap_or_default() })
}

fn text_of(value: &Value) -> Option<&str> {
    match value {
        Value::Text(text) => Some(text),
        _ => None,
    }
}

fn owned(value: Option<&Value>) -> Option<String> {
    value.and_then(text_of).map(str::to_owned)
}

fn whole(value: &Value) -> Option<usize> {
    value.as_f64().filter(|n| *n >= 0.0 && n.fract() == 0.0 && *n <= usize::MAX as f64).map(|n| n as usize)
}

fn pair(value: &Value) -> Result<(usize, usize), String> {
    match value {
        Value::List(ends) if ends.len() == 2 => match (whole(&ends[0]), whole(&ends[1])) {
            (Some(start), Some(end)) if start <= end => Ok((start, end)),
            _ => Err("a span is two places, the first no later than the second".to_owned()),
        },
        _ => Err("a span is two places".to_owned()),
    }
}

fn span_of(value: &Value) -> Result<(usize, usize), String> {
    pair(value.field("span").ok_or("something has no `span`")?)
}

/// The list `name` in `value`, each read by `read`; none there is an empty list.
fn list<T>(value: &Value, name: &str, read: impl Fn(&Value) -> Result<T, String>) -> Result<Vec<T>, String> {
    match value.field(name) {
        Some(Value::List(items)) if items.len() > MOST => Err(format!("more than {MOST} in `{name}`")),
        Some(Value::List(items)) => items.iter().map(read).collect(),
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(_) => Err(format!("`{name}` is not a list")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A script's types as MeadowBoot gives them (cut from what it says of examples/sound).
    const SOUND: &str = r#"{"format":"meadow-types/1","file":"Sound.mw","bytes":120,
      "decls":[
        {"id":"use:Mira as M","span":[0,11],"type":null},
        {"id":"value:noteAt","role":"signature","span":[12,30],"type":"Int -> Float"},
        {"id":"value:noteAt","role":"definition","span":[31,90],"type":"Int -> Float","params":[{"name":"i","span":[42,51],"type":"Int"},{"name":null,"span":[52,55],"type":"()"}],"result":"Float"},
        {"id":"value:scale","role":"definition","span":[91,120],"type":"[Float]"}],
      "refs":[
        {"span":[60,63],"id":"value:len","module":"Std.Collections.Vector","type":"[Float] -> Int"},
        {"span":[64,69],"id":"value:scale","module":null,"type":"[Float]"}],
      "calls":[{"span":[60,69],"callee":[60,63],"args":[{"position":0,"span":[64,69],"type":"[Float]"}]}],
      "exprs":[{"span":[60,69],"type":"Int"},{"span":[64,69],"type":"[Float]"}],
      "errors":[]}"#;

    #[test]
    fn a_scripts_types_are_read_as_meadowboot_gives_them() {
        let map = TypeMap::from_json(SOUND).unwrap();
        assert_eq!((map.file.as_str(), map.bytes, map.declarations.len()), ("Sound.mw", 120, 4));
        assert_eq!(map.declarations[0].ty, None);
        let note = map.declaration("value:noteAt").unwrap();
        assert_eq!((note.role.as_deref(), note.result.as_deref()), (Some("definition"), Some("Float")), "the definition, not its signature");
        assert_eq!(note.params[0], Parameter { name: Some("i".to_owned()), span: (42, 51), ty: Some("Int".to_owned()) });
        assert_eq!(note.params[1].name, None);
        assert_eq!(map.references[1], Reference { span: (64, 69), id: "value:scale".to_owned(), module: None, ty: Some("[Float]".to_owned()) });
        assert_eq!(map.references[0].module.as_deref(), Some("Std.Collections.Vector"));
        assert_eq!(map.calls[0].args[0].position, 0);
        assert_eq!(map.expressions.len(), 2);
        assert!(map.declaration("value:gone").is_none());
        // Of text as long as it was, and of no other.
        assert!(map.is_of(&"x".repeat(120)));
        assert!(!map.is_of(&"x".repeat(119)));
        // A place in the middle of a character is not of that text.
        assert!(!map.is_of(&format!("{}é{}", "x".repeat(63), "x".repeat(55))));
    }

    #[test]
    fn types_not_in_the_format_or_past_the_text_are_refused() {
        for (wrong, because) in [
            (SOUND.replace("meadow-types/1", "meadow-types/2"), "format"),
            (SOUND.replace(r#""bytes":120"#, r#""bytes":100"#), "past the end"),
            (SOUND.replace(r#""bytes":120"#, r#""bytes":-1"#), "how long"),
            (SOUND.replace("[64,69]", "[69,64]"), "first no later"),
            (SOUND.replace(r#""callee":[60,63]"#, r#""callee":[60,630]"#), "past the end"),
            (SOUND.replace(r#""id":"value:scale","module""#, r#""module""#), "no `id`"),
            (SOUND.replace(r#""position":0,"#, ""), "no `position`"),
            (SOUND.replace(r#""exprs":["#, r#""exprs":{"a":1},"x":["#), "not a list"),
            ("[1, 2".to_owned(), "not JSON"),
        ] {
            let err = TypeMap::from_json(&wrong).unwrap_err();
            assert!(err.contains(because), "{because}: {err}");
        }
        // Nested past reason: not read at all.
        let deep = format!(r#"{{"format":"meadow-types/1","bytes":1,"x":{}1{}}}"#, "[".repeat(64), "]".repeat(64));
        assert!(TypeMap::from_json(&deep).is_err());
    }

    /// A script is laid out as a package of its own, in a folder of its own within the one
    /// given: never over the bindings (whose folder `mira` is, and on Windows `mira.` and
    /// `MIRA ` too), never a folder above (`..`), nor a name Windows keeps for a device.
    #[test]
    fn a_script_is_laid_out_in_a_folder_of_its_own_whatever_it_is_called() {
        let out = std::env::temp_dir().join(format!("mira-types-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let mut folders = std::collections::HashSet::new();
        for name in ["mira", "MIRA", "mira.", "mira ", "mira..", "..", ".", "con", "nul", "a/../../b", "c:", "green"] {
            let text = format!("-- {name}
");
            let (package, title, turn) = crate::plugin::scripts::meadow_package(name, &out, &text).unwrap_or_else(|err| panic!("{name:?}: {err}"));
            drop(turn);
            assert_eq!(package.parent(), Some(out.as_path()), "{name:?}: {}", package.display());
            let folder = package.file_name().unwrap().to_str().unwrap().to_owned();
            assert!(folder.starts_with("script_") && folder.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'), "{name:?}: {folder}");
            assert!(!title.eq_ignore_ascii_case("mira"), "{name:?}: {title}");
            assert_eq!(std::fs::read_to_string(package.join("src").join("Main.mw")).unwrap(), text, "{name:?}");
            folders.insert(folder);
            // The bindings are as they were, and nothing of the script's is among them.
            let lib = std::fs::read_to_string(out.join("Mira").join("src").join("Lib.mw")).unwrap();
            assert_eq!(lib, include_str!("../../bindings/meadow/src/Lib.mw"), "{name:?}");
            assert!(std::fs::read_to_string(out.join("Mira").join("Meadow.toml")).unwrap().contains("name = \"Mira\""), "{name:?}");
            assert!(!out.join("Mira").join("src").join("Main.mw").exists(), "{name:?}");
            assert!(!out.join("Main.mw").exists() && !out.join("src").exists() && !out.join("Meadow.toml").exists(), "{name:?}");
        }
        assert!(folders.contains("script_green") && folders.contains("script_mira_script"), "{folders:?}");
        let _ = std::fs::remove_dir_all(&out);
    }

    /// A MeadowBoot that never finishes is stopped, and said to have been, within its time.
    #[test]
    fn a_study_that_never_ends_is_stopped() {
        let mut hang = match cfg!(windows) {
            true => {
                let mut ping = std::process::Command::new("ping");
                ping.args(["-n", "60", "127.0.0.1"]);
                ping
            }
            false => {
                let mut sleep = std::process::Command::new("sleep");
                sleep.arg("60");
                sleep
            }
        };
        let began = std::time::Instant::now();
        let err = output_within(&mut hang, std::time::Duration::from_secs(1)).unwrap_err();
        assert!(err.contains("didn't finish"), "{err}");
        assert!(began.elapsed() < std::time::Duration::from_secs(10), "{:?}", began.elapsed());
        // And one that does is heard out.
        let mut quick = match cfg!(windows) {
            true => {
                let mut cmd = std::process::Command::new("cmd");
                cmd.args(["/C", "echo said"]);
                cmd
            }
            false => {
                let mut echo = std::process::Command::new("echo");
                echo.arg("said");
                echo
            }
        };
        let output = output_within(&mut quick, std::time::Duration::from_secs(30)).unwrap();
        assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("said"));
    }

    fn have_meadowboot() -> bool {
        if std::process::Command::new(super::super::syntax::meadowboot()).arg("--version").output().is_ok() {
            return true;
        }
        assert!(std::env::var("MIRA_REQUIRE_MEADOWBOOT").as_deref() != Ok("1"), "MeadowBoot is required but could not be run");
        eprintln!("skipped: MeadowBoot is not here, so real types were not read");
        false
    }

    /// Every Meadow script mira's examples have, studied by the real MeadowBoot with mira's
    /// bindings: typed with no mistakes, of the text it was; each of its own names means one
    /// of its declarations, as its tree has them; the bindings' names are known as `Mira`'s;
    /// and names come in the order they are written.
    #[test]
    fn every_example_script_is_typed_with_the_bindings_by_the_real_meadowboot() {
        if !have_meadowboot() {
            return;
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let out = std::env::temp_dir().join(format!("mira-types-examples-{}", std::process::id()));
        for script in ["examples/nine_greens/Greens.mw", "examples/retro_dunk/Dunk.mw", "examples/sacred_sites/Sites.mw", "examples/sound/Sound.mw", "examples/tail_lights_script/TailLights.mw", "examples/voxel_world/World.mw"] {
            let source = std::fs::read_to_string(root.join(script)).unwrap();
            let name = Path::new(script).file_stem().unwrap().to_str().unwrap().to_lowercase();
            let map = types_of_text(&name, &source, &out).unwrap_or_else(|err| panic!("{script}: {err}"));
            assert!(map.errors.is_empty(), "{script}: {:?}", map.errors.first());
            assert!(map.is_of(&source), "{script}");
            let tree = super::super::syntax::read_text(script, &source).unwrap();
            let declared: std::collections::HashSet<String> = tree.declarations().into_iter().map(|decl| decl.id).collect();
            for decl in &map.declarations {
                assert!(declared.contains(&decl.id) || decl.id.contains('/'), "{script}: {} isn't in the tree", decl.id);
            }
            let typed: std::collections::HashSet<&str> = map.declarations.iter().map(|decl| decl.id.as_str()).collect();
            for reference in map.references.iter().filter(|reference| reference.module.is_none()) {
                assert!(typed.contains(reference.id.as_str()), "{script}: {} means nothing declared", reference.id);
            }
            assert!(map.references.iter().any(|reference| reference.module.as_deref() == Some("Mira")), "{script}: no name is the bindings'");
            assert!(map.references.windows(2).all(|two| two[0].span <= two[1].span), "{script}: names out of order");
            assert!(map.declarations.iter().any(|decl| decl.id.starts_with("value:") && decl.ty.is_some()), "{script}: nothing typed");
        }
        let _ = std::fs::remove_dir_all(&out);
    }

    /// A script with a mistake in it is still typed round the mistake, and a file studied
    /// from where it is saved is typed with its package (`.mira/types` beside it).
    #[test]
    fn a_script_with_a_mistake_is_typed_round_it() {
        if !have_meadowboot() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("mira-types-mistake-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Broken.mw");
        // As an editor has it: not saved where the script is, only where it is studied.
        let text = "fun greet (n : Int) : Int = n + 1\n\nfun broken () : Int = )\n\nfun main () : Int = greet 41\n";
        let map = read_types(&path, text).unwrap();
        assert!(map.is_of(text));
        assert!(!path.exists());
        assert!(!map.errors.is_empty());
        assert_eq!(map.declaration("value:greet").and_then(|decl| decl.ty.as_deref()), Some("Int -> Int"));
        assert!(map.references.iter().any(|reference| reference.id == "value:greet" && reference.module.is_none()), "{:?}", map.references);
        assert!(folder.join(".mira").join("types").join("script_broken").join("src").join("Main.mw").exists());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
