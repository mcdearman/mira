//! A Meadow script seen as boxes and wires: a box for each definition at the top of the script
//! (its functions and values, and its types), and a wire from each to every definition it
//! uses, read from the script's own tree (`mira::plugin::syntax`), so that what is drawn is
//! what the text says. The first step of the node editor in mira's `docs/ROADMAP.md`.
//!
//! - Boxes are laid out by what they use: what is used on the left, what uses it to the right.
//! - Drag a box to move it; drag the title to move the whole panel.
//! - Click a box to choose it: its wires light, and its text is shown under the boxes.
//!
//! A definition's uses are what MeadowBoot says the names written in it mean, once it has
//! studied the script for its types ([`parts_typed`], `mira::plugin::types`); before then,
//! or without a MeadowBoot that can, they are found by name ([`parts_of`]: a lower-case name
//! is a value's, an upper-case one a type's or one of its constructors').

use std::collections::{HashMap, HashSet};

use armature::{
    App, Color, Cx, DrawCx, Element, Event, EventCx, FontFamily, Limits, Point, PointerButton,
    Rect, Size, Status, TextLayout, TextStyle, Widget,
};
use mira::plugin::{
    syntax::{Node, SyntaxTree},
    types::TypeMap,
};

/// One definition at the top of a script.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Its id in the tree, which outlasts edits elsewhere: `value:main`, `type:Shape`.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// `value` or `type`.
    pub kind: String,
    /// The ids of the other definitions it uses, in the order they are first used.
    pub uses: Vec<String>,
    /// Its first line, as written: what its box says under its name.
    pub first_line: String,
    /// Its text, as written.
    pub text: String,
    /// Its type, where it is known (`Int -> Float`): what its box says under its name, in
    /// place of its first line.
    pub ty: Option<String>,
}

/// The most of a definition's text shown under the boxes, in lines.
const MOST_LINES: usize = 14;
/// The most definitions drawn: a script with more is drawn up to there.
pub const MOST_PARTS: usize = 400;

/// The definitions at the top of a script, each with the others it uses, from its tree and
/// its text.
///
/// A name is a use of a definition when it is that definition's name, isn't qualified with a
/// module (`Ffi.callUnit` is another module's), and isn't bound in the part itself (as a
/// parameter, by a `let`, a lambda or a pattern): a name a part binds is its own wherever it
/// is used in the part.
pub fn parts_of(tree: &SyntaxTree, source: &str) -> Vec<Part> {
    let nodes = declared(tree);
    // Who is called what: types by their names first, then by their constructors' (a type
    // named as another's constructor is still itself), and values by theirs.
    let mut values: HashMap<String, String> = HashMap::new();
    let mut types: HashMap<String, String> = HashMap::new();
    for (id, _) in &nodes {
        let (kind, name) = id.split_once(':').unwrap_or(("", id));
        let table = if kind == "value" { &mut values } else { &mut types };
        table.entry(plain_name(name).to_owned()).or_insert_with(|| id.clone());
    }
    for (id, found) in &nodes {
        if id.starts_with("type:") {
            for constructor in found.iter().flat_map(|node| constructors(node)) {
                types.entry(constructor).or_insert_with(|| id.clone());
            }
        }
    }
    nodes
        .iter()
        .map(|(id, found)| {
            let names: Vec<Named> = found.iter().flat_map(|node| named(node)).collect();
            let bound: HashSet<&str> = names.iter().filter(|name| name.bound).map(|name| name.text).collect();
            let mut uses = Vec::new();
            let mut seen = HashSet::new();
            for name in names.iter().filter(|name| !name.bound && !name.qualified && !bound.contains(name.text)) {
                let used = match name.kind {
                    "LowerIdent" => values.get(name.text),
                    _ => types.get(name.text),
                };
                if let Some(used) = used.filter(|used| *used != id) {
                    if seen.insert(used.clone()) {
                        uses.push(used.clone());
                    }
                }
            }
            part(id, found, uses, None, source)
        })
        .collect()
}

/// The definitions at the top of a script, each with the others it uses, as MeadowBoot
/// studied it for its types (`mira::plugin::types`): a part uses each definition a name
/// written in it means (a constructor or a field of a type is a use of the type), and says
/// its type. Worked out by name, as [`parts_of`] does, when the types are of other text.
pub fn parts_typed(tree: &SyntaxTree, types: &TypeMap, source: &str) -> Vec<Part> {
    if !types.is_of(source) {
        return parts_of(tree, source);
    }
    let nodes = declared(tree);
    let index: HashMap<&str, usize> = nodes.iter().enumerate().map(|(at, (id, _))| (id.as_str(), at)).collect();
    // Where each part is, by where it starts: parts at the top don't overlap.
    let mut places: Vec<((usize, usize), usize)> = nodes.iter().enumerate().flat_map(|(at, (_, found))| found.iter().map(move |node| (node.span, at))).collect();
    places.sort_unstable();
    let mut uses: Vec<Vec<String>> = vec![Vec::new(); nodes.len()];
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    for reference in types.references.iter().filter(|reference| reference.module.is_none()) {
        let (start, end) = reference.span;
        let Some(&((_, until), user)) = places.get(places.partition_point(|((from, _), _)| *from <= start).wrapping_sub(1)) else { continue };
        if end > until {
            continue;
        }
        // A type's constructor or field (`type:Shape/Circle`) is a use of the type, when it
        // isn't a part of its own.
        let used = index.get(reference.id.as_str()).or_else(|| {
            let (owner, _) = reference.id.strip_prefix("type:")?.split_once('/')?;
            index.get(format!("type:{owner}").as_str())
        });
        if let Some(&used) = used.filter(|used| **used != user) {
            if seen.insert((user, used)) {
                uses[user].push(nodes[used].0.clone());
            }
        }
    }
    nodes
        .iter()
        .zip(uses)
        .map(|((id, found), uses)| part(id, found, uses, types.declaration(id).and_then(|decl| decl.ty.clone()), source))
        .collect()
}

/// Every node of each declaration at the top (its signature and its definition), by its id,
/// in the order they are written; up to [`MOST_PARTS`] of them.
fn declared(tree: &SyntaxTree) -> Vec<(String, Vec<&Node>)> {
    let mut nodes: Vec<(String, Vec<&Node>)> = Vec::new();
    let mut known: HashMap<&str, usize> = HashMap::new();
    let mut stack = vec![&tree.tree];
    while let Some(node) = stack.pop() {
        match &node.id {
            Some(id) => {
                let Some((kind, _)) = id.split_once(':') else { continue };
                if !matches!(kind, "value" | "type") {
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

/// A part, from its id, its nodes, what it uses and its type.
fn part(id: &str, found: &[&Node], uses: Vec<String>, ty: Option<String>, source: &str) -> Part {
    let (kind, name) = id.split_once(':').unwrap_or(("", id));
    // Shown as its definition (where it has a signature as well).
    let shown = found.iter().find(|node| node.role.as_deref() != Some("signature")).or(found.first()).copied();
    let text = shown.and_then(|node| source.get(node.span.0..node.span.1)).unwrap_or_default().to_owned();
    let first_line = cut_short(text.lines().next().unwrap_or_default().trim(), MOST_LINE_CHARS);
    Part { id: id.to_owned(), name: plain_name(name).to_owned(), kind: kind.to_owned(), uses, first_line, text, ty }
}

/// A name written in a declaration, and how.
struct Named<'a> {
    text: &'a str,
    /// `LowerIdent` or `UpperIdent`.
    kind: &'static str,
    /// Bound there: a parameter, or by a `let`, a lambda or a pattern (only ever a lower-case
    /// name).
    bound: bool,
    /// Another module's (`Ffi.callUnit`).
    qualified: bool,
}

/// The names written under a node, in order, each with whether it is bound there or qualified.
fn named(node: &Node) -> Vec<Named<'_>> {
    let mut found = Vec::new();
    let mut stack = vec![(node, false, false)];
    while let Some((node, bound, qualified)) = stack.pop() {
        let bound = bound || matches!(node.kind.as_str(), "Param" | "Pat");
        let qualified = qualified || node.kind == "QualHead";
        let kind = match node.kind.as_str() {
            "LowerIdent" => Some("LowerIdent"),
            "UpperIdent" => Some("UpperIdent"),
            _ => None,
        };
        if let (Some(kind), Some(text), false) = (kind, &node.text, node.trivia) {
            // Only a lower-case name is bound by a pattern or a parameter: an upper-case one
            // there is a type (`x : Inner`) or a constructor matched (`Circle r`), and used.
            found.push(Named { text, kind, bound: bound && kind == "LowerIdent", qualified });
        }
        stack.extend(node.children.iter().rev().map(|child| (child, bound, qualified)));
    }
    found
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

/// What a part's box says under its name: its type where it is known, or its first line.
fn box_line(part: &Part) -> String {
    match &part.ty {
        Some(ty) => cut_short(&format!(": {ty}"), MOST_LINE_CHARS),
        None => part.first_line.clone(),
    }
}

/// What is shown of a part chosen: its name and type where it is known, then its text, up
/// to [`MOST_LINES`] lines.
fn read_out(part: &Part) -> String {
    let typed = part.ty.as_ref().map(|ty| format!("{} : {ty}", part.name));
    let mut text: Vec<&str> = typed.iter().map(String::as_str).chain(part.text.lines().take(MOST_LINES)).collect();
    if part.text.lines().count() > MOST_LINES {
        text.push("…");
    }
    text.join("\n")
}

/// A name as written, without the `#n` that tells apart two of the same name.
fn plain_name(name: &str) -> &str {
    name.split('#').next().unwrap_or(name)
}

/// The leaves under a node, in order.
fn leaves(node: &Node) -> Vec<&Node> {
    let mut found = Vec::new();
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        if node.children.is_empty() {
            found.push(node);
        }
        stack.extend(node.children.iter().rev());
    }
    found
}

/// The constructors a type declares: each name that comes straight after its `=` or a `|`.
fn constructors(node: &Node) -> Vec<String> {
    let mut found = Vec::new();
    let mut after_bar = false;
    for leaf in leaves(node).into_iter().filter(|leaf| !leaf.trivia) {
        match (leaf.kind.as_str(), &leaf.text) {
            ("Eq" | "Bar", _) => after_bar = true,
            ("UpperIdent", Some(name)) if after_bar => {
                found.push(name.clone());
                after_bar = false;
            }
            _ => after_bar = false,
        }
    }
    found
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
            let accent = if part.kind == "type" { KIND } else { VALUE };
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

    /// A tree as MeadowBoot gives it, for `type Shape = Circle Float | Square Float`, `area`
    /// using `Shape`'s constructors, and `main` using `area` and `Circle`.
    fn shapes() -> (SyntaxTree, String) {
        let source = "type Shape = Circle Float | Square Float\nfun area (s : Shape) : Float = 1.0\nfun main () : Float = area (Circle 2.0)\n";
        let leaf = |kind: &str, text: &str, at: &mut usize| {
            let node = Node { kind: kind.into(), span: (*at, *at + text.len()), text: Some(text.into()), trivia: kind == "ws", id: None, role: None, children: Vec::new() };
            *at += text.len();
            node
        };
        let mut at = 0;
        let decl = |id: &str, role: Option<&str>, tokens: &[(&str, &str)], at: &mut usize| {
            let start = *at;
            let children: Vec<Node> = tokens.iter().map(|(kind, text)| leaf(kind, text, at)).collect();
            Node { kind: "Decl".into(), span: (start, *at), text: None, trivia: false, id: Some(id.into()), role: role.map(Into::into), children }
        };
        let shape = decl("type:Shape", None, &[("Type", "type"), ("ws", " "), ("UpperIdent", "Shape"), ("ws", " "), ("Eq", "="), ("ws", " "), ("UpperIdent", "Circle"), ("ws", " "), ("UpperIdent", "Float"), ("ws", " "), ("Bar", "|"), ("ws", " "), ("UpperIdent", "Square"), ("ws", " "), ("UpperIdent", "Float"), ("ws", "\n")], &mut at);
        let area = decl("value:area", Some("definition"), &[("Fun", "fun"), ("ws", " "), ("LowerIdent", "area"), ("ws", " "), ("LParen", "("), ("LowerIdent", "s"), ("ws", " "), ("Colon", ":"), ("ws", " "), ("UpperIdent", "Shape"), ("RParen", ")"), ("ws", " "), ("Colon", ":"), ("ws", " "), ("UpperIdent", "Float"), ("ws", " "), ("Eq", "="), ("ws", " "), ("Real", "1.0"), ("ws", "\n")], &mut at);
        let main = decl("value:main", Some("definition"), &[("Fun", "fun"), ("ws", " "), ("LowerIdent", "main"), ("ws", " "), ("LParen", "("), ("RParen", ")"), ("ws", " "), ("Colon", ":"), ("ws", " "), ("UpperIdent", "Float"), ("ws", " "), ("Eq", "="), ("ws", " "), ("LowerIdent", "area"), ("ws", " "), ("LParen", "("), ("UpperIdent", "Circle"), ("ws", " "), ("Real", "2.0"), ("RParen", ")"), ("ws", "\n")], &mut at);
        assert_eq!(at, source.len());
        let tree = SyntaxTree { file: "Shapes.mw".into(), bytes: source.len(), errors: Vec::new(), tree: Node { kind: "File".into(), span: (0, source.len()), text: None, trivia: false, id: None, role: None, children: vec![shape, area, main] } };
        assert!(tree.is_of(source));
        (tree, source.to_owned())
    }

    /// Each definition is a part, using the others it names: a type by its name or its
    /// constructors', a value by its name; not itself, and each once.
    #[test]
    fn a_script_is_parts_and_what_each_uses() {
        let (tree, source) = shapes();
        let parts = parts_of(&tree, &source);
        let named: Vec<(&str, &str)> = parts.iter().map(|part| (part.name.as_str(), part.kind.as_str())).collect();
        assert_eq!(named, [("Shape", "type"), ("area", "value"), ("main", "value")]);
        assert!(parts[0].uses.is_empty(), "{:?}", parts[0].uses);
        assert_eq!(parts[1].uses, ["type:Shape"]);
        assert_eq!(parts[2].uses, ["value:area", "type:Shape"], "its constructor `Circle` is Shape's");
        assert_eq!(parts[2].first_line, "fun main () : Float = area …", "one line in its box");
        assert_eq!(cut_short("ñandú", 3), "ñan…");
    }

    /// A name at `text`'s `nth` place in `source`, meaning `id` (of `module`).
    fn named_at(source: &str, text: &str, nth: usize, id: &str, module: Option<&str>) -> mira::plugin::types::Reference {
        let at = source.match_indices(text).nth(nth).unwrap_or_else(|| panic!("no {text} #{nth}")).0;
        mira::plugin::types::Reference { span: (at, at + text.len()), id: id.into(), module: module.map(Into::into), ty: None }
    }

    /// With its types, a part uses what the names in it mean: a constructor is its type's,
    /// a part's own name is no use of itself, another module's name is none of the script's,
    /// and a name in no part (or reaching past one) is no part's.
    #[test]
    fn with_its_types_a_part_uses_what_its_names_mean() {
        use mira::plugin::types::{TypeMap, TypedDeclaration};
        let (tree, source) = shapes();
        let typed = |id: &str, ty: Option<&str>| TypedDeclaration { id: id.into(), role: None, span: (0, 0), ty: ty.map(Into::into), params: Vec::new(), result: None };
        let mut types = TypeMap {
            file: "Shapes.mw".into(),
            bytes: source.len(),
            declarations: vec![typed("type:Shape", None), typed("value:area", Some("Shape -> Float")), typed("value:main", Some("() -> Float"))],
            references: vec![
                named_at(&source, "Shape", 1, "type:Shape", None),
                named_at(&source, "Float", 2, "type:Float", Some("Std.Num.Float")),
                // `area` named in its own definition: no use of itself.
                named_at(&source, "area", 0, "value:area", None),
                named_at(&source, "area", 1, "value:area", None),
                named_at(&source, "Circle", 1, "type:Shape/Circle", None),
            ],
            ..TypeMap::default()
        };
        let parts = parts_typed(&tree, &types, &source);
        assert!(parts[0].uses.is_empty(), "{:?}", parts[0].uses);
        assert_eq!(parts[1].uses, ["type:Shape"]);
        assert_eq!(parts[2].uses, ["value:area", "type:Shape"]);
        assert_eq!((parts[0].ty.as_deref(), parts[1].ty.as_deref()), (None, Some("Shape -> Float")));
        assert_eq!(box_line(&parts[1]), ": Shape -> Float");
        assert_eq!(box_line(&parts[0]), parts[0].first_line, "no type: its first line");
        assert!(read_out(&parts[2]).starts_with("main : () -> Float\nfun main"), "{}", read_out(&parts[2]));
        // A name past the end of a part, or between parts, is no part's.
        let end = source.find("\nfun main").unwrap();
        types.references = vec![mira::plugin::types::Reference { span: (end - 3, end + 5), id: "type:Shape".into(), module: None, ty: None }];
        assert!(parts_typed(&tree, &types, &source).iter().all(|part| part.uses.is_empty()));
        // Types of other text than the script's: worked out by name.
        types.bytes += 1;
        assert_eq!(parts_typed(&tree, &types, &source), parts_of(&tree, &source));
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
        graph.show("Shapes.mw", "Shapes.mw", &tree, &source);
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
        graph.show("Shapes.mw", "Shapes.mw", &tree, &source);
        assert!(graph.placed.contains_key("value:main"));
    }

    /// Every script mira has, read by the real MeadowBoot, is parts that use one another, each
    /// part's uses being parts of the same script.
    #[test]
    fn the_scripts_mira_has_are_parts_that_use_one_another() {
        let boot = std::env::var_os("MIRA_MEADOWBOOT").map_or_else(|| std::path::PathBuf::from("meadowboot"), std::path::PathBuf::from);
        if std::process::Command::new(boot).arg("--version").output().is_err() {
            eprintln!("skipped: no MeadowBoot here");
            return;
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for script in ["examples/nine_greens/Greens.mw", "examples/tail_lights_script/TailLights.mw", "bindings/meadow/src/Lib.mw"] {
            let path = root.join(script);
            let source = std::fs::read_to_string(&path).unwrap();
            let tree = mira::plugin::syntax::read_script(&path).unwrap();
            let parts = parts_of(&tree, &source);
            assert!(parts.len() > 5, "{script}: {}", parts.len());
            let ids: HashSet<&str> = parts.iter().map(|part| part.id.as_str()).collect();
            assert!(parts.iter().all(|part| part.uses.iter().all(|used| ids.contains(used.as_str()))), "{script}");
            assert!(parts.iter().any(|part| !part.uses.is_empty()), "{script}: nothing uses anything");
        }
    }

    fn have_meadowboot() -> bool {
        let boot = std::env::var_os("MIRA_MEADOWBOOT").map_or_else(|| std::path::PathBuf::from("meadowboot"), std::path::PathBuf::from);
        let there = std::process::Command::new(boot).arg("--version").output().is_ok();
        if !there {
            eprintln!("skipped: no MeadowBoot here");
        }
        there
    }

    /// The parts of a script written here, read by the real MeadowBoot.
    fn parts_written(text: &str) -> Vec<Part> {
        let tree = mira::plugin::syntax::read_text("Written.mw", text).unwrap();
        assert!(tree.errors.is_empty(), "{:?}", tree.errors);
        parts_of(&tree, text)
    }

    /// The parts of a script written here, read and studied for its types by the real
    /// MeadowBoot.
    fn parts_typed_written(text: &str) -> Vec<Part> {
        let tree = mira::plugin::syntax::read_text("Written.mw", text).unwrap();
        assert!(tree.errors.is_empty(), "{:?}", tree.errors);
        let out = std::env::temp_dir().join(format!("mira-ui-types-{}", std::process::id()));
        let types = mira::plugin::types::types_of_text("written", text, &out).unwrap();
        assert!(types.errors.is_empty(), "{:?}", types.errors);
        parts_typed(&tree, &types, text)
    }

    /// Studied for its types, a script's parts use what MeadowBoot says their names mean:
    /// a constructor named with its type (`Shape.Circle`) is a use of the type; names bound
    /// in a part are still its own; and each part says its type.
    #[test]
    fn studied_for_types_a_part_uses_what_meadowboot_says_its_names_mean() {
        if !have_meadowboot() {
            return;
        }
        let text = concat!(
            "data Shape = Circle Float | Square Float\n\n",
            "fun area (r : Float) : Float = r * r\n\n",
            "fun f (area : Float) : Float = area + 1.0\n\n",
            "fun pick (x : Float) : Float = match Shape.Circle x with\n  | Shape.Circle r -> area r\n  | Shape.Square r -> r\n\n",
            "fun main () : Float = f (pick 2.0)\n",
        );
        let parts = parts_typed_written(text);
        assert!(uses(&parts, "f").is_empty(), "{:?}", uses(&parts, "f"));
        assert_eq!(uses(&parts, "pick"), ["type:Shape", "value:area"]);
        assert_eq!(uses(&parts, "main"), ["value:f", "value:pick"]);
        let pick = parts.iter().find(|part| part.name == "pick").unwrap();
        assert_eq!(pick.ty.as_deref(), Some("Float -> Float"));
    }

    /// Every example script mira has, studied for its types, is parts that use one another
    /// and say their types.
    #[test]
    fn the_example_scripts_studied_for_types_are_parts_that_use_one_another() {
        if !have_meadowboot() {
            return;
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for script in ["examples/nine_greens/Greens.mw", "examples/sound/Sound.mw"] {
            let path = root.join(script);
            let source = std::fs::read_to_string(&path).unwrap();
            let tree = mira::plugin::syntax::read_text(script, &source).unwrap();
            let out = std::env::temp_dir().join(format!("mira-ui-examples-{}", std::process::id()));
            let types = mira::plugin::types::types_of_text(path.file_stem().unwrap().to_str().unwrap(), &source, &out).unwrap();
            let parts = parts_typed(&tree, &types, &source);
            let ids: HashSet<&str> = parts.iter().map(|part| part.id.as_str()).collect();
            assert!(parts.iter().all(|part| part.uses.iter().all(|used| ids.contains(used.as_str()))), "{script}");
            assert!(parts.iter().any(|part| !part.uses.is_empty()), "{script}: nothing uses anything");
            assert!(parts.iter().filter(|part| part.kind == "value").all(|part| part.ty.is_some()), "{script}: a value with no type");
        }
    }

    fn uses<'a>(parts: &'a [Part], name: &str) -> &'a [String] {
        &parts.iter().find(|part| part.name == name).unwrap_or_else(|| panic!("no {name}")).uses
    }

    /// A name a part binds itself (a parameter, a `let`, a lambda's or a pattern's) is its
    /// own, not a use of a definition of that name; nor is another module's (`Ffi.call`).
    #[test]
    fn names_a_part_binds_and_other_modules_are_not_uses() {
        if !have_meadowboot() {
            return;
        }
        let parts = parts_written(concat!(
            "fun area (r : Float) : Float = r * r\n\n",
            "fun drag (x : Float) : Float = x\n\n",
            "fun f (area : Float) : Float = area + 1.0\n\n",
            "fun g (x : Float) : Float =\n  let drag = x * 2.0 in\n  let h = \\y -> y + drag in\n  match x with\n  | area -> h area\n\n",
            "fun k (x : Float) : Float = Other.area x\n\n",
            "fun main () : Float = f (area 2.0)\n",
        ));
        assert!(uses(&parts, "f").is_empty(), "{:?}", uses(&parts, "f"));
        assert!(uses(&parts, "g").is_empty(), "{:?}", uses(&parts, "g"));
        assert!(uses(&parts, "k").is_empty(), "{:?}", uses(&parts, "k"));
        assert_eq!(uses(&parts, "main"), ["value:f", "value:area"]);
    }

    /// A type named as another's constructor is itself; and a type named only in a
    /// signature is used.
    #[test]
    fn types_are_used_by_their_own_names_and_in_signatures() {
        if !have_meadowboot() {
            return;
        }
        let parts = parts_written(concat!(
            "type Wrapper = Inner Int\n\n",
            "type Inner = Inside Int\n\n",
            "fun w (x : Inner) : Int = 1\n\n",
            "type Shape = Circle Float\n\n",
            "fun area : Shape -> Float\n",
            "fun area s = 1.0\n",
        ));
        assert_eq!(uses(&parts, "w"), ["type:Inner"]);
        assert_eq!(uses(&parts, "area"), ["type:Shape"]);
    }

    /// A part renamed keeps where it was put and stays chosen, under its new id, once the
    /// script is read again; what uses it is wired to it still; and a rename in another
    /// script changes nothing here.
    #[test]
    fn a_part_renamed_keeps_its_place_and_its_wires() {
        let (tree, source) = shapes();
        let mut graph = ScriptGraph::default();
        graph.show("Shapes.mw", "Shapes.mw", &tree, &source);
        graph.placed.insert("value:area".into(), Point::new(40.0, 50.0));
        graph.chosen = Some("value:area".into());
        graph.rename_part("Other.mw", "value:area", "value:size");
        assert!(graph.placed.contains_key("value:area"), "another script's rename");
        graph.rename_part("Shapes.mw", "value:area", "value:size");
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
        graph.show("Shapes.mw", "Shapes.mw", &tree, &renamed);
        assert_eq!(graph.chosen().map(|part| part.id.as_str()), Some("value:size"));
        assert!(graph.placed.contains_key("value:size"));
    }

    /// A script that couldn't be read starts the next afresh; and a script is known by its
    /// key, not its name, so two of one name keep their own places.
    #[test]
    fn a_script_that_failed_or_another_of_its_name_starts_afresh() {
        let (tree, source) = shapes();
        let mut graph = ScriptGraph::default();
        graph.show("a/Main.mw", "Main.mw", &tree, &source);
        graph.placed.insert("value:main".into(), Point::new(500.0, 500.0));
        graph.chosen = Some("value:main".into());
        graph.show_problem("b/Main.mw", "Main.mw", "MeadowBoot didn't read it".into());
        graph.show("b/Main.mw", "Main.mw", &tree, &source);
        assert!(graph.placed.is_empty() && graph.chosen.is_none());
        graph.placed.insert("value:main".into(), Point::new(500.0, 500.0));
        graph.show("a/Main.mw", "Main.mw", &tree, &source);
        assert!(graph.placed.is_empty(), "another script of the same name");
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
        graph.show("Shapes.mw", "Shapes.mw", &tree, &source);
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
