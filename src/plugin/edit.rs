//! Edits made to a script as the node editor makes them: to its text, as Idyll says, and
//! checked by Idyll before they are kept.
//!
//! A definition renamed is renamed by Idyll (`idyll rename --json`, format `idyll-rename/1`):
//! where it is declared (its signature and each equation) and wherever a name in the script
//! means it, not wherever the same letters are written, so a parameter or a `let` of that
//! name, or another module's, is left alone. A record's field is renamed with its
//! projection, a trait's method with its record's field and its default. Idyll renames the
//! script again with the edits made and compares every use of every name with what it was:
//! a new name that clashes with one already there, is shadowed where it is used, or would
//! capture another's use, is refused, not made.
//!
//! Not renamed here: a definition exported (`@export`), which the engine finds by its name.

use std::path::Path;

use crate::reflect::{json, Value};

use super::syntax::{Node, SyntaxTree};

/// The format of Idyll's answer to a rename.
pub const FORMAT: &str = "idyll-rename/1";

/// The name a declaration's id gives it (`value:area` is `area`, `type:Shape/Circle` is
/// `Circle`, `value:f#2` is `f`, `value:Inner.g` is `g`, `value:(<+>)` is `(<+>)`).
pub fn name_of(id: &str) -> &str {
    let (_, name) = id.split_once(':').unwrap_or(("", id));
    let name = name.split('#').next().unwrap_or(name);
    let name = match name.rsplit_once('/') {
        Some((_, member)) => member,
        None => name,
    };
    // Under a module written in the script (`Inner.g`), but not an operator with a dot in it.
    match name.starts_with('(') {
        true => name,
        false => name.rsplit('.').next().unwrap_or(name),
    }
}

/// The id a declaration would have if it were called `to`.
pub fn id_renamed(id: &str, to: &str) -> String {
    let (kind, rest) = id.split_once(':').unwrap_or(("", id));
    // A second of one name (`#2`) is only that while the first is there: renamed, it is the
    // first of its new name.
    let rest = rest.split('#').next().unwrap_or(rest);
    let to = match to.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
        true => to.to_owned(),
        false => format!("({to})"),
    };
    match rest.rsplit_once('/') {
        Some((owner, _)) => format!("{kind}:{owner}/{to}"),
        None => match rest.starts_with('(') {
            true => format!("{kind}:{to}"),
            // Kept under a module written in the script.
            false => match rest.rsplit_once('.') {
                Some((module, _)) => format!("{kind}:{module}.{to}"),
                None => format!("{kind}:{to}"),
            },
        },
    }
}

/// An edit Idyll says a rename is: the bytes of `span` of the script, replaced by `text`.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub span: (usize, usize),
    pub text: String,
}

/// Reads Idyll's answer to a rename of a name in `file` (as it was named to Idyll): the edits
/// to make to it, in order, or why it was refused. An edit to any other file is refused: a
/// script is a package of its own, and renames in mira's bindings are not made.
pub fn edits_of(said: &str, file: &Path) -> Result<Vec<Edit>, String> {
    let value = json::parse_to_depth(said, 16).map_err(|err| format!("Idyll's answer is not JSON: {err}"))?;
    let format = value.field("format").and_then(text_of);
    if format != Some(FORMAT) {
        return Err(format!("Idyll answered in the format {format:?}, and this reads {FORMAT}"));
    }
    if let Some(why) = value.field("error").and_then(text_of) {
        return Err(why.to_owned());
    }
    let Some(Value::List(edits)) = value.field("edits") else { return Err("Idyll's answer has no `edits`".to_owned()) };
    let mut found: Vec<Edit> = Vec::with_capacity(edits.len());
    for edit in edits {
        let named = edit.field("file").and_then(text_of).ok_or("an edit names no file")?;
        if !Path::new(named).components().eq(file.components()) {
            return Err(format!("the rename would change {named} too, and only the script is renamed in"));
        }
        let span = match edit.field("span") {
            Some(Value::List(ends)) if ends.len() == 2 => match (whole(&ends[0]), whole(&ends[1])) {
                (Some(start), Some(end)) if start <= end => (start, end),
                _ => return Err("an edit's span is two places, the first no later than the second".to_owned()),
            },
            _ => return Err("an edit has no span".to_owned()),
        };
        found.push(Edit { span, text: edit.field("text").and_then(text_of).ok_or("an edit has no `text`")?.to_owned() });
    }
    found.sort_by_key(|edit| edit.span);
    if found.windows(2).any(|two| two[0].span.1 > two[1].span.0) {
        return Err("the rename's edits overlap".to_owned());
    }
    Ok(found)
}

/// `source` with `edits` made (in order, not overlapping, as [`edits_of`] gives them).
pub fn edited(source: &str, edits: &[Edit]) -> Result<String, String> {
    let mut text = String::with_capacity(source.len() + edits.iter().map(|edit| edit.text.len()).sum::<usize>());
    let mut at = 0;
    for edit in edits {
        let (start, end) = edit.span;
        if start < at || end > source.len() || !source.is_char_boundary(start) || !source.is_char_boundary(end) {
            return Err(format!("{start}..{end} is not a place in the script's {} bytes", source.len()));
        }
        text.push_str(&source[at..start]);
        text.push_str(&edit.text);
        at = end;
    }
    text.push_str(&source[at..]);
    Ok(text)
}

/// Where the declaration `id`'s name is written where it is declared, in `tree`: what Idyll
/// is asked to rename. Refused for one the script doesn't declare, and for one exported
/// (`@export`), which the engine finds by its name.
pub fn name_place(tree: &SyntaxTree, id: &str) -> Result<(usize, usize), String> {
    let declared = nodes_of(&tree.tree, id);
    if declared.is_empty() {
        return Err(format!("the script declares no {id}"));
    }
    if declared.iter().any(|node| exported(node)) {
        return Err(format!("{id} is exported (`@export`): the engine finds it by its name, so it keeps it"));
    }
    let name = name_of(id);
    let written = name.strip_prefix('(').and_then(|name| name.strip_suffix(')')).unwrap_or(name);
    declared.iter().find_map(|node| first_name(node, written)).ok_or_else(|| format!("{id}'s name isn't written where it is declared"))
}

/// The script at `path`, whose text is `source`, with the declaration `id` renamed `to`, as
/// Idyll renames it and checks it means what it did: laid out as a package of its own (in
/// `.mira/names` beside the script, as it is read for its names), and renamed there. Nothing
/// is written but Idyll's own working copy; the text renamed is given back.
pub fn rename_in(path: &Path, source: &str, id: &str, to: &str) -> Result<String, String> {
    if to.is_empty() || to.len() > 256 || to.chars().any(char::is_whitespace) {
        return Err(format!("`{to}` is not a name"));
    }
    if name_of(id) == to {
        return Err(format!("{id} is called `{to}` already"));
    }
    let tree = super::syntax::read_text(&path.display().to_string(), source)?;
    let at = name_place(&tree, id)?;
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_stem().and_then(|stem| stem.to_str()).ok_or_else(|| format!("{} has no name", path.display()))?.to_lowercase();
    let (package, _, _turn) = super::scripts::idyll_package(&name, &folder.join(".mira").join("names"), source)?;
    let main = Path::new("src").join("Main.idl");
    let mut idyll = std::process::Command::new(super::scripts::idyll());
    idyll.current_dir(&package).arg("rename").arg(&main).args(["--at", &at.0.to_string(), "--to", to, "--json"]);
    let output = super::syntax::output_within(&mut idyll, None, LONGEST_RENAME)?;
    let said = String::from_utf8_lossy(&output.stdout);
    // Refused or not, Idyll answers on standard output; only a rename it couldn't begin is
    // said on standard error alone.
    if said.trim().is_empty() {
        return Err(format!("Idyll didn't rename {id}: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    let edits = edits_of(&said, &main)?;
    if edits.is_empty() {
        return Err(format!("Idyll found nothing to rename for {id}"));
    }
    edited(source, &edits)
}

/// The longest Idyll is given to rename in a script.
const LONGEST_RENAME: std::time::Duration = std::time::Duration::from_secs(120);

/// Whether a declaration is exported (`@export`): found by its name from outside the script.
fn exported(node: &Node) -> bool {
    node.children.iter().filter(|child| child.kind == "AttrLine").any(|attr| {
        attr.children.iter().find(|leaf| !leaf.trivia && leaf.kind != "At").and_then(|leaf| leaf.text.as_deref()) == Some("export")
    })
}

/// Every node of the declaration `id` (its signature and each equation), however deep.
fn nodes_of<'a>(root: &'a Node, id: &str) -> Vec<&'a Node> {
    let mut found = Vec::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if node.id.as_deref() == Some(id) {
            found.push(node);
            continue;
        }
        stack.extend(node.children.iter().rev());
    }
    found
}

/// Where the first name written `name` is under a node, not looking into a node that
/// declares something else (a type's constructors are within it).
fn first_name(node: &Node, name: &str) -> Option<(usize, usize)> {
    let mut stack = vec![node];
    while let Some(at) = stack.pop() {
        if !std::ptr::eq(at, node) && at.id.is_some() {
            continue;
        }
        let a_name = matches!(at.kind.as_str(), "LowerIdent" | "UpperIdent" | "OpIdent" | "ConOpIdent" | "BacktickIdent");
        if a_name && !at.trivia && at.text.as_deref().map(|text| text.trim_matches('`')) == Some(name) {
            return Some(at.span);
        }
        stack.extend(at.children.iter().rev());
    }
    None
}

fn text_of(value: &Value) -> Option<&str> {
    match value {
        Value::Text(text) => Some(text),
        _ => None,
    }
}

fn whole(value: &Value) -> Option<usize> {
    value.as_f64().filter(|n| *n >= 0.0 && n.fract() == 0.0 && *n <= usize::MAX as f64).map(|n| n as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declarations_name_and_its_id_renamed() {
        for (id, name) in [("value:area", "area"), ("type:Shape/Circle", "Circle"), ("value:f#2", "f"), ("value:Inner.g", "g"), ("value:(<+>)", "(<+>)"), ("type:Point/x", "x"), ("effect:Log/log", "log")] {
            assert_eq!(name_of(id), name, "{id}");
        }
        assert_eq!(id_renamed("value:area", "size"), "value:size");
        assert_eq!(id_renamed("type:Shape/Circle", "Round"), "type:Shape/Round");
        assert_eq!(id_renamed("value:f#2", "g"), "value:g");
        assert_eq!(id_renamed("value:Inner.g", "h"), "value:Inner.h");
        assert_eq!(id_renamed("value:(<+>)", "<->"), "value:(<->)");
        assert_eq!(id_renamed("type:Point/x", "z"), "type:Point/z");
    }

    #[test]
    fn idyll_s_edits_are_read_and_made() {
        let main = Path::new("src").join("Main.idl");
        let said = r#"{"format": "idyll-rename/1", "edits": [
  {"file": "src/Main.idl", "span": [52, 58], "text": "twice"},
  {"file": "src/Main.idl", "span": [32, 38], "text": "twice"}]}"#;
        let edits = edits_of(said, &main).unwrap();
        assert_eq!(edits, [Edit { span: (32, 38), text: "twice".into() }, Edit { span: (52, 58), text: "twice".into() }], "in order");
        let source = format!("{}double{}double{}", "a".repeat(32), "b".repeat(14), "c".repeat(3));
        assert_eq!(edited(&source, &edits).unwrap(), format!("{}twice{}twice{}", "a".repeat(32), "b".repeat(14), "c".repeat(3)));
        assert!(edited("short", &edits).is_err());
        // Refused, and why.
        let refused = r#"{"format": "idyll-rename/1", "error": "renaming `double` to `all` would clash: duplicate binding of all"}"#;
        assert!(edits_of(refused, &main).unwrap_err().contains("would clash"));
        for (wrong, because) in [
            (said.replace("idyll-rename/1", "idyll-rename/2"), "format"),
            (said.replacen("src/Main.idl", "../Mira/src/Lib.idl", 1), "only the script"),
            (said.replace("[32, 38]", "[50, 54]"), "overlap"),
            (said.replace("[32, 38]", "[38, 32]"), "no later"),
            (r#"{"format": "idyll-rename/1"}"#.to_owned(), "no `edits`"),
            ("{".to_owned(), "not JSON"),
        ] {
            let err = edits_of(&wrong, &main).unwrap_err();
            assert!(err.contains(because), "{because}: {err}");
        }
    }

    fn have_idyll() -> bool {
        if std::process::Command::new(super::super::scripts::idyll()).arg("--version").output().is_ok() {
            return true;
        }
        assert!(std::env::var("MIRA_REQUIRE_IDYLL").as_deref() != Ok("1"), "Idyll is required but could not be run");
        eprintln!("skipped: Idyll is not here, so nothing was renamed");
        false
    }

    /// Renamed by the real Idyll: where it is meant, and nowhere else; a name that would
    /// clash, or that a parameter would take over, refused; an export kept.
    #[test]
    fn a_definition_is_renamed_where_it_is_meant() {
        if !have_idyll() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("mira-rename-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Shapes.idl");
        let text = concat!(
            "area : Float -> Float\n",
            "area r = r * r\n\n",
            "twice : Float -> Float\n",
            "twice x = area x + area x\n\n",
            "record Point = { x : Float, y : Float }\n\n",
            "far : Point -> Float\n",
            "far p = p.x + p.y\n\n",
            "@export\n",
            "run : () -> Float\n",
            "run () = twice (far Point { x = 1.0, y = 2.0 })\n",
        );
        let renamed = rename_in(&path, text, "value:area", "square").unwrap();
        assert_eq!(renamed, text.replace("area", "square"));
        assert!(!path.exists(), "nothing written where the script is");
        // `twice`'s parameter is called `x`: `area` can't be.
        let err = rename_in(&path, text, "value:area", "x").unwrap_err();
        assert!(err.contains("would"), "{err}");
        assert!(rename_in(&path, text, "value:area", "twice").unwrap_err().contains("clash"));
        assert!(rename_in(&path, text, "value:run", "start").unwrap_err().contains("@export"));
        assert!(rename_in(&path, text, "value:gone", "here").unwrap_err().contains("declares no"));
        assert!(rename_in(&path, text, "value:area", "area").unwrap_err().contains("already"));
        // A field, with its uses.
        let renamed = rename_in(&path, text, "type:Point/x", "across").unwrap();
        assert!(renamed.contains("{ across : Float, y : Float }") && renamed.contains("p.across + p.y") && renamed.contains("{ across = 1.0, y = 2.0 }"), "{renamed}");
        assert!(renamed.contains("twice x = area x + area x"), "a parameter of the same name is left alone");
        // A type, and a name of the wrong kind for one.
        assert_eq!(rename_in(&path, text, "type:Point", "Spot").unwrap(), text.replace("Point", "Spot"));
        assert!(rename_in(&path, text, "type:Point", "spot").is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
