//! Edits made to a script as the node editor makes them: to its text, by what MeadowBoot says
//! of it, and checked by MeadowBoot before they are kept.
//!
//! A definition renamed is its name replaced where it is declared (its signature and its
//! definition) and wherever a name means it ([`types`](super::types)'s references): not
//! wherever the same letters are written, so a parameter or a `let` of that name, another
//! module's, or a field of it, is left alone. A field is renamed in its record's declaration
//! and wherever it is named (read, given in a record built or updated, matched in a pattern);
//! one named and bound at once (`{ x }`, in a pattern or a record built) is written out
//! (`{ z = x }`), so the variable keeps its name. The script so edited is studied again, and the
//! edit is kept only if every name means what it meant before, the renamed one by its new
//! name, and nothing is newly wrong: a new name that a parameter of the same name would take
//! over (`fun f (x : Int) = g x` with `g` renamed `x`) is refused, not made. Names are
//! compared where they are, not counted, so a mistake already in the script can't hide one.
//! Not renamed: a definition exported (`@export`), which the engine finds by its name.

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

/// Whether `id` is a record's field (`type:Point/x`), not a constructor (`type:Shape/Circle`).
fn is_field(id: &str) -> bool {
    id.starts_with("type:") && id.contains('/') && !name_of(id).starts_with(|c: char| c.is_uppercase())
}

/// Whether `to` can name what `id` names: a value's or a field's name begins with a small
/// letter or `_`, a type's or a constructor's with a capital; then letters, digits, `_` and `'`.
fn fits(id: &str, to: &str) -> Result<(), String> {
    let kind = id.split(':').next().unwrap_or_default();
    let mut chars = to.chars();
    let first = chars.next().ok_or("a name has at least a letter")?;
    let small = kind == "value" || is_field(id);
    let begins = match kind {
        "value" | "type" if small => first.is_ascii_lowercase() || first == '_',
        "type" => first.is_ascii_uppercase(),
        _ => return Err(format!("{id} is not a definition that can be renamed here")),
    };
    if !begins {
        let wanted = if small { "a small letter or `_`" } else { "a capital" };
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
    pub places: Vec<Place>,
}

/// A place in a script where a name was replaced: where, in the text as it was, and what is
/// written there instead.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub span: (usize, usize),
    pub written: String,
    /// For a field named and bound at once (`{ x }`) written out (`{ z = x }`): how long the
    /// field's name is, before ` = ` and the variable's.
    pub label: Option<usize>,
}

impl Place {
    /// Where a name that was at this place is in the text after: a field's name, of one
    /// written out, at its start; any other name, after ` = `.
    fn moved(&self, start: usize, field: bool) -> (usize, usize) {
        match self.label {
            Some(label) if field => (start, start + label),
            Some(label) => (start + label + 3, start + self.written.len()),
            None => (start, start + self.written.len()),
        }
    }
}

/// What a name that MeadowBoot says is a field's is, where it is written.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Label {
    /// Only the field's name (`p.x`, `{ x = a }`), or not a field's at all.
    Name,
    /// The field's name and a variable's at once (`{ x }`, in a pattern, a record built or one
    /// updated).
    Pun,
    /// The field's name and something more, with no value given (`{ x as v }`): not known to
    /// be safe to rename.
    Unclear,
}

/// Whether the name at `span` names a field and binds (or is) a variable at once (`{ x }`, in
/// a pattern, a record built or one updated): MeadowBoot says a field is named there, and the
/// field's place in the record (`PField`, `BraceItem`, `UpdBare`, `UpdField`) is no more than
/// the name. One that is more than the name but gives the field no value is unclear.
fn pun_at(tree: &SyntaxTree, types: &TypeMap, span: (usize, usize)) -> Label {
    if !types.references.iter().any(|reference| reference.span == span && is_field(&reference.id)) {
        return Label::Name;
    }
    let mut at = &tree.tree;
    let mut field = None;
    loop {
        if matches!(at.kind.as_str(), "PField" | "BraceItem" | "UpdBare" | "UpdField") {
            field = Some(at);
        }
        match at.children.iter().find(|child| !child.trivia && child.span.0 <= span.0 && span.1 <= child.span.1) {
            Some(child) => at = child,
            None => break,
        }
    }
    match field {
        Some(field) if field.span == span => Label::Pun,
        Some(field) if field.span.0 == span.0 && !field.children.iter().any(|child| matches!(child.kind.as_str(), "Eq" | "FieldValue" | "PFieldValue" | "UpdValue")) => Label::Unclear,
        _ => Label::Name,
    }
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
    let field = is_field(id);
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
    // A field named and bound at once is written out, the field's name first: renaming the
    // field, the variable keeps its name (`{ z = x }`); renaming the variable, the field keeps
    // its (`{ x = w }`).
    let places = spans
        .into_iter()
        .map(|span| match pun_at(tree, types, span) {
            Label::Pun if field => Ok(Place { span, written: format!("{to} = {from}"), label: Some(to.len()) }),
            Label::Pun => Ok(Place { span, written: format!("{from} = {to}"), label: Some(from.len()) }),
            Label::Unclear => Err(format!("at byte {}, `{from}` names a field and is written with more than its name but no value: not renamed", span.0)),
            Label::Name => Ok(Place { span, written: to.to_owned(), label: None }),
        })
        .collect::<Result<Vec<Place>, String>>()?;
    let mut edited = String::with_capacity(source.len() + places.iter().map(|place| place.written.len()).sum::<usize>());
    let mut at = 0;
    for place in &places {
        edited.push_str(&source[at..place.span.0]);
        edited.push_str(&place.written);
        at = place.span.1;
    }
    edited.push_str(&source[at..]);
    Ok(Renamed { text: edited, places })
}

/// Whether a rename of `id` to `renamed` (written at `places`) did only that: each name means,
/// in the same place (moved by the rename), what it meant before (one that meant `id` meaning
/// `renamed`), no name means anything that didn't, and nothing is wrong that wasn't.
pub fn rename_holds(before: &TypeMap, after: &TypeMap, id: &str, renamed: &str, places: &[Place]) -> Result<(), String> {
    if after.errors.len() > before.errors.len() {
        let new = after.errors.iter().find(|error| !before.errors.iter().any(|was| was.message == error.message)).or(after.errors.last());
        return Err(format!("renamed, the script has a mistake: {}", new.map_or("", |error| error.message.as_str())));
    }
    // Where a place in the text before is in the text after.
    let moved = |at: usize| {
        let shift: isize = places.iter().filter(|place| place.span.1 <= at).map(|place| place.written.len() as isize - (place.span.1 - place.span.0) as isize).sum();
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
            let span = match places.iter().find(|place| place.span == reference.span) {
                Some(place) => place.moved(moved(reference.span.0), is_field(&reference.id)),
                None => (moved(reference.span.0), moved(reference.span.1)),
            };
            (span, means, reference.module.clone())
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
    rename_holds(&before, &after, id, &id_renamed(id, to), &edit.places)?;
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
        assert_eq!(edit.places.iter().map(|place| place.span).collect::<Vec<_>>(), [(4, 8), (26, 30), (31, 35)]);
        assert!(edit.places.iter().all(|place| place.written == "square" && place.label.is_none()));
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
            ("type:Point/x", "Y", "small letter"),
            ("type:Shape/Circle", "round", "a capital"),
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
        let places = [(4, 8), (26, 30), (31, 35)].map(|span| Place { span, written: "square".into(), label: None });
        let holds = |after: &TypeMap| rename_holds(&before, after, "value:area", "value:square", &places);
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
        assert!(fits("type:Point/x", "z").is_ok());
        assert!(fits("type:Point/x", "_z").is_ok());
        assert!(fits("type:Point/x", "Z").unwrap_err().contains("small letter"));
        assert!(is_field("type:Point/x") && !is_field("type:Shape/Circle") && !is_field("type:Point") && !is_field("value:x"));
        assert!(fits("type:Shape/Circle", "round").is_err());
    }

    /// `Point { x, y = a }`, as MeadowBoot reads it: `x` a field named and bound at once, `y`
    /// a field given a value.
    fn built() -> (SyntaxTree, TypeMap, String) {
        let source = "fun f = Point { x, y = a }\n".to_owned();
        let leaf = |kind: &str, start: usize, text: &str| Node { kind: kind.into(), span: (start, start + text.len()), text: Some(text.into()), trivia: false, id: None, role: None, children: Vec::new() };
        let inner = |kind: &str, span: (usize, usize), children: Vec<Node>| Node { kind: kind.into(), span, text: None, trivia: false, id: None, role: None, children };
        let x = inner("BraceItem", (16, 17), vec![inner("AsExpr", (16, 17), vec![leaf("LowerIdent", 16, "x")])]);
        let y = inner("BraceItem", (19, 24), vec![inner("AsExpr", (19, 20), vec![leaf("LowerIdent", 19, "y")]), inner("FieldValue", (21, 24), vec![leaf("Eq", 21, "="), leaf("LowerIdent", 23, "a")])]);
        let brace = inner("BraceE", (14, 26), vec![leaf("LBrace", 14, "{"), x, leaf("Comma", 17, ","), y, leaf("RBrace", 25, "}")]);
        let decl = Node { kind: "Decl".into(), span: (0, 26), text: None, trivia: false, id: Some("value:f".into()), role: Some("definition".into()), children: vec![leaf("Fun", 0, "fun"), leaf("LowerIdent", 4, "f"), leaf("Eq", 6, "="), leaf("UpperIdent", 8, "Point"), brace] };
        let tree = SyntaxTree { file: "Built.mw".into(), bytes: source.len(), errors: Vec::new(), tree: inner("File", (0, source.len()), vec![decl]) };
        let reference = |span: (usize, usize), id: &str| crate::plugin::types::Reference { span, id: id.into(), module: None, ty: None };
        let types = TypeMap { bytes: source.len(), references: vec![reference((16, 17), "type:Point/x"), reference((19, 20), "type:Point/y"), reference((23, 24), "value:a")], ..TypeMap::default() };
        assert_eq!(&source[16..17], "x");
        assert_eq!(&source[19..20], "y");
        (tree, types, source)
    }

    #[test]
    fn a_field_named_and_bound_at_once_is_written_out() {
        let (tree, types, _) = built();
        assert_eq!(pun_at(&tree, &types, (16, 17)), Label::Pun, "`x` alone, a field");
        assert_eq!(pun_at(&tree, &types, (19, 20)), Label::Name, "`y = a`: given a value");
        assert_eq!(pun_at(&tree, &types, (23, 24)), Label::Name, "`a`: no field");
        // A block's lone name (`{ x }`) MeadowBoot doesn't say is a field: not one.
        let mut block = types.clone();
        block.references.remove(0);
        assert_eq!(pun_at(&tree, &block, (16, 17)), Label::Name);
        // The field renamed: the variable keeps its name, after the field's new one.
        let field = Place { span: (16, 17), written: "zed = x".into(), label: Some(3) };
        assert_eq!(field.moved(16, true), (16, 19));
        assert_eq!(field.moved(16, false), (22, 23));
        // The variable renamed: the field keeps its name, and the variable's is after it.
        let variable = Place { span: (16, 17), written: "x = w".into(), label: Some(1) };
        assert_eq!(variable.moved(16, true), (16, 17));
        assert_eq!(variable.moved(16, false), (20, 21));
        let plain = Place { span: (19, 20), written: "zed".into(), label: None };
        assert_eq!(plain.moved(21, true), (21, 24));
    }

    /// A node of a tree made by hand: a name, or one holding others.
    fn token(kind: &str, start: usize, text: &str) -> Node {
        Node { kind: kind.into(), span: (start, start + text.len()), text: Some(text.into()), trivia: false, id: None, role: None, children: Vec::new() }
    }

    fn inner(kind: &str, span: (usize, usize), children: Vec<Node>) -> Node {
        Node { kind: kind.into(), span, text: None, trivia: false, id: None, role: None, children }
    }

    fn field_named(spans: &[((usize, usize), &str)], source: &str, root: Node) -> (SyntaxTree, TypeMap) {
        let tree = SyntaxTree { file: "Fields.mw".into(), bytes: source.len(), errors: Vec::new(), tree: inner("File", (0, source.len()), vec![root]) };
        let references = spans.iter().map(|&(span, id)| crate::plugin::types::Reference { span, id: id.into(), module: None, ty: None }).collect();
        (tree, TypeMap { bytes: source.len(), references, ..TypeMap::default() })
    }

    #[test]
    fn a_field_named_and_bound_at_once_in_an_update_or_a_pattern_is_found() {
        // `{ p | x, y = a }`: `x` alone after `|` is `x = x`; and `{ p | y = a, x }`.
        let source = "fun f = { p | x, y = a }\n";
        let bare = inner("UpdBare", (14, 15), vec![token("LowerIdent", 14, "x")]);
        let set = inner("UpdField", (17, 22), vec![token("LowerIdent", 17, "y"), inner("UpdValue", (19, 22), vec![token("Eq", 19, "="), token("LowerIdent", 21, "a")])]);
        let subject = inner("BraceItem", (10, 11), vec![inner("AsExpr", (10, 11), vec![token("LowerIdent", 10, "p")])]);
        let tail = inner("BraceTail", (12, 22), vec![token("Bar", 12, "|"), inner("UpdBares", (14, 22), vec![bare, token("Comma", 15, ","), set])]);
        let (tree, types) = field_named(&[((14, 15), "type:Point/x"), ((17, 18), "type:Point/y")], source, inner("BraceE", (8, 24), vec![token("LBrace", 8, "{"), subject, tail, token("RBrace", 23, "}")]));
        assert_eq!(pun_at(&tree, &types, (14, 15)), Label::Pun, "`x` alone in an update");
        assert_eq!(pun_at(&tree, &types, (17, 18)), Label::Name, "`y = a` in an update");
        let source = "fun f = { p | y = a, x }\n";
        let set = inner("UpdSet", (14, 19), vec![token("LowerIdent", 14, "y"), token("Eq", 16, "="), token("LowerIdent", 18, "a")]);
        let last = inner("UpdField", (21, 22), vec![token("LowerIdent", 21, "x")]);
        let tail = inner("BraceTail", (12, 22), vec![token("Bar", 12, "|"), set, token("Comma", 19, ","), last]);
        let (tree, types) = field_named(&[((14, 15), "type:Point/y"), ((21, 22), "type:Point/x")], source, inner("BraceE", (8, 24), vec![tail]));
        assert_eq!(pun_at(&tree, &types, (21, 22)), Label::Pun, "`x` alone, last in an update");
        // A pattern's `{ x = q }`: given a pattern, not bound by its name.
        let source = "Point { x = q }";
        let named = inner("PField", (8, 13), vec![token("LowerIdent", 8, "x"), inner("PFieldValue", (10, 13), vec![token("Eq", 10, "="), token("LowerIdent", 12, "q")])]);
        let (tree, types) = field_named(&[((8, 9), "type:Point/x")], source, inner("RecPat", (6, 15), vec![named]));
        assert_eq!(pun_at(&tree, &types, (8, 9)), Label::Name);
        // `{ x as v }`: more than the name, and no value: not guessed at.
        let source = "Point { x as v }";
        let item = inner("BraceItem", (8, 14), vec![inner("AsExpr", (8, 14), vec![token("LowerIdent", 8, "x"), inner("AsTail", (10, 14), vec![token("As", 10, "as"), token("LowerIdent", 13, "v")])])]);
        let (tree, types) = field_named(&[((8, 9), "type:Point/x")], source, inner("BraceE", (6, 16), vec![item]));
        assert_eq!(pun_at(&tree, &types, (8, 9)), Label::Unclear);
    }

    #[test]
    fn a_field_written_out_holds_where_its_names_went() {
        let (_, before, _) = built();
        // `x` renamed `zed`, written out at `{ x }` as `{ zed = x }` (6 bytes longer): `y` and
        // `a` after it are moved along; the field's name is where `x` was.
        let places = [Place { span: (16, 17), written: "zed = x".into(), label: Some(3) }];
        let holds = |after: &TypeMap| rename_holds(&before, after, "type:Point/x", "type:Point/zed", &places);
        let mut after = before.clone();
        after.declarations.push(TypedDeclaration { id: "type:Point/zed".into(), role: None, span: (0, 0), ty: None, params: Vec::new(), result: None });
        after.references[0] = crate::plugin::types::Reference { span: (16, 19), id: "type:Point/zed".into(), module: None, ty: None };
        after.references[1].span = (25, 26);
        after.references[2].span = (29, 30);
        assert!(holds(&after).is_ok(), "{:?}", holds(&after));
        // Told of as the whole of what was written: not where the field's name is.
        let mut whole = after.clone();
        whole.references[0].span = (16, 23);
        assert!(holds(&whole).unwrap_err().contains("mean something else"));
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
        // A field: where its record declares it, read, given in a record built or updated, and
        // matched; named and bound at once (`{ x }`), written out, so the variable is still `x`.
        let fields = concat!(
            "record Point = { x : Float, y : Float }\n\n",
            "fun px (p : Point) : Float = p.x\n\n",
            "fun make (a : Float) : Point = Point { x = a, y = 0.0 }\n\n",
            "fun moved (p : Point) : Point = { p | x = p.x + 1.0 }\n\n",
            "fun pat (p : Point) : Float = match p with\n  | Point { x, y } -> x + y\n\n",
            "fun built (x : Float) : Point = Point { x, y = 0.0 }\n\n",
            "fun pat2 (p : Point) : Float = match p with\n  | Point { x = q } -> q\n\n",
            "fun shift (p : Point) (x : Float) (z : Float) : Point = { p | x, y = z }\n\n",
            "fun shift2 (p : Point) (x : Float) : Point = { p | y = 1.0, x }\n",
        );
        let edited = rename_in(&path, fields, "type:Point/x", "z").unwrap();
        assert_eq!(
            edited,
            concat!(
                "record Point = { z : Float, y : Float }\n\n",
                "fun px (p : Point) : Float = p.z\n\n",
                "fun make (a : Float) : Point = Point { z = a, y = 0.0 }\n\n",
                "fun moved (p : Point) : Point = { p | z = p.z + 1.0 }\n\n",
                "fun pat (p : Point) : Float = match p with\n  | Point { z = x, y } -> x + y\n\n",
                "fun built (x : Float) : Point = Point { z = x, y = 0.0 }\n\n",
                "fun pat2 (p : Point) : Float = match p with\n  | Point { z = q } -> q\n\n",
                // A `z` there already isn't what the field is given: it is still `x`.
                "fun shift (p : Point) (x : Float) (z : Float) : Point = { p | z = x, y = z }\n\n",
                "fun shift2 (p : Point) (x : Float) : Point = { p | y = 1.0, z = x }\n",
            )
        );
        // `{ x as v }`: not guessed at.
        let written_as = "record Point = { x : Float, y : Float }\n\nfun asv (x : Float) : Point = Point { x as v, y = 0.0 }\n";
        assert!(rename_in(&path, written_as, "type:Point/x", "z").unwrap_err().contains("no value"));
        // Another field's name is taken.
        assert!(rename_in(&path, fields, "type:Point/x", "y").unwrap_err().contains("already"));
        // The record renamed: where it is declared, named in a signature, and where a record of
        // it is built or matched (MeadowBoot pre.9); its fields go with it.
        let edited = rename_in(&path, fields, "type:Point", "Spot").unwrap();
        assert_eq!(edited, fields.replace("Point", "Spot"));
        assert!(!path.exists(), "nothing written where the script is");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
