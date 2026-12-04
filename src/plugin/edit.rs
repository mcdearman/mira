//! Edits made to a script as the node editor makes them: to its text, by what MeadowBoot says
//! of it, and checked by MeadowBoot before they are kept.
//!
//! A definition renamed is its name replaced where it is declared (its signature and its
//! definition) and wherever a name means it ([`types`](super::types)'s references): not
//! wherever the same letters are written, so a parameter or a `let` of that name, another
//! module's, or a field of it, is left alone. The script so edited is studied again, and the
//! edit is kept only if every name means what it meant before, the renamed one by its new
//! name, and nothing is newly wrong: a new name that a parameter of the same name would take
//! over (`fun f (x : Int) = g x` with `g` renamed `x`) is refused, not made. Names are
//! compared where they are, not counted, so a mistake already in the script can't hide one.
//! Not renamed: a definition exported (`@export`), which the engine finds by its name; and a
//! field, as MeadowBoot doesn't yet say each place one is named (in a record built with it).

use std::path::Path;

use super::{
    syntax::{Node, SyntaxTree},
    types::TypeMap,
};

/// The name a declaration's id gives it (`value:area` is `area`, `type:Shape/Circle` is
/// `Circle`, `value:f#2` is `f`).
pub fn name_of(id: &str) -> &str {
    let (_, name) = id.split_once(':').unwrap_or(("", id));
    let name = name.rsplit('/').next().unwrap_or(name);
    name.split('#').next().unwrap_or(name)
}

/// The id a declaration would have if it were called `to`.
pub fn id_renamed(id: &str, to: &str) -> String {
    let (kind, rest) = id.split_once(':').unwrap_or(("", id));
    // A second of one name (`#2`) is only that while the first is there: renamed, it is
    // the first of its new name.
    match rest.rsplit_once('/') {
        Some((owner, _)) => format!("{kind}:{owner}/{to}"),
        None => format!("{kind}:{to}"),
    }
}

/// Whether `to` can name what `id` names: a value's name begins with a small letter or `_`,
/// a type's or a constructor's with a capital; then letters, digits, `_` and `'`. A field is
/// not renamed: MeadowBoot doesn't yet say each place one is named (a record built with it).
fn fits(id: &str, to: &str) -> Result<(), String> {
    let kind = id.split(':').next().unwrap_or_default();
    let constructor = kind == "type" && id.contains('/') && name_of(id).starts_with(|c: char| c.is_uppercase());
    if kind == "type" && id.contains('/') && !constructor {
        return Err(format!("{id} is a field, and a field can't be renamed yet: not every place it is named is known"));
    }
    let mut chars = to.chars();
    let first = chars.next().ok_or("a name has at least a letter")?;
    let begins = match kind {
        "value" => first.is_ascii_lowercase() || first == '_',
        "type" => first.is_ascii_uppercase(),
        _ => return Err(format!("{id} is not a definition that can be renamed here")),
    };
    if !begins {
        let wanted = if kind == "value" { "a small letter or `_`" } else { "a capital" };
        return Err(format!("`{to}` can't name {id}: its name begins with {wanted}"));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'') || to.len() > 256 {
        return Err(format!("`{to}` is not a name: letters, digits, `_` and `'`, after the first"));
    }
    Ok(())
}

/// A script with a definition renamed: its text, and the places in the text as it was where
/// the name was replaced, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Renamed {
    pub text: String,
    pub places: Vec<(usize, usize)>,
}

/// `source` with the declaration `id` renamed `to`: where it is declared, and wherever a name
/// in the script means it (by `types`, which must be of `source`, as `tree` must). Not checked
/// for what the new name would mean: see [`rename_holds`]. A definition exported (`@export`)
/// is not renamed: the engine finds it by its name.
pub fn renamed(tree: &SyntaxTree, types: &TypeMap, source: &str, id: &str, to: &str) -> Result<Renamed, String> {
    if !tree.is_of(source) || !types.is_of(source) {
        return Err("the script has changed since it was read".to_owned());
    }
    fits(id, to)?;
    let from = name_of(id);
    if from == to {
        return Err(format!("{id} is called `{to}` already"));
    }
    let wanted = id_renamed(id, to);
    if types.declarations.iter().any(|decl| decl.id == wanted) || tree.declarations().iter().any(|decl| decl.id == wanted) {
        return Err(format!("there is a {wanted} already"));
    }
    let declared: Vec<&Node> = nodes_of(&tree.tree, id);
    if declared.is_empty() {
        return Err(format!("the script declares no {id}"));
    }
    if declared.iter().any(|node| exported(node)) {
        return Err(format!("{id} is exported (`@export`): the engine finds it by its name, so it keeps it"));
    }
    let mut spans = Vec::new();
    for node in &declared {
        let named = first_name(node, from).ok_or_else(|| format!("{id}'s name isn't written where it is declared"))?;
        spans.push(named);
    }
    for reference in types.references.iter().filter(|reference| reference.id == id && reference.module.is_none()) {
        let (start, end) = reference.span;
        match source.get(start..end) {
            Some(written) if written == from => spans.push(reference.span),
            written => return Err(format!("{id} is meant at byte {start} by `{}`, which is not its name as it is: not renamed", written.unwrap_or_default())),
        }
    }
    spans.sort_unstable();
    spans.dedup();
    if spans.windows(2).any(|two| two[0].1 > two[1].0) {
        return Err(format!("places where {id} is named overlap"));
    }
    let mut edited = String::with_capacity(source.len() + spans.len() * to.len());
    let mut at = 0;
    for &(start, end) in &spans {
        edited.push_str(&source[at..start]);
        edited.push_str(to);
        at = end;
    }
    edited.push_str(&source[at..]);
    Ok(Renamed { text: edited, places: spans })
}

/// Whether a rename of `id` to `renamed` (`to_length` bytes, put at `places`) did only that:
/// each name means, in the same place (moved by the rename), what it meant before (one that
/// meant `id` meaning `renamed`), no name means anything that didn't, and nothing is wrong
/// that wasn't.
pub fn rename_holds(before: &TypeMap, after: &TypeMap, id: &str, renamed: &str, places: &[(usize, usize)], to_length: usize) -> Result<(), String> {
    if after.errors.len() > before.errors.len() {
        let new = after.errors.iter().find(|error| !before.errors.iter().any(|was| was.message == error.message)).or(after.errors.last());
        return Err(format!("renamed, the script has a mistake: {}", new.map_or("", |error| error.message.as_str())));
    }
    // Where a place in the text before is in the text after.
    let moved = |at: usize| {
        let shift: isize = places.iter().filter(|(_, end)| *end <= at).map(|(start, end)| to_length as isize - (end - start) as isize).sum();
        at.saturating_add_signed(shift)
    };
    let mut was: Vec<((usize, usize), String, Option<String>)> = before
        .references
        .iter()
        .map(|reference| {
            // A type renamed renames its constructors' and fields' ids with it.
            let within = reference.id.strip_prefix(id).filter(|rest| rest.starts_with('/'));
            let means = match (reference.module.is_none(), reference.id == id, within) {
                (true, true, _) => renamed.to_owned(),
                (true, false, Some(rest)) => format!("{renamed}{rest}"),
                _ => reference.id.clone(),
            };
            ((moved(reference.span.0), moved(reference.span.1)), means, reference.module.clone())
        })
        .collect();
    let mut is: Vec<((usize, usize), String, Option<String>)> = after.references.iter().map(|reference| (reference.span, reference.id.clone(), reference.module.clone())).collect();
    was.sort_unstable();
    is.sort_unstable();
    if was != is {
        let changed = was
            .iter()
            .find(|meant| !is.contains(meant))
            .map(|(span, means, _)| format!("at byte {}, {means}", span.0))
            .or_else(|| is.iter().find(|meant| !was.contains(meant)).map(|(span, means, _)| format!("at byte {}, now {means}", span.0)))
            .unwrap_or_default();
        return Err(format!("renamed, a name would mean something else than it did ({changed}): the new name is taken by something already there"));
    }
    if !after.declarations.iter().any(|decl| decl.id == renamed) {
        return Err(format!("renamed, there is no {renamed}"));
    }
    Ok(())
}

/// The script at `path`, whose text is `source`, with `id` renamed `to`, and checked by
/// MeadowBoot to mean what it did: read, studied for its types, edited, and studied again.
/// Takes some seconds; nothing is written but MeadowBoot's own working copy.
pub fn rename_in(path: &Path, source: &str, id: &str, to: &str) -> Result<String, String> {
    let name = path.display().to_string();
    let tree = super::syntax::read_text(&name, source)?;
    let before = super::types::read_types(path, source)?;
    let edit = renamed(&tree, &before, source, id, to)?;
    let tree_after = super::syntax::read_text(&name, &edit.text)?;
    if tree_after.errors.len() > tree.errors.len() {
        return Err(format!("`{to}` can't be written there: {}", tree_after.errors.last().map_or("", |error| error.message.as_str())));
    }
    let after = super::types::read_types(path, &edit.text)?;
    rename_holds(&before, &after, id, &id_renamed(id, to), &edit.places, to.len())?;
    Ok(edit.text)
}

/// Whether a declaration is exported (`@export`): found by its name from outside the script.
fn exported(node: &Node) -> bool {
    node.children.iter().filter(|child| child.kind == "Attr").any(|attr| {
        let mut stack = vec![attr];
        while let Some(at) = stack.pop() {
            if at.text.as_deref().is_some_and(|text| text.trim_start_matches('@') == "export") {
                return true;
            }
            stack.extend(at.children.iter());
        }
        false
    })
}

/// Every node of the declaration `id` (its signature and its definition), however deep.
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

/// Where the first name written `name` is under a node, up to the first node declaring
/// something else (a type's constructors are within it, and named there too).
fn first_name(node: &Node, name: &str) -> Option<(usize, usize)> {
    let mut stack = vec![node];
    while let Some(at) = stack.pop() {
        if !std::ptr::eq(at, node) && at.id.is_some() {
            continue;
        }
        if matches!(at.kind.as_str(), "LowerIdent" | "UpperIdent") && at.text.as_deref() == Some(name) && !at.trivia {
            return Some(at.span);
        }
        stack.extend(at.children.iter().rev());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::types::{Reference, TypedDeclaration};

    fn leaf(kind: &str, text: &str, at: &mut usize) -> Node {
        let node = Node { kind: kind.into(), span: (*at, *at + text.len()), text: Some(text.into()), trivia: kind == "ws", id: None, role: None, children: Vec::new() };
        *at += text.len();
        node
    }

    /// `fun area (r : Float) : Float = r * r` and `fun main () : Float = area 2.0`, as
    /// MeadowBoot reads them, and what it says the names mean.
    fn shapes() -> (SyntaxTree, TypeMap, String) {
        let mut at = 0;
        let mut decl = |id: &str, tokens: &[(&str, &str)]| {
            let start = at;
            let children: Vec<Node> = tokens.iter().map(|(kind, text)| leaf(kind, text, &mut at)).collect();
            Node { kind: "Decl".into(), span: (start, at), text: None, trivia: false, id: Some(id.into()), role: Some("definition".into()), children }
        };
        let area = decl("value:area", &[("Fun", "fun"), ("ws", " "), ("LowerIdent", "area"), ("ws", " "), ("LowerIdent", "r"), ("ws", " "), ("Eq", "="), ("ws", " "), ("LowerIdent", "r"), ("ws", "\n")]);
        let main = decl("value:main", &[("Fun", "fun"), ("ws", " "), ("LowerIdent", "main"), ("ws", " "), ("Eq", "="), ("ws", " "), ("LowerIdent", "area"), ("ws", " "), ("LowerIdent", "area"), ("ws", "\n")]);
        let source = "fun area r = r\nfun main = area area\n".to_owned();
        let tree = SyntaxTree { file: "Shapes.mw".into(), bytes: source.len(), errors: Vec::new(), tree: Node { kind: "File".into(), span: (0, source.len()), text: None, trivia: false, id: None, role: None, children: vec![area, main] } };
        assert!(tree.is_of(&source));
        let typed = |id: &str| TypedDeclaration { id: id.into(), role: Some("definition".into()), span: (0, 0), ty: None, params: Vec::new(), result: None };
        let reference = |at: usize, id: &str| Reference { span: (at, at + 4), id: id.into(), module: None, ty: None };
        let types = TypeMap {
            bytes: source.len(),
            declarations: vec![typed("value:area"), typed("value:main")],
            references: vec![reference(26, "value:area"), reference(31, "value:area")],
            ..TypeMap::default()
        };
        assert_eq!(&source[26..30], "area");
        assert_eq!(&source[31..35], "area");
        (tree, types, source)
    }

    #[test]
    fn a_definition_is_renamed_where_it_is_declared_and_meant() {
        let (tree, types, source) = shapes();
        let edit = renamed(&tree, &types, &source, "value:area", "square").unwrap();
        assert_eq!(edit.text, "fun square r = r\nfun main = square square\n");
        assert_eq!(edit.places, [(4, 8), (26, 30), (31, 35)]);
        // Only where a name means it: one the types don't say is `area`'s is left.
        let mut fewer = types.clone();
        fewer.references.pop();
        assert_eq!(renamed(&tree, &fewer, &source, "value:area", "square").unwrap().text, "fun square r = r\nfun main = square area\n");
    }

    #[test]
    fn a_rename_that_cant_be_made_is_refused() {
        let (tree, types, source) = shapes();
        for (id, to, because) in [
            ("value:area", "Square", "small letter"),
            ("value:area", "sq uare", "not a name"),
            ("value:area", "", "at least a letter"),
            ("value:area", "area", "already"),
            ("value:area", "main", "there is a value:main"),
            ("value:gone", "here", "declares no"),
            ("trait:Add/(+)", "plus", "can be renamed"),
            ("type:Shape", "shape", "a capital"),
            ("type:Point/x", "y", "a field"),
        ] {
            let err = renamed(&tree, &types, &source, id, to).unwrap_err();
            assert!(err.contains(because), "{id} -> {to}: {err}");
        }
        // A name meant at a place not written as the name: not guessed at.
        let mut odd = types.clone();
        odd.references[1].span = (30, 34);
        assert!(renamed(&tree, &odd, &source, "value:area", "square").unwrap_err().contains("not its name"));
        // Types of other text.
        let mut other = types.clone();
        other.bytes += 1;
        assert!(renamed(&tree, &other, &source, "value:area", "square").is_err());
        // Exported (`@export`): the engine finds it by its name, so it is not renamed.
        let mut tree = tree.clone();
        let token = |kind: &str, text: &str| Node { kind: kind.into(), span: (0, 0), text: Some(text.into()), trivia: false, id: None, role: None, children: Vec::new() };
        let name = Node { kind: "AttrName".into(), span: (0, 0), text: None, trivia: false, id: None, role: None, children: vec![token("LowerIdent", "export")] };
        let attr = Node { kind: "Attr".into(), span: (0, 0), text: None, trivia: false, id: None, role: None, children: vec![token("At", "@"), name] };
        tree.tree.children[0].children.insert(0, attr);
        assert!(exported(&tree.tree.children[0]));
        assert!(!exported(&tree.tree.children[1]));
    }

    #[test]
    fn a_rename_holds_only_if_every_name_means_what_it_did() {
        let (_, before, _) = shapes();
        // `area` renamed `square` (two bytes longer) at three places: the names after are
        // where those before were, moved along.
        let places = [(4, 8), (26, 30), (31, 35)];
        let holds = |after: &TypeMap| rename_holds(&before, after, "value:area", "value:square", &places, 6);
        let mut after = before.clone();
        after.declarations[0].id = "value:square".into();
        for (reference, at) in after.references.iter_mut().zip([28, 35]) {
            reference.id = "value:square".into();
            reference.span = (at, at + 6);
        }
        assert!(holds(&after).is_ok());
        // As many names meaning it, one in another place (a name that was unbound meaning
        // it now, while one that did no longer does): refused.
        let mut elsewhere = after.clone();
        elsewhere.references[1].span = (2, 8);
        assert!(holds(&elsewhere).unwrap_err().contains("mean something else"));
        // One name taken by something else of the new name: refused.
        let mut taken = after.clone();
        taken.references[1].id = "value:other".into();
        assert!(holds(&taken).unwrap_err().contains("mean something else"));
        // One name no longer meaning anything (a parameter of the new name took it).
        let mut lost = after.clone();
        lost.references.pop();
        assert!(holds(&lost).is_err());
        // A new mistake.
        let mut wrong = after.clone();
        wrong.errors.push(crate::plugin::syntax::SyntaxError { span: (0, 1), message: "no".into() });
        assert!(holds(&wrong).unwrap_err().contains("mistake"));
    }

    #[test]
    fn names_and_ids_of_declarations() {
        assert_eq!(name_of("value:area"), "area");
        assert_eq!(name_of("type:Shape/Circle"), "Circle");
        assert_eq!(name_of("value:f#2"), "f");
        assert_eq!(id_renamed("type:Shape/Circle", "Round"), "type:Shape/Round");
        assert_eq!(id_renamed("value:f#2", "g"), "value:g");
        assert!(fits("type:Point/x", "y").unwrap_err().contains("field"));
        assert!(fits("type:Shape/Circle", "round").is_err());
    }

    fn have_meadowboot() -> bool {
        if std::process::Command::new(super::super::syntax::meadowboot()).arg("--version").output().is_ok() {
            return true;
        }
        assert!(std::env::var("MIRA_REQUIRE_MEADOWBOOT").as_deref() != Ok("1"), "MeadowBoot is required but could not be run");
        eprintln!("skipped: MeadowBoot is not here");
        false
    }

    /// With the real MeadowBoot: a value, a type and a constructor renamed where they are
    /// meant and nowhere else; and a new name that a parameter would take over is refused.
    #[test]
    fn the_real_meadowboot_renames_what_is_meant_and_refuses_a_capture() {
        if !have_meadowboot() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("mira-rename-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Shapes.mw");
        let source = concat!(
            "data Shape = Circle Float | Square Float\n\n",
            "fun area (s : Shape) : Float = match s with\n  | Shape.Circle r -> r * r\n  | Shape.Square r -> r\n\n",
            "fun twice (area : Float) : Float = area + area\n\n",
            "fun main () : Float = twice (area (Shape.Circle 2.0))\n",
        );
        let edited = rename_in(&path, source, "value:area", "size").unwrap();
        assert_eq!(edited, source.replace("fun area (s", "fun size (s").replace("twice (area (", "twice (size ("), "the parameter `area` of twice is its own");
        let edited = rename_in(&path, source, "type:Shape", "Form").unwrap();
        assert!(edited.starts_with("data Form = ") && edited.contains("Form.Circle r") && edited.contains("(s : Form)"), "{edited}");
        let edited = rename_in(&path, source, "type:Shape/Circle", "Round").unwrap();
        assert_eq!(edited.matches("Round").count(), 3, "{edited}");
        assert!(!edited.contains("Circle"), "{edited}");
        // `twice` renamed `area`: there is an `area` already.
        assert!(rename_in(&path, source, "value:twice", "area").is_err());
        // A parameter called `r` would take `twice` over in `g`.
        let capture = "fun twice (x : Float) : Float = x + x\n\nfun g (r : Float) : Float = twice r\n";
        let err = rename_in(&path, capture, "value:twice", "r").unwrap_err();
        assert!(err.contains("mean something else") || err.contains("mistake"), "{err}");
        // A keyword is no name.
        assert!(rename_in(&path, capture, "value:twice", "match").is_err());
        // A mistake already there (`x` unbound in `k`) doesn't hide a parameter taking the new
        // name over: `h`'s `f 1` would call its own `x`, though there'd be no mistake left.
        let mistaken = "fun f (n : Int) : Int = n + 1\n\nfun h (x : Int -> Int) : Int = f 1\n\nfun k () : Int = x 2\n";
        let err = rename_in(&path, mistaken, "value:f", "x").unwrap_err();
        assert!(err.contains("mean something else"), "{err}");
        // Exported: the engine finds it by its name.
        let exported = "@export\nfun go_setup (s : Int) : Int = s\n";
        assert!(rename_in(&path, exported, "value:go_setup", "start").unwrap_err().contains("exported"));
        // A field: not every place it is named is said, so it is not renamed.
        let fields = "record Point = { x : Float, y : Float }\n\nfun px (p : Point) : Float = p.x\n";
        assert!(rename_in(&path, fields, "type:Point/x", "z").unwrap_err().contains("field"));
        assert!(!path.exists(), "nothing written where the script is");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
