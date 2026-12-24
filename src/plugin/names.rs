//! What each name in a script means, and the type of each: what the node editor draws its
//! wires from, and writes on its boxes.
//!
//! Idyll reads a script as a module of its package, renames and type checks it, and says
//! (`idyll names --json`, format `idyll-names/1`, as its `docs/EDITOR.md` has it):
//!
//! - each place the script binds a name: what kind of thing it is, its type as the checker
//!   worked it out, and for one at the top its declaration's id, made as the script's tree
//!   makes it ([`syntax`](super::syntax): `value:area`, `type:Shape/Circle`);
//! - each name the script uses, and what it means: one of the script's own, by its place
//!   among those, or one from elsewhere (mira's bindings, Std, the prelude), with its module;
//! - and what is wrong in the script. A script with mistakes is still read: the names round
//!   them are resolved and typed.
//!
//! Places are byte offsets into the text, the end not included, as in the tree.

use std::path::Path;

use crate::reflect::{json, Value};

use super::syntax::SyntaxError;

/// The format this reads.
pub const FORMAT: &str = "idyll-names/1";

/// A place where the script binds a name.
#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    /// Its name, as written (an operator without its parentheses).
    pub name: String,
    /// `value`, `type`, `constructor`, `field`, `effect`, `operation`, `trait`, `method` or
    /// `instance` at the top; `parameter`, `let` or `pattern` inside a definition.
    pub kind: String,
    /// Where the name is bound.
    pub span: (usize, usize),
    /// For one at the top, its declaration's id, as the script's tree has it.
    pub declaration: Option<String>,
    /// Its type, as Idyll writes one; nothing where the checker couldn't work it out.
    pub ty: Option<String>,
    /// Bound inside a definition.
    pub local: bool,
}

/// What a name written in the script means.
#[derive(Clone, Debug, PartialEq)]
pub enum Meaning {
    /// One of the script's own definitions, by its place in [`NameMap::definitions`].
    Own(usize),
    /// One from elsewhere.
    External { module: String, name: String, kind: String, ty: Option<String> },
}

/// A name written in the script, and what it means.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub span: (usize, usize),
    pub means: Meaning,
}

/// What Idyll says of the names in a script.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NameMap {
    pub file: String,
    /// In the order they are written.
    pub definitions: Vec<Definition>,
    /// In the order they are written.
    pub references: Vec<Reference>,
    pub errors: Vec<SyntaxError>,
}

/// The most of each list read from one account: a script with more than this is not one
/// anyone wrote, and the editor would draw no more of it.
const MOST: usize = 1 << 20;

impl NameMap {
    /// Reads Idyll's account of a script's names (`idyll-names/1`).
    pub fn from_json(text: &str) -> Result<Self, String> {
        // The account is flat: lists of records, each a few levels deep.
        let value = json::parse_to_depth(text, 16).map_err(|err| format!("not JSON: {err}"))?;
        let format = value.field("format").and_then(text_of);
        if format != Some(FORMAT) {
            return Err(format!("the names are in the format {format:?}, and this reads {FORMAT}"));
        }
        let mut definitions = Vec::new();
        for (at, definition) in items(&value, "definitions")?.iter().enumerate() {
            // Each says its place, which the references point at: they are in order.
            if definition.field("id").and_then(whole) != Some(at) {
                return Err(format!("the definition at {at} doesn't say it is"));
            }
            definitions.push(Definition {
                name: definition.field("name").and_then(text_of).ok_or("a definition has no `name`")?.to_owned(),
                kind: definition.field("kind").and_then(text_of).ok_or("a definition has no `kind`")?.to_owned(),
                span: span_of(definition)?,
                declaration: owned(definition.field("declaration")),
                ty: owned(definition.field("type")),
                local: matches!(definition.field("local"), Some(Value::Bool(true))),
            });
        }
        let references = items(&value, "references")?
            .iter()
            .map(|reference| {
                let means = match (reference.field("definition"), reference.field("external")) {
                    (Some(own), _) => {
                        let own = whole(own).filter(|own| *own < definitions.len()).ok_or("a name means a definition that isn't there")?;
                        Meaning::Own(own)
                    }
                    (None, Some(external)) => Meaning::External {
                        module: external.field("module").and_then(text_of).unwrap_or_default().to_owned(),
                        name: external.field("name").and_then(text_of).unwrap_or_default().to_owned(),
                        kind: external.field("kind").and_then(text_of).unwrap_or_default().to_owned(),
                        ty: owned(external.field("type")),
                    },
                    (None, None) => return Err("a name means nothing".to_owned()),
                };
                Ok(Reference { span: span_of(reference)?, means })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let errors = items(&value, "errors")?
            .iter()
            .map(|error| Ok(SyntaxError { span: span_of(error)?, message: error.field("message").and_then(text_of).unwrap_or_default().to_owned() }))
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self { file: value.field("file").and_then(text_of).unwrap_or_default().to_owned(), definitions, references, errors })
    }

    /// Whether this is the map of `source`, as far as can be told: its places all within the
    /// text, on characters' edges.
    pub fn is_of(&self, source: &str) -> bool {
        let edge = |span: &(usize, usize)| span.1 <= source.len() && source.is_char_boundary(span.0) && source.is_char_boundary(span.1);
        self.definitions.iter().all(|definition| edge(&definition.span))
            && self.references.iter().all(|reference| edge(&reference.span))
            && self.errors.iter().all(|error| edge(&error.span))
    }

    /// The definition of a declaration at the top, by its id (`value:area`).
    pub fn declaration(&self, id: &str) -> Option<&Definition> {
        self.definitions.iter().find(|definition| definition.declaration.as_deref() == Some(id))
    }

    /// The id of the declaration of the script's a reference means, if it means one at the
    /// top (not a parameter or a `let`, nor another module's).
    pub fn declaration_meant(&self, reference: &Reference) -> Option<&str> {
        match reference.means {
            Meaning::Own(own) => self.definitions.get(own).and_then(|definition| definition.declaration.as_deref()),
            Meaning::External { .. } => None,
        }
    }
}

/// A type as Idyll writes it, as a person would read it on a box: without how many times a
/// value is used (`[1]`, `[0..1]`), and without the name of a parameter not named (`_ : `).
/// `(_ : [1] Int) -> Int` is `Int -> Int`; `(api : Int) -> Int32 ! Process` stays as it is.
pub fn plain_type(ty: &str) -> String {
    // Quantities first: `[` and digits (and `..`, and `ω`), then `]` and a space.
    let mut without = String::with_capacity(ty.len());
    let mut rest = ty;
    while let Some(at) = rest.find('[') {
        without.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        match after.find(']') {
            Some(end) if end > 0 && after[..end].chars().all(|c| c.is_ascii_digit() || c == '.' || c == 'ω') => {
                rest = after[end + 1..].strip_prefix(' ').unwrap_or(&after[end + 1..]);
            }
            _ => {
                without.push('[');
                rest = after;
            }
        }
    }
    without.push_str(rest);
    // Then `(_ : T)`: `T`, or `(T)` where `T` is a function's (an arrow, or an effect).
    let mut plain = String::with_capacity(without.len());
    let mut rest = without.as_str();
    while let Some(at) = rest.find("(_ : ") {
        plain.push_str(&rest[..at]);
        let inner = &rest[at + 5..];
        let Some(end) = closing(inner) else {
            plain.push_str(&rest[at..]);
            rest = "";
            break;
        };
        let ty = &inner[..end];
        if ty.contains("->") || ty.contains(" ! ") {
            plain.push('(');
            plain.push_str(ty);
            plain.push(')');
        } else {
            plain.push_str(ty);
        }
        rest = &inner[end + 1..];
    }
    plain.push_str(rest);
    plain
}

/// Where the bracket that closes one already open is, in `text`: the first `)` not matched
/// by a `(` before it.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (at, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => return (c == ')').then_some(at),
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Reads the script at `path`, whose text is `text` (as it was read, or as an editor has it),
/// for what its names mean, with Idyll (`idyll names --json`). It is read as it is built: a
/// package of its own, in `.mira/names` beside it, with mira's bindings as the package `Mira`
/// it depends on.
pub fn read_names(path: &Path, text: &str) -> Result<NameMap, String> {
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_stem().and_then(|stem| stem.to_str()).ok_or_else(|| format!("{} has no name", path.display()))?.to_lowercase();
    names_of_text(&name, text, &folder.join(".mira").join("names"))
}

/// Reads `text`, the script `name`, for what its names mean, laid out as a package in the
/// folder `out` (what is written there is kept, so a second reading is quicker: the bindings
/// are compiled once).
pub fn names_of_text(name: &str, text: &str, out: &Path) -> Result<NameMap, String> {
    let (package, _, _turn) = super::scripts::idyll_package(name, out, text)?;
    // Idyll finds the package a file is in from the file itself: it is read as saved there,
    // where it finds `Mira`. Run from the package, so that the file is named as it is there.
    let mut idyll = std::process::Command::new(super::scripts::idyll());
    idyll.current_dir(&package).args(["names", "--json"]).arg(Path::new("src").join("Main.idl"));
    // Within a time: the turn at the package is held while Idyll reads it, and one that never
    // finished would keep every later reading of the script waiting.
    let output = super::syntax::output_within(&mut idyll, None, LONGEST_STUDY)?;
    if !output.status.success() {
        return Err(format!("Idyll didn't say what the names in {name} mean: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    let map = NameMap::from_json(&String::from_utf8_lossy(&output.stdout))?;
    match map.is_of(text) {
        true => Ok(map),
        false => Err(format!("Idyll's names for {name} are of other text than it was given")),
    }
}

/// The longest Idyll is given to read a script for its names: the first reading compiles
/// mira's bindings, which takes some seconds.
const LONGEST_STUDY: std::time::Duration = std::time::Duration::from_secs(120);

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

fn span_of(value: &Value) -> Result<(usize, usize), String> {
    match value.field("span").ok_or("something has no `span`")? {
        Value::List(ends) if ends.len() == 2 => match (whole(&ends[0]), whole(&ends[1])) {
            (Some(start), Some(end)) if start <= end => Ok((start, end)),
            _ => Err("a span is two places, the first no later than the second".to_owned()),
        },
        _ => Err("a span is two places".to_owned()),
    }
}

/// The list `name` in `value`; none there is an empty list.
fn items<'a>(value: &'a Value, name: &str) -> Result<&'a [Value], String> {
    match value.field(name) {
        Some(Value::List(items)) if items.len() > MOST => Err(format!("more than {MOST} in `{name}`")),
        Some(Value::List(items)) => Ok(items.as_slice()),
        None | Some(Value::Null) => Ok(&[]),
        Some(_) => Err(format!("`{name}` is not a list")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Idyll says of `use Std.Collections.List (map)`, `double`, and `all = map double
    /// #[1, 2]` (its docs' own example).
    const MAIN: &str = r#"{"format": "idyll-names/1", "file": "Main.idl",
 "errors": [],
 "definitions": [
  {"id": 0, "name": "double", "kind": "value", "span": [52, 58], "declaration": "value:double", "type": "(_ : [1] Int) -> Int", "local": false},
  {"id": 1, "name": "n", "kind": "parameter", "span": [59, 60], "declaration": null, "type": "Int", "local": true},
  {"id": 2, "name": "all", "kind": "value", "span": [85, 88], "declaration": "value:all", "type": "List Int", "local": false}],
 "references": [
  {"span": [26, 29], "external": {"module": "Std.Collections.List", "name": "map", "kind": "value", "type": "{e : Effect} -> (f : a -> b ! e) -> (xs : List a) -> List b ! e"}},
  {"span": [32, 38], "definition": 0},
  {"span": [41, 44], "external": {"module": "Prelude", "name": "Int", "kind": "type", "type": null}},
  {"span": [63, 64], "definition": 1},
  {"span": [95, 101], "definition": 0}]}"#;

    #[test]
    fn a_scripts_names_are_read_as_idyll_gives_them() {
        let map = NameMap::from_json(MAIN).unwrap();
        assert_eq!((map.file.as_str(), map.definitions.len(), map.references.len()), ("Main.idl", 3, 5));
        let double = map.declaration("value:double").unwrap();
        assert_eq!((double.span, double.ty.as_deref(), double.local), ((52, 58), Some("(_ : [1] Int) -> Int"), false));
        assert_eq!(map.definitions[1], Definition { name: "n".into(), kind: "parameter".into(), span: (59, 60), declaration: None, ty: Some("Int".into()), local: true });
        assert_eq!(map.references[1].means, Meaning::Own(0));
        assert_eq!(map.declaration_meant(&map.references[1]), Some("value:double"));
        assert_eq!(map.declaration_meant(&map.references[3]), None, "a parameter");
        assert_eq!(map.declaration_meant(&map.references[0]), None, "another module's");
        assert!(matches!(&map.references[2].means, Meaning::External { module, name, ty: None, .. } if module == "Prelude" && name == "Int"));
        assert!(map.declaration("value:gone").is_none());
        // Of text at least as long, its places on characters' edges.
        assert!(map.is_of(&"x".repeat(101)));
        assert!(!map.is_of(&"x".repeat(100)));
        assert!(!map.is_of(&format!("{}é{}", "x".repeat(58), "x".repeat(41))));
    }

    #[test]
    fn names_not_in_the_format_are_refused() {
        for (wrong, because) in [
            (MAIN.replace("idyll-names/1", "idyll-names/2"), "format"),
            (MAIN.replace("[95, 101]", "[101, 95]"), "first no later"),
            (MAIN.replace(r#""definition": 0}]}"#, r#""definition": 7}]}"#), "isn't there"),
            (MAIN.replace(r#""id": 1,"#, r#""id": 4,"#), "doesn't say"),
            (MAIN.replace(r#""kind": "parameter", "#, ""), "no `kind`"),
            (MAIN.replace(r#"{"span": [63, 64], "definition": 1}"#, r#"{"span": [63, 64]}"#), "means nothing"),
            (MAIN.replace(r#""errors": [],"#, r#""errors": {},"#), "not a list"),
            ("[1, 2".to_owned(), "not JSON"),
        ] {
            let err = NameMap::from_json(&wrong).unwrap_err();
            assert!(err.contains(because), "{because}: {err}");
        }
        // Nested past reason: not read at all.
        let deep = format!(r#"{{"format":"idyll-names/1","x":{}1{}}}"#, "[".repeat(64), "]".repeat(64));
        assert!(NameMap::from_json(&deep).is_err());
    }

    #[test]
    fn a_type_is_written_plain_for_a_box() {
        for (written, plain) in [
            ("(_ : [1] Int) -> Int", "Int -> Int"),
            ("(_ : [0..1] Point) -> Int", "Point -> Int"),
            ("(api : Int) -> (app : Int) -> Int32 ! Process", "(api : Int) -> (app : Int) -> Int32 ! Process"),
            ("(self : [0..1] Point) -> Int", "(self : Point) -> Int"),
            ("(_ : [1] List Float) -> (_ : [1] a -> b) -> Int", "List Float -> (a -> b) -> Int"),
            ("List Int", "List Int"),
            ("[Float]", "[Float]"),
            ("(_ : [1] Int", "(_ : Int"),
            ("", ""),
        ] {
            assert_eq!(plain_type(written), plain, "{written}");
        }
    }

    fn have_idyll() -> bool {
        if std::process::Command::new(super::super::scripts::idyll()).arg("--version").output().is_ok() {
            return true;
        }
        assert!(std::env::var("MIRA_REQUIRE_IDYLL").as_deref() != Ok("1"), "Idyll is required but could not be run");
        eprintln!("skipped: Idyll is not here, so real names were not read");
        false
    }

    /// Every Idyll script mira's examples have, read by the real Idyll with mira's bindings:
    /// no mistakes; each declaration of its own a name means is one its tree has; the
    /// bindings' names are known as `Mira`'s; and names come in the order they are written.
    #[test]
    fn every_example_script_is_read_for_its_names_by_the_real_idyll() {
        if !have_idyll() {
            return;
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let out = std::env::temp_dir().join(format!("mira-names-examples-{}", std::process::id()));
        for script in ["examples/nine_greens/Greens.idl", "examples/retro_dunk/Dunk.idl", "examples/sacred_sites/Sites.idl", "examples/sound/Sound.idl", "examples/tail_lights_script/TailLights.idl", "examples/voxel_world/World.idl"] {
            let source = std::fs::read_to_string(root.join(script)).unwrap();
            let name = Path::new(script).file_stem().unwrap().to_str().unwrap().to_lowercase();
            let map = names_of_text(&name, &source, &out).unwrap_or_else(|err| panic!("{script}: {err}"));
            assert!(map.errors.is_empty(), "{script}: {:?}", map.errors.first());
            assert!(map.is_of(&source), "{script}");
            let tree = super::super::syntax::read_text(script, &source).unwrap();
            for reference in &map.references {
                let Some(id) = map.declaration_meant(reference) else { continue };
                assert!(tree.declaration(id).is_some(), "{script}: {id} isn't in the tree");
            }
            assert!(map.references.iter().any(|reference| matches!(&reference.means, Meaning::External { module, .. } if module == "Mira")), "{script}: no name is the bindings'");
            assert!(map.references.windows(2).all(|two| two[0].span <= two[1].span), "{script}: names out of order");
            assert!(map.definitions.iter().any(|definition| !definition.local && definition.ty.is_some()), "{script}: nothing typed");
        }
        let _ = std::fs::remove_dir_all(&out);
    }

    /// A script with a mistake in it is still read round the mistake, and one read from where
    /// it is saved is read with its package (`.mira/names` beside it).
    #[test]
    fn a_script_with_a_mistake_is_read_round_it() {
        if !have_idyll() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("mira-names-mistake-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Broken.idl");
        // As an editor has it: not saved where the script is, only where it is read.
        let text = "greet : Int -> Int\ngreet n = n + 1\n\nmain : () -> Int\nmain () = greet \"one\"\n";
        let map = read_names(&path, text).unwrap();
        assert!(map.is_of(text));
        assert!(!path.exists());
        assert!(!map.errors.is_empty(), "a String is no Int");
        assert_eq!(map.declaration("value:greet").and_then(|greet| greet.ty.as_deref()).map(plain_type).as_deref(), Some("Int -> Int"));
        assert!(map.references.iter().any(|reference| map.declaration_meant(reference) == Some("value:greet")), "{:?}", map.references);
        assert!(folder.join(".mira").join("names").join("script_broken").join("src").join("Main.idl").exists());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
