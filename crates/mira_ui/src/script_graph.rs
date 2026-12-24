//! An Idyll script seen as boxes and wires: a box for each definition at the top of the
//! script (its functions and values, its types, effects and traits, and its instances), and a
//! wire from each to every definition it uses, read from the script's own tree
//! (`mira::plugin::syntax`), so that what is drawn is what the text says. The first step of
//! the node editor in mira's `docs/ROADMAP.md`.
//!
//! - Boxes are laid out by what they use: what is used on the left, what uses it to the right.
//! - Drag a box to move it; drag the title to move the whole panel.
//! - Click a box to choose it: its wires light, and its text is shown under the boxes.
//!
//! A definition's uses are what Idyll says the names written in it mean, once it has read the
//! script for its names and types ([`parts_typed`], `mira::plugin::names`), and its box says
//! its type as the checker worked it out. Before then, or without an Idyll that can, they are
//! found by name ([`parts_of`]): a lower-case name is a value's (or an effect's operation, or
//! a trait's method), an upper-case one a type's or one of its constructors', a name under a
//! type (`Shape.Circle`) that type's, and an operator the definition of it; a name a
//! definition binds itself is its own, and another module's (`Ffi.call`) is none of the
//! script's.

use std::collections::{HashMap, HashSet};

use armature::{
    App, Color, Cx, DrawCx, Element, Event, EventCx, FontFamily, Limits, Point, PointerButton,
    Rect, Size, Status, TextLayout, TextStyle, Widget,
};
use mira::plugin::{
    names::{plain_type, NameMap},
    syntax::{line_declares, Node, SyntaxTree},
};

/// One definition at the top of a script.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Its id in the tree, which outlasts edits elsewhere: `value:main`, `type:Shape`.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// `value`, `type`, `effect`, `trait` or `instance`.
    pub kind: String,
    /// The ids of the other definitions it uses, in the order they are first used.
    pub uses: Vec<String>,
    /// Its first line, as written: what its box says under its name, when it has no
    /// signature.
    pub first_line: String,
    /// Its text, as written.
    pub text: String,
    /// Its signature, as written (`area : Shape -> Float`), where it has one: its box says
    /// its type in place of its first line.
    pub signature: Option<String>,
    /// Its type, as Idyll's checker worked it out (`Shape -> Float`), where it is known: what
    /// its box says, before its signature.
    pub ty: Option<String>,
}

/// The most of a definition's text shown under the boxes, in lines.
const MOST_LINES: usize = 14;
/// The most definitions drawn: a script with more is drawn up to there.
pub const MOST_PARTS: usize = 400;

/// The kinds of declaration drawn as boxes.
const DRAWN: [&str; 5] = ["value", "type", "effect", "trait", "instance"];

/// The definitions at the top of a script, each with the others it uses, from its tree and
/// its text.
///
/// A name is a use of a definition when it is that definition's name (or one of its
/// constructors', operations' or methods'), isn't another module's (`Ffi.call`), and isn't
/// bound in the part itself (as a parameter or a pattern of an equation, by a `let`, a
/// `where`, a lambda, a `case`'s alternative, a handler's clause or a binder of a type): a
/// name a part binds is its own wherever it is used in the part.
pub fn parts_of(tree: &SyntaxTree, source: &str) -> Vec<Part> {
    let nodes = declared(tree);
    // Who is called what: types (and effects and traits) by their names first, then by their
    // constructors' (a type named as another's constructor is still itself); values by
    // theirs first, then effects' operations and traits' methods by theirs.
    let mut values: HashMap<String, String> = HashMap::new();
    let mut types: HashMap<String, String> = HashMap::new();
    for (id, _) in &nodes {
        let (kind, name) = id.split_once(':').unwrap_or(("", id));
        match kind {
            // A type given a name as a value (`Pair = (Int, Int)`) is used where a type is.
            "value" if plain_name(name).starts_with(char::is_uppercase) => types.entry(plain_name(name).to_owned()).or_insert_with(|| id.clone()),
            "value" => values.entry(plain_name(name).to_owned()).or_insert_with(|| id.clone()),
            "type" | "effect" | "trait" => types.entry(plain_name(name).to_owned()).or_insert_with(|| id.clone()),
            _ => continue,
        };
    }
    // A module's own (`value:Inner.f`) by its name alone too, where that is no other's.
    for (id, _) in &nodes {
        if let Some(("value", name)) = id.split_once(':') {
            if let Some((_, short)) = plain_name(name).rsplit_once('.') {
                values.entry(short.to_owned()).or_insert_with(|| id.clone());
            }
        }
    }
    for (id, found) in &nodes {
        for member in found.iter().flat_map(|node| members(node)) {
            let table = if member.starts_with(|c: char| c.is_lowercase() || c == '_') { &mut values } else { &mut types };
            table.entry(member).or_insert_with(|| id.clone());
        }
    }
    nodes
        .iter()
        .map(|(id, found)| {
            let mut bound = HashSet::new();
            for node in found {
                binders(node, &mut bound);
            }
            let mut uses = Vec::new();
            let mut seen = HashSet::new();
            for node in found {
                for name in named(node) {
                    let used = match name.kind {
                        Kind::Lower if bound.contains(name.text) => None,
                        Kind::Lower => values.get(name.text),
                        Kind::Upper => types.get(name.text),
                        // `Shape.Circle`, `Log.log`: under a type of the script's (or another
                        // module's, `Ffi.call`, and none of its).
                        Kind::Qualified => name.text.split('.').next().and_then(|head| types.get(head)).or_else(|| values.get(name.text)),
                        Kind::Operator => values.get(&format!("({})", name.text)).or_else(|| types.get(&format!("({})", name.text))),
                    };
                    if let Some(used) = used.filter(|used| *used != id) {
                        if seen.insert(used.clone()) {
                            uses.push(used.clone());
                        }
                    }
                }
            }
            part(id, found, uses, source)
        })
        .collect()
}

/// The definitions at the top of a script, each with the others it uses, as Idyll read it for
/// its names (`mira::plugin::names`): a part uses each definition a name written in it means
/// (a constructor or a field of a type is a use of the type, an operation of an effect, a
/// method of a trait), and says its type. Worked out by name, as [`parts_of`] does, when the
/// names are of other text, or Idyll resolved none (a script that does not parse).
pub fn parts_typed(tree: &SyntaxTree, names: &NameMap, source: &str) -> Vec<Part> {
    // A script that does not parse has no names resolved at all.
    if !names.is_of(source) || !tree.is_of(source) || names.definitions.is_empty() {
        return parts_of(tree, source);
    }
    let nodes = declared(tree);
    let index: HashMap<&str, usize> = nodes.iter().enumerate().map(|(at, (id, _))| (id.as_str(), at)).collect();
    // Where each part is, by where it starts: parts at the top don't overlap.
    let mut places: Vec<((usize, usize), usize)> = nodes.iter().enumerate().flat_map(|(at, (_, found))| found.iter().map(move |node| (node.span, at))).collect();
    places.sort_unstable();
    let mut uses: Vec<Vec<String>> = vec![Vec::new(); nodes.len()];
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    for reference in &names.references {
        let Some(meant) = names.declaration_meant(reference) else { continue };
        let (start, end) = reference.span;
        let Some(&((_, until), user)) = places.get(places.partition_point(|((from, _), _)| *from <= start).wrapping_sub(1)) else { continue };
        if end > until {
            continue;
        }
        // A member of a declaration (`type:Shape/Circle`, `effect:Log/log`) is a use of the
        // declaration, when it isn't a part of its own.
        let used = index.get(meant).or_else(|| index.get(meant.rsplit_once('/')?.0));
        if let Some(&used) = used.filter(|used| **used != user) {
            if seen.insert((user, used)) {
                uses[user].push(nodes[used].0.clone());
            }
        }
    }
    nodes
        .iter()
        .zip(uses)
        .map(|((id, found), uses)| {
            let mut part = part(id, found, uses, source);
            // A value's type: a type's would only say it is one (`Type`).
            if part.kind == "value" {
                part.ty = names.declaration(id).and_then(|definition| definition.ty.as_deref()).map(plain_type);
            }
            part
        })
        .collect()
}

/// Every node of each declaration at the top (its signature and its equations), by its id,
/// in the order they are written; up to [`MOST_PARTS`] of them.
fn declared(tree: &SyntaxTree) -> Vec<(String, Vec<&Node>)> {
    let mut nodes: Vec<(String, Vec<&Node>)> = Vec::new();
    let mut known: HashMap<&str, usize> = HashMap::new();
    let mut stack = vec![&tree.tree];
    while let Some(node) = stack.pop() {
        match &node.id {
            Some(id) => {
                let Some((kind, _)) = id.split_once(':') else { continue };
                if !DRAWN.contains(&kind) {
                    continue;
                }
                match known.get(id.as_str()) {
                    Some(&at) => nodes[at].1.push(node),
                    None if nodes.len() < MOST_PARTS => {
                        known.insert(id, nodes.len());
                        nodes.push((id.clone(), vec![node]));
                    }
                    None => {}
                }
            }
            None => stack.extend(node.children.iter().rev()),
        }
    }
    nodes
}

/// A part, from its id, its nodes and what it uses.
fn part(id: &str, found: &[&Node], uses: Vec<String>, source: &str) -> Part {
    let (kind, name) = id.split_once(':').unwrap_or(("", id));
    let text_of = |node: &Node| source.get(node.span.0..node.span.1).unwrap_or_default().to_owned();
    // Shown as its definition, its equations together (where it has a signature as well).
    let equations: Vec<&&Node> = found.iter().filter(|node| node.role.as_deref() != Some("signature")).collect();
    let text = match (equations.first(), equations.last()) {
        (Some(first), Some(last)) => source.get(first.span.0..last.span.1.max(first.span.0)).unwrap_or_default().to_owned(),
        _ => found.first().map(|node| text_of(node)).unwrap_or_default(),
    };
    let signature = found.iter().find(|node| node.role.as_deref() == Some("signature")).map(|node| text_of(node));
    // Its first line past its attributes (`@pub`).
    let first_line = text.lines().map(str::trim).find(|line| !line.starts_with('@')).or_else(|| text.lines().next()).unwrap_or_default();
    let first_line = cut_short(first_line.trim(), MOST_LINE_CHARS);
    Part { id: id.to_owned(), name: plain_name(name).to_owned(), kind: kind.to_owned(), uses, first_line, text, signature, ty: None }
}

/// The names of what a declaration has under it with ids of their own (`type:Shape/Circle`,
/// `effect:Log/log`, `trait:Show/show`): its constructors, operations and methods. A record's
/// fields are not among them: a field's name is no use of its record.
fn members(node: &Node) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack: Vec<&Node> = node.children.iter().collect();
    while let Some(node) = stack.pop() {
        if let Some(id) = &node.id {
            if node.kind != "FieldDecl" {
                if let Some((_, name)) = id.rsplit_once('/') {
                    found.push(plain_name(name).to_owned());
                }
            }
        }
        stack.extend(node.children.iter());
    }
    found
}

/// How a name is written.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// `area`: a value's, a parameter's, an operation's or a method's.
    Lower,
    /// `Shape`, `Circle`: a type's, or a constructor's.
    Upper,
    /// `Shape.Circle`, `Ffi.call`: under a type, or another module's.
    Qualified,
    /// `<+>`, `::`, `` `div` ``: an operator, written without its parentheses or backticks.
    Operator,
}

/// A name written in a declaration.
struct Named<'a> {
    text: &'a str,
    kind: Kind,
}

/// The names written under a node, in order: but not an attribute's, a field's (`p.x`,
/// `{ p | x = 1 }`, `P { x = a }`, `record P = { x : Int }`), or the name a declaration
/// gives what it declares.
fn named(node: &Node) -> Vec<Named<'_>> {
    let mut found = Vec::new();
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        match node.kind.as_str() {
            "AttrLine" | "OpAttr" | "UseDecl" | "FixityDecl" => continue,
            // A field's name, then perhaps its value (whose names are uses).
            "FieldDecl" | "EqField" | "FieldVal" | "DotA" => {
                let name = node.children.iter().position(|child| matches!(child.kind.as_str(), "LowerIdent" | "Name"));
                stack.extend(node.children.iter().enumerate().rev().filter(|(at, _)| Some(*at) != name).map(|(_, child)| child));
                continue;
            }
            "BracedItem" if node.children.iter().any(|child| child.kind == "FieldValue") => {
                stack.extend(node.children.iter().rev().filter(|child| child.kind == "FieldValue"));
                continue;
            }
            _ => {}
        }
        if let (Some(text), false) = (node.text.as_deref(), node.trivia) {
            let kind = match node.kind.as_str() {
                "LowerIdent" => Some(Kind::Lower),
                "UpperIdent" => Some(Kind::Upper),
                "QualUpper" | "QualLower" => Some(Kind::Qualified),
                "OpIdent" | "ConOpIdent" => Some(Kind::Operator),
                "BacktickIdent" => Some(Kind::Lower),
                _ => None,
            };
            if let Some(kind) = kind {
                found.push(Named { text: text.trim_matches('`'), kind });
            }
        }
        stack.extend(node.children.iter().rev());
    }
    found
}

/// Adds to `bound` the lower-case names bound under a node: the parameters and patterns of
/// each equation (and the names a `let` or a `where` defines), a lambda's binders, a `case`'s
/// patterns, a handler's clauses' parameters, and the names a type binds (`(x : Int) -> …`,
/// `{a : Type} -> …`).
fn binders<'a>(node: &'a Node, bound: &mut HashSet<&'a str>) {
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        stack.extend(node.children.iter());
        let mut bind = |under: &'a Node| lower_names(under, bound);
        match node.kind.as_str() {
            "Line" if line_declares(node).is_some_and(|(_, role)| role == "definition") || node.children.iter().any(|child| matches!(child.kind.as_str(), "Plain" | "Guards")) => {
                if let Some(lhs) = node.children.iter().find(|child| !child.trivia) {
                    // Its left-hand side: but not a signature's type written in it
                    // (`one : Int = 1`), whose names are uses.
                    for part in lhs.children.iter().filter(|child| child.kind != "Annot") {
                        bind(part);
                    }
                }
            }
            "Lam" => {
                for binder in node.children.iter().take_while(|child| child.kind != "RArrow") {
                    bind(binder);
                }
            }
            "Alt" => {
                if let Some(pattern) = node.children.iter().find(|child| !child.trivia) {
                    bind(pattern);
                }
            }
            "ClauseParam" => bind(node),
            // `(x : a) -> b`, `{a : Type} -> b`: what is before the arrow binds, when it is
            // binders.
            "Op" if node.children.iter().any(|child| matches!(child.kind.as_str(), "Arrow" | "Constraint")) => {
                let atoms = node.children.iter().filter(|child| child.kind == "Chain").flat_map(|chain| chain.children.iter()).flat_map(|app| app.children.iter());
                for atom in atoms.filter(|atom| matches!(atom.kind.as_str(), "Paren" | "Braced")) {
                    let annotated = atom.children.iter().flat_map(|child| std::iter::once(child).chain(child.children.iter())).filter(|op| op.kind == "Op" && op.children.iter().any(|child| child.kind == "Annot"));
                    for op in annotated {
                        for chain in op.children.iter().filter(|child| child.kind == "Chain") {
                            bind(chain);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Adds to `bound` the lower-case names written under a node.
fn lower_names<'a>(node: &'a Node, bound: &mut HashSet<&'a str>) {
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        if node.kind == "LowerIdent" {
            if let Some(text) = &node.text {
                bound.insert(text);
            }
        }
        stack.extend(node.children.iter());
    }
}

/// The most characters of a definition's first line its box shows.
const MOST_LINE_CHARS: usize = 27;

/// `text` cut short to `most` characters, with an ellipsis where it was cut.
fn cut_short(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// What a part's box says under its name: its type, as the checker worked it out or else as
/// its signature writes it, where it is known; or its first line.
fn box_line(part: &Part) -> String {
    let written = || part.signature.as_deref().and_then(|signature| signature.split_once(" : ").or_else(|| signature.split_once(':'))).map(|(_, ty)| ty.split_whitespace().collect::<Vec<_>>().join(" "));
    let ty = part.ty.clone().or_else(written);
    match ty {
        Some(ty) => cut_short(&format!(": {ty}"), MOST_LINE_CHARS),
        None => part.first_line.clone(),
    }
}

/// What is shown of a part chosen: its signature where it has one (or its type as the checker
/// worked it out, where that is known), then its text, up to [`MOST_LINES`] lines.
fn read_out(part: &Part) -> String {
    let typed = match (&part.signature, &part.ty) {
        (None, Some(ty)) => Some(format!("{} : {ty}", part.name)),
        _ => None,
    };
    let said = part.signature.as_deref().or(typed.as_deref());
    let mut text: Vec<&str> = said.into_iter().flat_map(str::lines).chain(part.text.lines()).collect();
    if text.len() > MOST_LINES {
        text.truncate(MOST_LINES);
        text.push("…");
    }
    text.join("\n")
}

/// A name as written, without the `#n` that tells apart two of the same name.
fn plain_name(name: &str) -> &str {
    name.split('#').next().unwrap_or(name)
}

/// A script's definitions shown as boxes and wires: an Armature app, as the signal graph is.
pub struct ScriptGraph {
    /// What is shown: the script (by its path, say), its name, and its parts.
    key: String,
    name: String,
    parts: Vec<Part>,
    /// Why there is nothing to show, when there isn't.
    problem: Option<String>,
    /// Where boxes have been dragged to, relative to the panel; the rest are laid out.
    placed: HashMap<String, Point>,
    origin: Point,
    held: Held,
    pointer: Point,
    pressed: Point,
    moved: bool,
    chosen: Option<String>,
}

impl Default for ScriptGraph {
    fn default() -> Self {
        Self {
            key: String::new(),
            name: String::new(),
            parts: Vec::new(),
            problem: None,
            placed: HashMap::new(),
            origin: Point::new(14.0, 14.0),
            held: Held::Nothing,
            pointer: Point::new(0.0, 0.0),
            pressed: Point::new(0.0, 0.0),
            moved: false,
            chosen: None,
        }
    }
}

impl ScriptGraph {
    /// Shows the script known as `key` (its path, say), called `name`, as it is in `tree`
    /// and `source`. A script shown again keeps where its boxes were put, and which was
    /// chosen, by their ids.
    pub fn show(&mut self, key: &str, name: &str, tree: &SyntaxTree, source: &str) {
        let problem = tree.errors.first().map(|error| format!("{} has a mistake at byte {}: {}", name, error.span.0, error.message));
        self.show_parts(key, name, parts_of(tree, source), problem);
    }

    /// As [`show`](Self::show), with the parts worked out already (beside the app, say).
    pub fn show_parts(&mut self, key: &str, name: &str, parts: Vec<Part>, problem: Option<String>) {
        if key != self.key {
            self.placed.clear();
            self.chosen = None;
        }
        (self.key, self.name, self.parts, self.problem) = (key.to_owned(), name.to_owned(), parts, problem);
        if self.chosen.as_ref().is_some_and(|chosen| !self.parts.iter().any(|part| part.id == *chosen)) {
            self.chosen = None;
        }
    }

    /// Says why no script is shown. What was put where is let go: what comes next starts
    /// afresh.
    pub fn show_problem(&mut self, key: &str, name: &str, problem: String) {
        (self.key, self.name) = (key.to_owned(), name.to_owned());
        self.parts.clear();
        self.placed.clear();
        self.chosen = None;
        self.problem = Some(problem);
    }

    /// The parts shown.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The part chosen, if one is.
    pub fn chosen(&self) -> Option<&Part> {
        self.chosen.as_ref().and_then(|chosen| self.parts.iter().find(|part| part.id == *chosen))
    }

    /// A part renamed in the script shown (`key`), from the id `was` to `now`: it keeps where
    /// it was put, and stays chosen if it was, once the script is read again; and its box
    /// says its new name until then.
    pub fn rename_part(&mut self, key: &str, was: &str, now: &str) {
        if key != self.key || was == now {
            return;
        }
        if let Some(at) = self.placed.remove(was) {
            self.placed.insert(now.to_owned(), at);
        }
        if self.chosen.as_deref() == Some(was) {
            self.chosen = Some(now.to_owned());
        }
        if let Some(part) = self.parts.iter_mut().find(|part| part.id == was) {
            part.id = now.to_owned();
            part.name = mira::plugin::edit::name_of(now).to_owned();
        }
        for part in &mut self.parts {
            for used in &mut part.uses {
                if used == was {
                    *used = now.to_owned();
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
enum Held {
    #[default]
    Nothing,
    Part { id: String, grip: Point },
    Panel { grip: Point },
}

#[derive(Clone, Debug)]
pub enum Message {
    Pointer(Point),
    Hold(HeldAt),
    Release,
}

/// What a press landed on.
#[derive(Clone, Debug)]
pub enum HeldAt {
    Part { id: String, grip: Point },
    Panel { grip: Point },
}

impl App for ScriptGraph {
    type Message = Message;

    fn update(&mut self, message: Message) {
        match message {
            Message::Pointer(at) => {
                self.pointer = at;
                match &self.held {
                    Held::Part { id, grip } => {
                        self.moved |= (at.x - self.pressed.x).abs() > 3.0 || (at.y - self.pressed.y).abs() > 3.0;
                        if self.moved {
                            let at = Point::new(at.x - grip.x - self.origin.x, at.y - grip.y - self.origin.y);
                            self.placed.insert(id.clone(), Point::new(at.x.max(0.0), at.y.max(0.0)));
                        }
                    }
                    // No higher than the top of the area it is in, where its title would be lost.
                    Held::Panel { grip } => self.origin = Point::new(at.x - grip.x, (at.y - grip.y).max(0.0)),
                    Held::Nothing => {}
                }
            }
            Message::Hold(at) => {
                self.pressed = self.pointer;
                self.moved = false;
                self.held = match at {
                    HeldAt::Part { id, grip } => Held::Part { id, grip },
                    HeldAt::Panel { grip } => Held::Panel { grip },
                };
            }
            Message::Release => {
                // A box let go where it was picked up was clicked: it is chosen, or no longer.
                if let Held::Part { id, .. } = std::mem::take(&mut self.held) {
                    if !self.moved {
                        self.chosen = if self.chosen.as_deref() == Some(id.as_str()) { None } else { Some(id) };
                    }
                }
            }
        }
    }

    fn view(&self) -> Element<Message> {
        Element::new(Board {
            plan: Plan::of(&self.parts, &self.placed, self.origin),
            parts: self.parts.clone(),
            chosen: self.chosen.clone(),
            problem: self.problem.clone(),
            name: self.name.clone(),
            names: Vec::new(),
            lines: Vec::new(),
            title: None,
            shown: None,
        })
    }
}

const BOX: Size = Size { w: 210.0, h: 46.0 };
const COLUMN: f32 = 250.0;
const ROW: f32 = 58.0;
const PAD: f32 = 14.0;
const TITLE: f32 = 30.0;

/// Where each box and the panel are, in the widget's own coordinates: worked out once from
/// the panel's state, and used alike to draw and to tell what the pointer is on.
#[derive(Clone, Debug, Default)]
struct Plan {
    panel: Rect,
    boxes: Vec<Rect>,
}

impl Plan {
    fn of(parts: &[Part], placed: &HashMap<String, Point>, origin: Point) -> Self {
        let columns = columns_of(parts);
        let mut filled: HashMap<usize, usize> = HashMap::new();
        let (mut right, mut bottom) = (0.0f32, 0.0f32);
        let mut boxes = Vec::with_capacity(parts.len());
        for (part, column) in parts.iter().zip(columns) {
            let row = filled.entry(column).or_insert(0);
            let laid = Point::new(column as f32 * COLUMN, *row as f32 * ROW);
            *row += 1;
            let at = placed.get(&part.id).copied().unwrap_or(laid);
            right = right.max(at.x + BOX.w);
            bottom = bottom.max(at.y + BOX.h);
            boxes.push(Rect::new(origin.x + PAD + at.x, origin.y + TITLE + PAD + at.y, BOX.w, BOX.h));
        }
        let panel = Rect::new(origin.x, origin.y, (right + PAD * 2.0).max(360.0), bottom + TITLE + PAD * 2.0);
        Self { panel, boxes }
    }

    fn output(&self, at: usize) -> Point {
        let b = self.boxes[at];
        Point::new(b.x + b.w, b.y + b.h * 0.5)
    }

    fn input(&self, at: usize) -> Point {
        let b = self.boxes[at];
        Point::new(b.x, b.y + b.h * 0.5)
    }

    /// The box under a point, the topmost (last drawn) first.
    fn under(&self, point: Point) -> Option<usize> {
        self.boxes.iter().rposition(|b| point.x >= b.x && point.x <= b.x + b.w && point.y >= b.y && point.y <= b.y + b.h)
    }
}

/// Each part's column: one past the furthest of those it uses (what is used on the left, what
/// uses it to the right), however long the chain. Round a circle (parts that use each other)
/// it stops where the circle closes.
fn columns_of(parts: &[Part]) -> Vec<usize> {
    let index: HashMap<&str, usize> = parts.iter().enumerate().map(|(at, part)| (part.id.as_str(), at)).collect();
    let uses: Vec<Vec<usize>> = parts.iter().map(|part| part.uses.iter().filter_map(|used| index.get(used.as_str()).copied()).collect()).collect();
    // 0 not looked at, 1 being looked at, 2 done.
    let mut state = vec![0u8; parts.len()];
    let mut columns = vec![0usize; parts.len()];
    for root in 0..parts.len() {
        if state[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        state[root] = 1;
        while let Some((at, next)) = stack.last_mut() {
            let at = *at;
            match uses[at].get(*next) {
                Some(&used) => {
                    *next += 1;
                    if state[used] == 0 {
                        state[used] = 1;
                        stack.push((used, 0));
                    }
                }
                None => {
                    columns[at] = uses[at].iter().filter(|&&used| state[used] == 2).map(|&used| columns[used] + 1).max().unwrap_or(0);
                    state[at] = 2;
                    stack.pop();
                }
            }
        }
    }
    columns
}

const CHOSEN: Color = Color::hex(0xffc857);
const WIRE: Color = Color::hex(0x6b7280);
const VALUE: Color = Color::hex(0x7aa2f7);
const KIND: Color = Color::hex(0xbb9af7);
const WARN: Color = Color::hex(0xff6b6b);

struct Board {
    plan: Plan,
    parts: Vec<Part>,
    chosen: Option<String>,
    problem: Option<String>,
    name: String,
    names: Vec<TextLayout>,
    lines: Vec<TextLayout>,
    title: Option<TextLayout>,
    /// The chosen definition's text.
    shown: Option<TextLayout>,
}

impl Board {
    fn index(&self, id: &str) -> Option<usize> {
        self.parts.iter().position(|part| part.id == id)
    }

    fn wire(scene: &mut armature::Scene, from: Point, to: Point, colour: Color, thickness: f32) {
        let reach = ((to.x - from.x).abs() * 0.5).clamp(24.0, 90.0);
        let (c1, c2) = (Point::new(from.x + reach, from.y), Point::new(to.x - reach, to.y));
        let points: Vec<Point> = (0..=24)
            .map(|step| {
                let t = step as f32 / 24.0;
                let u = 1.0 - t;
                let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                Point::new(
                    a * from.x + b * c1.x + c * c2.x + d * to.x,
                    a * from.y + b * c1.y + c * c2.y + d * to.y,
                )
            })
            .collect();
        scene.polyline(&points, thickness, colour);
    }

    fn paint(&self, cx: &mut DrawCx) {
        let Some(title) = &self.title else { return };
        let panel = self.plan.panel;
        let shown_height = self.shown.as_ref().map_or(0.0, |shown| shown.size().h + PAD * 2.0);
        let whole = Rect::new(panel.x, panel.y, panel.w.max(title.size().w + PAD * 2.0), panel.h + shown_height);
        cx.scene.fill(whole, 12.0, Color::hex(0x101216).with_alpha(0.92), Some((1.0, Color::WHITE.with_alpha(0.14))));
        cx.scene.text(title, Point::new(panel.x + PAD, panel.y + 9.0), Color::WHITE.with_alpha(0.6));
        let chosen = self.chosen.as_deref().and_then(|chosen| self.index(chosen));
        // Wires first, so that boxes sit on top of them: from what is used to what uses it.
        for (at, part) in self.parts.iter().enumerate() {
            for used in &part.uses {
                let Some(from) = self.index(used) else { continue };
                let lit = chosen.is_some_and(|chosen| chosen == at || chosen == from);
                let (colour, thickness) = if lit { (CHOSEN, 2.5) } else { (WIRE.with_alpha(0.7), 1.5) };
                Self::wire(cx.scene, self.plan.output(from), self.plan.input(at), colour, thickness);
            }
        }
        for (at, part) in self.parts.iter().enumerate() {
            let b = self.plan.boxes[at];
            let edge = if chosen == Some(at) { (2.0, CHOSEN) } else { (1.0, Color::WHITE.with_alpha(0.18)) };
            cx.scene.fill(b, 8.0, Color::hex(0x1b1e24), Some(edge));
            let accent = if part.kind == "value" { VALUE } else { KIND };
            cx.scene.fill(Rect::new(b.x, b.y + 8.0, 3.0, b.h - 16.0), 1.5, accent, None);
            if let Some(name) = self.names.get(at) {
                cx.scene.text(name, Point::new(b.x + 10.0, b.y + 6.0), Color::WHITE.with_alpha(0.92));
            }
            if let Some(line) = self.lines.get(at) {
                cx.scene.text(line, Point::new(b.x + 10.0, b.y + b.h * 0.5 + 2.0), Color::WHITE.with_alpha(0.5));
            }
        }
        if let Some(shown) = &self.shown {
            let colour = if self.parts.is_empty() { WARN } else { Color::WHITE.with_alpha(0.8) };
            cx.scene.text(shown, Point::new(panel.x + PAD, panel.y + panel.h + PAD * 0.5), colour);
        }
    }

    fn heard(&mut self, cx: &mut EventCx<Message>, event: &Event) -> Status {
        match event {
            Event::PointerMoved { pos } => {
                cx.emit(Message::Pointer(*pos));
                Status::Ignored
            }
            Event::PointerPressed { pos, button: PointerButton::Primary } => {
                let panel = self.plan.panel;
                let on_panel = pos.x >= panel.x && pos.x <= panel.x + panel.w && pos.y >= panel.y && pos.y <= panel.y + panel.h;
                if !on_panel {
                    return Status::Ignored;
                }
                cx.emit(Message::Pointer(*pos));
                match self.plan.under(*pos) {
                    Some(at) => {
                        let b = self.plan.boxes[at];
                        cx.emit(Message::Hold(HeldAt::Part { id: self.parts[at].id.clone(), grip: Point::new(pos.x - b.x, pos.y - b.y) }));
                    }
                    None => cx.emit(Message::Hold(HeldAt::Panel { grip: Point::new(pos.x - panel.x, pos.y - panel.y) })),
                }
                Status::Captured
            }
            Event::PointerReleased { button: PointerButton::Primary, .. } => {
                cx.emit(Message::Release);
                Status::Ignored
            }
            _ => Status::Ignored,
        }
    }
}

impl Widget<Message> for Board {
    fn layout(&mut self, cx: &mut Cx, limits: Limits) -> Size {
        let name = TextStyle { size: 12.5, weight: 600, family: FontFamily::Sans, line_height: 1.3, letter_spacing: 0.0 };
        let line = TextStyle { size: 11.0, weight: 500, family: FontFamily::Mono, ..name };
        self.names = self.parts.iter().map(|part| cx.text().layout(&part.name, &name, Some(BOX.w - 18.0))).collect();
        self.lines = self.parts.iter().map(|part| cx.text().layout(&box_line(part), &line, None)).collect();
        let heading = TextStyle { size: 12.0, weight: 700, ..name };
        let said = match self.name.as_str() {
            "" => "Script      no script is shown".to_owned(),
            name => format!("{name}      {} definitions  ·  drag a box to move it  ·  click one to read it", self.parts.len()),
        };
        self.title = Some(cx.text().layout(&said, &heading, None));
        let chosen = self.chosen.as_deref().and_then(|chosen| self.parts.iter().find(|part| part.id == chosen));
        let shown = match (chosen, &self.problem) {
            (Some(part), _) => {
                Some(read_out(part))
            }
            (None, Some(problem)) => Some(problem.clone()),
            (None, None) => None,
        };
        self.shown = shown.map(|shown| cx.text().layout(&shown, &line, Some(self.plan.panel.w - PAD * 2.0)));
        // The widget is the whole area it is given; only the panel is drawn.
        limits.max
    }

    fn draw(&self, cx: &mut DrawCx) {
        let within = cx.bounds();
        cx.scene.push_clip(within);
        cx.scene.push_offset(Point::new(within.x, within.y));
        self.paint(cx);
        cx.scene.pop_offset();
        cx.scene.pop_clip();
    }

    fn event(&mut self, cx: &mut EventCx<Message>, event: &Event) -> Status {
        let within = cx.bounds();
        // A press outside the area the panel is drawn in is another's (the buttons above it),
        // however far the panel reaches.
        if let Event::PointerPressed { pos, .. } = event {
            if pos.x < within.x || pos.y < within.y || pos.x > within.x + within.w || pos.y > within.y + within.h {
                return Status::Ignored;
            }
        }
        let near = |pos: &Point| Point::new(pos.x - within.x, pos.y - within.y);
        let event = match event {
            Event::PointerMoved { pos } => Event::PointerMoved { pos: near(pos) },
            Event::PointerPressed { pos, button } => Event::PointerPressed { pos: near(pos), button: *button },
            Event::PointerReleased { pos, button } => Event::PointerReleased { pos: near(pos), button: *button },
            other => other.clone(),
        };
        self.heard(cx, &event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The script `Shapes.idl` (`data Shape = Circle Float | Square Float`, `area` using
    /// `Shape`, and `main` using `area` and `Circle`), as `idyll tree` reads it.
    const SHAPES: &str = "use Shape.*\n\ndata Shape = Circle Float | Square Float\n\narea : Shape -> Float\narea s = 1.0\n\nmain : () -> Float\nmain () = area (Circle 2.0)\n";

    fn shapes() -> (SyntaxTree, String) {
        let tree = SyntaxTree::from_tree_text("Shapes.idl", include_str!("script_graph/shapes.tree")).unwrap();
        assert!(tree.is_of(SHAPES));
        (tree, SHAPES.to_owned())
    }

    /// Each definition is a part, using the others it names: a type by its name or its
    /// constructors', a value by its name; not itself, and each once. A `use` is no part.
    #[test]
    fn a_script_is_parts_and_what_each_uses() {
        let (tree, source) = shapes();
        let parts = parts_of(&tree, &source);
        let named: Vec<(&str, &str)> = parts.iter().map(|part| (part.name.as_str(), part.kind.as_str())).collect();
        assert_eq!(named, [("Shape", "type"), ("area", "value"), ("main", "value")]);
        assert!(parts[0].uses.is_empty(), "{:?}", parts[0].uses);
        assert_eq!(parts[1].uses, ["type:Shape"]);
        assert_eq!(parts[2].uses, ["value:area", "type:Shape"], "its constructor `Circle` is Shape's");
        assert_eq!(parts[2].first_line, "main () = area (Circle 2.0)");
        assert_eq!(parts[2].signature.as_deref(), Some("main : () -> Float"));
        assert_eq!(box_line(&parts[1]), ": Shape -> Float", "its type, as its signature writes it");
        assert_eq!(box_line(&parts[0]), "data Shape = Circle Float |…", "no signature: its first line, cut short");
        assert_eq!(read_out(&parts[2]), "main : () -> Float\nmain () = area (Circle 2.0)");
        assert_eq!(cut_short("ñandú", 3), "ñan…");
    }

    /// What is used stands left of what uses it; a box dragged stays where it was put.
    #[test]
    fn boxes_are_laid_out_by_what_they_use() {
        let (tree, source) = shapes();
        let parts = parts_of(&tree, &source);
        let plan = Plan::of(&parts, &HashMap::new(), Point::new(0.0, 0.0));
        assert!(plan.boxes[0].x < plan.boxes[1].x && plan.boxes[1].x < plan.boxes[2].x, "{:?}", plan.boxes);
        let placed = HashMap::from([("value:main".to_owned(), Point::new(5.0, 300.0))]);
        let plan = Plan::of(&parts, &placed, Point::new(0.0, 0.0));
        assert_eq!((plan.boxes[2].x, plan.boxes[2].y), (PAD + 5.0, TITLE + PAD + 300.0));
        assert_eq!(plan.under(Point::new(plan.boxes[1].x + 1.0, plan.boxes[1].y + 1.0)), Some(1));
    }

    /// Clicking a box chooses it, and again lets it go; dragging moves it without choosing.
    #[test]
    fn a_box_is_chosen_by_a_click_and_moved_by_a_drag() {
        let (tree, source) = shapes();
        let mut graph = ScriptGraph::default();
        graph.show("Shapes.idl", "Shapes.idl", &tree, &source);
        let click = |graph: &mut ScriptGraph, id: &str, to: Point| {
            graph.update(Message::Pointer(Point::new(100.0, 100.0)));
            graph.update(Message::Hold(HeldAt::Part { id: id.into(), grip: Point::new(4.0, 4.0) }));
            graph.update(Message::Pointer(to));
            graph.update(Message::Release);
        };
        click(&mut graph, "value:area", Point::new(100.0, 100.0));
        assert_eq!(graph.chosen().map(|part| part.name.as_str()), Some("area"));
        click(&mut graph, "value:area", Point::new(100.0, 100.0));
        assert!(graph.chosen().is_none());
        click(&mut graph, "value:main", Point::new(300.0, 200.0));
        assert!(graph.chosen().is_none(), "moved, not chosen");
        assert!(graph.placed.contains_key("value:main"));
        // Shown again (the script saved), it keeps where its boxes were put.
        graph.show("Shapes.idl", "Shapes.idl", &tree, &source);
        assert!(graph.placed.contains_key("value:main"));
    }

    /// A script that couldn't be read starts the next afresh; and a script is known by its
    /// key, not its name, so two of one name keep their own places.
    #[test]
    fn a_script_that_failed_or_another_of_its_name_starts_afresh() {
        let (tree, source) = shapes();
        let mut graph = ScriptGraph::default();
        graph.show("a/Main.idl", "Main.idl", &tree, &source);
        graph.placed.insert("value:main".into(), Point::new(500.0, 500.0));
        graph.chosen = Some("value:main".into());
        graph.show_problem("b/Main.idl", "Main.idl", "Idyll didn't read it".into());
        graph.show("b/Main.idl", "Main.idl", &tree, &source);
        assert!(graph.placed.is_empty() && graph.chosen.is_none());
        graph.placed.insert("value:main".into(), Point::new(500.0, 500.0));
        graph.show("a/Main.idl", "Main.idl", &tree, &source);
        assert!(graph.placed.is_empty(), "another script of the same name");
    }

    /// What Idyll says of the names in `SHAPES`: `Shape` and its constructors, `area` and
    /// `main`, and the names that mean them.
    fn shapes_named() -> NameMap {
        use mira::plugin::names::{Definition, Meaning, Reference};
        let at = |text: &str, nth: usize| {
            let start = SHAPES.match_indices(text).nth(nth).unwrap_or_else(|| panic!("no {text} #{nth}")).0;
            (start, start + text.len())
        };
        let top = |name: &str, kind: &str, span, declaration: &str, ty: Option<&str>| Definition {
            name: name.into(),
            kind: kind.into(),
            span,
            declaration: Some(declaration.into()),
            ty: ty.map(Into::into),
            local: false,
        };
        NameMap {
            file: "src/Main.idl".into(),
            definitions: vec![
                top("Shape", "type", at("Shape", 1), "type:Shape", Some("Type")),
                top("Circle", "constructor", at("Circle", 0), "type:Shape/Circle", Some("(_ : [1] Float) -> Shape")),
                top("Square", "constructor", at("Square", 0), "type:Shape/Square", Some("(_ : [1] Float) -> Shape")),
                top("area", "value", at("area", 1), "value:area", Some("(_ : [0..1] Shape) -> Float")),
                Definition { name: "s".into(), kind: "parameter".into(), span: at(" s ", 0), declaration: None, ty: Some("Shape".into()), local: true },
                top("main", "value", at("main", 1), "value:main", Some("(_ : [1] ()) -> Float")),
            ],
            references: vec![
                Reference { span: at("Shape", 0), means: Meaning::Own(0) },
                Reference { span: at("Shape", 2), means: Meaning::Own(0) },
                Reference { span: at("Float", 2), means: Meaning::External { module: "Prelude".into(), name: "Float".into(), kind: "type".into(), ty: None } },
                Reference { span: at("area", 2), means: Meaning::Own(3) },
                Reference { span: at("Circle", 1), means: Meaning::Own(1) },
            ],
            errors: Vec::new(),
        }
    }

    /// Typed, a part uses what the names written in it mean (a constructor its type), not
    /// what is written alike; a `use` that names a type is no part's use; and a value's box
    /// says its type as the checker worked it out.
    #[test]
    fn a_script_typed_is_wired_by_what_its_names_mean() {
        let (tree, source) = shapes();
        let named = shapes_named();
        assert!(named.is_of(&source));
        let parts = parts_typed(&tree, &named, &source);
        let ids: Vec<&str> = parts.iter().map(|part| part.id.as_str()).collect();
        assert_eq!(ids, ["type:Shape", "value:area", "value:main"]);
        assert!(parts[0].uses.is_empty());
        assert_eq!(parts[1].uses, ["type:Shape"]);
        assert_eq!(parts[2].uses, ["value:area", "type:Shape"], "`Circle` means Shape's constructor");
        assert_eq!(parts[1].ty.as_deref(), Some("Shape -> Float"));
        assert_eq!(parts[0].ty, None, "a type's type says nothing");
        assert_eq!(box_line(&parts[1]), ": Shape -> Float");
        assert_eq!(box_line(&parts[2]), ": () -> Float");
        // Names of other text: worked out by name instead.
        let mut far = named.clone();
        far.references.push(mira::plugin::names::Reference { span: (source.len() + 5, source.len() + 6), means: mira::plugin::names::Meaning::Own(0) });
        assert_eq!(parts_typed(&tree, &far, &source), parts_of(&tree, &source));
        // A part with no signature says its type when chosen.
        let mut unsigned = parts[1].clone();
        unsigned.signature = None;
        assert!(read_out(&unsigned).starts_with("area : Shape -> Float\n"), "{}", read_out(&unsigned));
    }

    /// A part renamed keeps where it was put and stays chosen, under its new id, once the
    /// script is read again; what uses it is wired to it still; and a rename in another
    /// script changes nothing here.
    #[test]
    fn a_part_renamed_keeps_its_place_and_its_wires() {
        let (tree, source) = shapes();
        let mut graph = ScriptGraph::default();
        graph.show("Shapes.idl", "Shapes.idl", &tree, &source);
        graph.placed.insert("value:area".into(), Point::new(40.0, 50.0));
        graph.chosen = Some("value:area".into());
        graph.rename_part("Other.idl", "value:area", "value:size");
        assert!(graph.placed.contains_key("value:area"), "another script's rename");
        graph.rename_part("Shapes.idl", "value:area", "value:size");
        assert_eq!(graph.placed.get("value:size"), Some(&Point::new(40.0, 50.0)));
        assert!(!graph.placed.contains_key("value:area"));
        assert_eq!(graph.chosen().map(|part| part.name.as_str()), Some("size"));
        assert_eq!(graph.parts()[2].uses, ["value:size", "type:Shape"]);
        // Read again with the new name: still where it was, and chosen.
        let renamed = source.replace("area", "size");
        let mut tree = tree.clone();
        let mut stack = vec![&mut tree.tree];
        while let Some(node) = stack.pop() {
            if node.id.as_deref() == Some("value:area") {
                node.id = Some("value:size".into());
            }
            if let Some(text) = &mut node.text {
                *text = text.replace("area", "size");
            }
            stack.extend(node.children.iter_mut());
        }
        // ("size" is as long as "area": the spans still hold.)
        assert!(tree.is_of(&renamed));
        graph.show("Shapes.idl", "Shapes.idl", &tree, &renamed);
        assert_eq!(graph.chosen().map(|part| part.id.as_str()), Some("value:size"));
        assert!(graph.placed.contains_key("value:size"));
    }

    /// Whether there is an Idyll to run; told, and failed, if one is required and isn't.
    fn have_idyll() -> bool {
        if std::process::Command::new(mira::plugin::scripts::idyll()).arg("--version").output().is_ok() {
            return true;
        }
        assert!(std::env::var("MIRA_REQUIRE_IDYLL").as_deref() != Ok("1"), "Idyll is required but could not be run");
        eprintln!("skipped: no Idyll here");
        false
    }

    /// The tree the parts above are worked out from is the one the real Idyll reads.
    #[test]
    fn the_shapes_tree_is_what_idyll_reads() {
        if !have_idyll() {
            return;
        }
        let (tree, source) = shapes();
        let read = mira::plugin::syntax::read_text("Shapes.idl", &source).unwrap();
        assert_eq!(read.tree, tree.tree, "run `idyll tree` on SHAPES into script_graph/shapes.tree again");
    }

    /// The parts of a script written here, read by the real Idyll.
    fn parts_written(text: &str) -> Vec<Part> {
        let tree = mira::plugin::syntax::read_text("Written.idl", text).unwrap();
        assert!(tree.errors.is_empty(), "{:?}", tree.errors);
        parts_of(&tree, text)
    }

    fn uses<'a>(parts: &'a [Part], name: &str) -> &'a [String] {
        &parts.iter().find(|part| part.name == name).unwrap_or_else(|| panic!("no {name}")).uses
    }

    /// The Idyll mira has (its bindings, and a script written as games write them), read by
    /// the real Idyll, is parts that use one another, each part's uses being parts of the
    /// same script.
    #[test]
    fn the_scripts_mira_has_are_parts_that_use_one_another() {
        if !have_idyll() {
            return;
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bindings = std::fs::read_to_string(root.join("bindings/idyll/src/Lib.idl")).unwrap();
        let game = concat!(
            "use Mira as M\n\n",
            "-- How far the light has gone.\n",
            "data Light = Light Float\n\n",
            "step : Light -> Float -> Light\n",
            "step (Light.Light at) dt = Light.Light (at + dt)\n\n",
            "@export\n",
            "mira_plugin_load : (api : Int) -> (app : Int) -> Int32 ! Process\n",
            "mira_plugin_load api app = M.load api app (\\p -> shine (step (Light.Light 0.0) 1.0))\n\n",
            "shine : Light -> ()\n",
            "shine (Light.Light at) = ()\n",
        );
        for (script, source) in [("bindings/idyll/src/Lib.idl", bindings.as_str()), ("Lights.idl", game)] {
            let tree = mira::plugin::syntax::read_text(script, source).unwrap();
            assert!(tree.errors.is_empty(), "{script}: {:?}", tree.errors);
            let parts = parts_of(&tree, source);
            assert!(parts.len() > 3, "{script}: {}", parts.len());
            let ids: HashSet<&str> = parts.iter().map(|part| part.id.as_str()).collect();
            assert!(parts.iter().all(|part| part.uses.iter().all(|used| ids.contains(used.as_str()))), "{script}");
            assert!(parts.iter().any(|part| !part.uses.is_empty()), "{script}: nothing uses anything");
        }
        let parts = parts_written(game);
        assert_eq!(uses(&parts, "step"), ["type:Light"]);
        assert_eq!(uses(&parts, "mira_plugin_load"), ["value:shine", "value:step", "type:Light"], "`M.load` is another module's");
    }

    /// A name a part binds itself (a parameter, a pattern, a `let`'s, a `where`'s, a
    /// lambda's, a `case`'s, a handler clause's or a type's binder) is its own, not a use of
    /// a definition of that name; nor is another module's (`Other.area`), or a field's.
    #[test]
    fn names_a_part_binds_and_other_modules_are_not_uses() {
        if !have_idyll() {
            return;
        }
        let parts = parts_written(concat!(
            "record Point = { x : Float, y : Float }\n\n",
            "area : Float -> Float\n",
            "area r = r * r\n\n",
            "drag : Float -> Float\n",
            "drag x = x\n\n",
            "x : Float\n",
            "x = 1.0\n\n",
            "f : Float -> Float\n",
            "f area = area + 1.0\n\n",
            "g : Float -> Float\n",
            "g x =\n  let drag = x * 2.0\n      h = \\area -> area + drag\n  in case x of\n    area -> h area\n\n",
            "w : Float -> Float\n",
            "w r = drag2 r\n  where\n    drag2 area = area\n\n",
            "k : (area : Float) -> Float\n",
            "k a = Other.area a\n\n",
            "p : Point -> Float\n",
            "p q = q.x + (Point { x = 1.0, y = 2.0 }).y\n\n",
            "main : () -> Float\n",
            "main () = f (area x)\n",
        ));
        for own in ["f", "g", "w", "k"] {
            assert!(uses(&parts, own).is_empty(), "{own}: {:?}", uses(&parts, own));
        }
        assert_eq!(uses(&parts, "p"), ["type:Point"], "a field is no use of the value `x`");
        assert_eq!(uses(&parts, "main"), ["value:f", "value:area", "value:x"]);
    }

    /// The parts of a script written here, read by the real Idyll for its names, laid out in
    /// a folder of the test's own.
    fn parts_typed_written(name: &str, text: &str) -> Vec<Part> {
        let tree = mira::plugin::syntax::read_text("Written.idl", text).unwrap();
        let out = std::env::temp_dir().join(format!("mira-graph-names-{}", std::process::id()));
        let named = mira::plugin::names::names_of_text(name, text, &out).unwrap();
        assert!(named.errors.is_empty(), "{:?}", named.errors);
        parts_typed(&tree, &named, text)
    }

    /// Read by the real Idyll for what its names mean, a script is wired as its names say:
    /// a parameter, a `let`, a lambda's or a `case`'s of a definition's name is no use of it,
    /// nor is another module's; a field is its record's; and each value is typed.
    #[test]
    fn the_real_idyll_wires_a_script_by_what_its_names_mean() {
        if !have_idyll() {
            return;
        }
        let parts = parts_typed_written(
            "bound",
            concat!(
                "record Point = { x : Float, y : Float }\n\n",
                "area : Float -> Float\n",
                "area r = r * r\n\n",
                "drag : Float -> Float\n",
                "drag x = x\n\n",
                "x : Float\n",
                "x = 1.0\n\n",
                "f : Float -> Float\n",
                "f area = area + 1.0\n\n",
                "g : Float -> Float\n",
                "g x =\n  let drag = x * 2.0 in\n  let h = \\area -> area + drag in\n  case x of\n    area -> h area\n\n",
                "p : Point -> Float\n",
                "p q = q.x + (Point { x = 1.0, y = 2.0 }).y\n\n",
                "go : () -> Float\n",
                "go () = f (area x)\n",
            ),
        );
        for own in ["f", "g"] {
            assert!(uses(&parts, own).is_empty(), "{own}: {:?}", uses(&parts, own));
        }
        assert_eq!(uses(&parts, "p"), ["type:Point"], "a field is its record's, no use of the value `x`");
        assert_eq!(uses(&parts, "go"), ["value:f", "value:area", "value:x"]);
        let area = parts.iter().find(|part| part.name == "area").unwrap();
        assert_eq!(area.ty.as_deref(), Some("Float -> Float"));
        assert!(parts.iter().filter(|part| part.kind == "value").all(|part| part.ty.is_some()), "{parts:?}");
    }

    /// Every script mira's examples have, typed by the real Idyll with mira's bindings: wired
    /// among its own parts, as by name where the two agree on what a name is.
    #[test]
    fn the_example_scripts_are_typed_and_wired() {
        if !have_idyll() {
            return;
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let out = std::env::temp_dir().join(format!("mira-graph-examples-{}", std::process::id()));
        for script in ["examples/nine_greens/Greens.idl", "examples/sound/Sound.idl"] {
            let source = std::fs::read_to_string(root.join(script)).unwrap();
            let tree = mira::plugin::syntax::read_text(script, &source).unwrap();
            let name = std::path::Path::new(script).file_stem().unwrap().to_str().unwrap().to_lowercase();
            let named = mira::plugin::names::names_of_text(&name, &source, &out).unwrap();
            let parts = parts_typed(&tree, &named, &source);
            let ids: HashSet<&str> = parts.iter().map(|part| part.id.as_str()).collect();
            assert!(parts.iter().all(|part| part.uses.iter().all(|used| ids.contains(used.as_str()))), "{script}");
            assert!(parts.iter().any(|part| !part.uses.is_empty()), "{script}: nothing uses anything");
            assert!(parts.iter().any(|part| part.ty.is_some()), "{script}: nothing typed");
        }
        let _ = std::fs::remove_dir_all(&out);
    }

    /// A type is used by its name, in a signature too, and by its constructors', bare or
    /// under it (`Shape.Circle`); an effect by its operations, a trait by its methods; and
    /// an operator by its definition. A type named as another's constructor is itself.
    #[test]
    fn types_effects_traits_and_operators_are_used_by_their_names() {
        if !have_idyll() {
            return;
        }
        let parts = parts_written(concat!(
            "data Wrapper = Inner Int\n\n",
            "data Inner = Inside Int\n\n",
            "w : Inner -> Int\n",
            "w x = 1\n\n",
            "data Shape = Circle Float | Square Float\n\n",
            "area : Shape -> Float\n",
            "area s = case s of\n  Shape.Circle r -> r\n  Shape.Square w -> w\n\n",
            "effect Log where\n  log : String -> ()\n\n",
            "say : () -> () ! Log\n",
            "say () = log \"hi\"\n\n",
            "trait Show a where\n  show : a -> String\n\n",
            "instance Show Int where\n  show n = \"n\"\n\n",
            "shown : Int -> String\n",
            "shown n = show n\n\n",
            "infixl 6 <+>\n",
            "(<+>) : Int -> Int -> Int\n",
            "a <+> b = a\n\n",
            "both : Int\n",
            "both = 1 <+> 2\n",
        ));
        assert_eq!(uses(&parts, "w"), ["type:Inner"]);
        assert_eq!(uses(&parts, "area"), ["type:Shape"]);
        assert_eq!(uses(&parts, "say"), ["effect:Log"]);
        assert_eq!(uses(&parts, "shown"), ["trait:Show"]);
        assert_eq!(uses(&parts, "Show Int"), ["trait:Show"]);
        assert_eq!(uses(&parts, "both"), ["value:(<+>)"]);
        let kinds: Vec<&str> = parts.iter().map(|part| part.kind.as_str()).collect();
        assert_eq!(kinds, ["type", "type", "value", "type", "value", "effect", "value", "trait", "instance", "value", "value", "value"]);
    }

    /// However long a chain of parts, each stands right of what it uses.
    #[test]
    fn a_long_chain_still_has_what_is_used_on_the_left() {
        let parts: Vec<Part> = (0..500)
            .map(|at| Part {
                id: format!("value:p{at}"),
                name: format!("p{at}"),
                kind: "value".into(),
                uses: if at + 1 < 500 { vec![format!("value:p{}", at + 1)] } else { Vec::new() },
                first_line: String::new(),
                text: String::new(),
                signature: None,
                ty: None,
            })
            .collect();
        let columns = columns_of(&parts);
        assert!(columns.windows(2).all(|pair| pair[0] == pair[1] + 1), "{:?}", &columns[..80]);
        // And round a circle, it stops.
        let mut circle = parts[..3].to_vec();
        circle[2].uses = vec!["value:p0".into()];
        assert_eq!(columns_of(&circle).len(), 3);
    }

    /// Something above the board (a script's button) is still pressed after the panel has
    /// been dragged up over it: the panel takes presses only within its own area, and its
    /// title is kept within that area.
    /// Drawn in a window, so run only where frames are tested (`MIRA_FRAME_TESTS=1`, on a
    /// machine with a graphics card), as mira's other drawn tests are.
    #[test]
    fn a_press_above_the_board_is_not_taken_by_the_panel() {
        if !std::env::var("MIRA_FRAME_TESTS").is_ok_and(|asked| asked != "0") {
            eprintln!("skipped: set MIRA_FRAME_TESTS=1 on a machine with a graphics card");
            return;
        }
        use armature::widgets::{column, mouse_area, Space};
        #[derive(Clone, Debug)]
        enum Outer {
            Bar,
            Graph(Message),
        }
        struct Wrap {
            graph: ScriptGraph,
            bar: usize,
        }
        impl App for Wrap {
            type Message = Outer;
            fn update(&mut self, message: Outer) {
                match message {
                    Outer::Bar => self.bar += 1,
                    Outer::Graph(message) => self.graph.update(message),
                }
            }
            fn view(&self) -> Element<Outer> {
                column().push(mouse_area(Space::new(1100.0, 60.0)).on_press(|| Outer::Bar)).push(self.graph.view().map(Outer::Graph)).into()
            }
        }
        let (tree, source) = shapes();
        let mut graph = ScriptGraph::default();
        graph.show("Shapes.idl", "Shapes.idl", &tree, &source);
        let Ok(mut window) = armature::testing::Harness::new(Wrap { graph, bar: 0 }, Size::new(1100.0, 700.0)) else {
            eprintln!("skipped: no graphics card");
            return;
        };
        window.frame(std::time::Duration::from_millis(16), 1.0);
        window.click(Point::new(20.0, 30.0));
        assert_eq!(window.app().bar, 1);
        // The panel dragged up by its title, as far as it goes.
        let grab = Point::new(300.0, 84.0);
        window.move_to(grab);
        window.event(Event::PointerPressed { pos: grab, button: PointerButton::Primary });
        window.move_to(Point::new(300.0, 14.0));
        window.event(Event::PointerReleased { pos: Point::new(300.0, 14.0), button: PointerButton::Primary });
        assert!(window.app().graph.origin.y >= 0.0, "{:?}", window.app().graph.origin);
        window.frame(std::time::Duration::from_millis(16), 1.0);
        window.click(Point::new(20.0, 30.0));
        assert_eq!(window.app().bar, 2, "the bar's press was taken by the panel");
    }
}
