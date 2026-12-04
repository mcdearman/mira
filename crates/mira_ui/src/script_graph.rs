//! A Meadow script seen as boxes and wires: a box for each definition at the top of the script
//! (its functions and values, and its types), and a wire from each to every definition it
//! uses, read from the script's own tree (`mira::plugin::syntax`), so that what is drawn is
//! what the text says. The first step of the node editor in mira's `docs/ROADMAP.md`.
//!
//! - Boxes are laid out by what they use: what is used on the left, what uses it to the right.
//! - Drag a box to move it; drag the title to move the whole panel.
//! - Click a box to choose it: its wires light, and its text is shown under the boxes.
//!
//! A definition's uses are found by name for now (a lower-case name is a value's, an upper-case
//! one a type's or one of its constructors'), until MeadowBoot says what each name refers to.

use std::collections::{HashMap, HashSet};

use armature::{
    App, Color, Cx, DrawCx, Element, Event, EventCx, FontFamily, Limits, Point, PointerButton,
    Rect, Size, Status, TextLayout, TextStyle, Widget,
};
use mira::plugin::syntax::{Node, SyntaxTree};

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
}

/// The most of a definition's text shown under the boxes, in lines.
const MOST_LINES: usize = 14;
/// The most definitions drawn: a script with more is drawn up to there.
pub const MOST_PARTS: usize = 400;

/// The definitions at the top of a script, each with the others it uses, from its tree and
/// its text.
pub fn parts_of(tree: &SyntaxTree, source: &str) -> Vec<Part> {
    let mut found: Vec<(String, &Node)> = Vec::new();
    for declaration in tree.declarations() {
        // Values and types at the top; a declaration with a signature is one box.
        let Some((kind, _)) = declaration.id.split_once(':') else { continue };
        if !matches!(kind, "value" | "type") || found.iter().any(|(id, _)| *id == declaration.id) {
            continue;
        }
        if let Some(node) = tree.declaration(&declaration.id) {
            found.push((declaration.id.clone(), node));
        }
        if found.len() >= MOST_PARTS {
            break;
        }
    }
    // Who is called what: values by their names, types by theirs and their constructors'.
    let mut values: HashMap<String, String> = HashMap::new();
    let mut types: HashMap<String, String> = HashMap::new();
    for (id, node) in &found {
        let (kind, name) = id.split_once(':').unwrap_or(("", id));
        let name = plain_name(name);
        match kind {
            "value" => {
                values.entry(name.to_owned()).or_insert_with(|| id.clone());
            }
            _ => {
                types.entry(name.to_owned()).or_insert_with(|| id.clone());
                for constructor in constructors(node) {
                    types.entry(constructor).or_insert_with(|| id.clone());
                }
            }
        }
    }
    found
        .iter()
        .map(|(id, node)| {
            let (kind, name) = id.split_once(':').unwrap_or(("", id));
            let mut uses = Vec::new();
            let mut seen = HashSet::new();
            for leaf in leaves(node) {
                let (Some(text), false) = (&leaf.text, leaf.trivia) else { continue };
                let used = match leaf.kind.as_str() {
                    "LowerIdent" => values.get(text),
                    "UpperIdent" => types.get(text),
                    _ => None,
                };
                if let Some(used) = used.filter(|used| *used != id) {
                    if seen.insert(used.clone()) {
                        uses.push(used.clone());
                    }
                }
            }
            let text = source.get(node.span.0..node.span.1).unwrap_or_default().to_owned();
            let first_line = cut_short(text.lines().next().unwrap_or_default().trim(), MOST_LINE_CHARS);
            Part { id: id.clone(), name: plain_name(name).to_owned(), kind: kind.to_owned(), uses, first_line, text }
        })
        .collect()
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
    /// What is shown: the script's name, and its parts.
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
    /// Shows the script `name` as it is in `tree` and `source`. A script shown again keeps
    /// where its boxes were put, and which was chosen, by their ids.
    pub fn show(&mut self, name: &str, tree: &SyntaxTree, source: &str) {
        if name != self.name {
            self.placed.clear();
            self.chosen = None;
        }
        self.name = name.to_owned();
        self.parts = parts_of(tree, source);
        self.problem = tree.errors.first().map(|error| format!("{} has a mistake at byte {}: {}", name, error.span.0, error.message));
        if self.chosen.as_ref().is_some_and(|chosen| !self.parts.iter().any(|part| part.id == *chosen)) {
            self.chosen = None;
        }
    }

    /// Says why no script is shown.
    pub fn show_problem(&mut self, name: &str, problem: String) {
        self.name = name.to_owned();
        self.parts.clear();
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
                    Held::Panel { grip } => self.origin = Point::new(at.x - grip.x, at.y - grip.y),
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
        let index: HashMap<&str, usize> = parts.iter().enumerate().map(|(at, part)| (part.id.as_str(), at)).collect();
        // A definition's column is one past the furthest of those it uses: what is used on
        // the left, what uses it to the right. Round a circle (definitions that use each
        // other) it stops where the circle closes.
        let mut known: Vec<Option<usize>> = vec![None; parts.len()];
        fn column(at: usize, parts: &[Part], index: &HashMap<&str, usize>, known: &mut [Option<usize>], seen: &mut Vec<usize>) -> usize {
            if let Some(column) = known[at] {
                return column;
            }
            if seen.contains(&at) || seen.len() > 64 {
                return 0;
            }
            seen.push(at);
            let column = parts[at]
                .uses
                .iter()
                .filter_map(|used| index.get(used.as_str()).copied())
                .map(|used| column(used, parts, index, known, seen) + 1)
                .max()
                .unwrap_or(0);
            seen.pop();
            known[at] = Some(column);
            column
        }
        let columns: Vec<usize> = (0..parts.len()).map(|at| column(at, parts, &index, &mut known, &mut Vec::new())).collect();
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
        self.lines = self.parts.iter().map(|part| cx.text().layout(&part.first_line, &line, None)).collect();
        let heading = TextStyle { size: 12.0, weight: 700, ..name };
        let said = match self.name.as_str() {
            "" => "Script      no script is shown".to_owned(),
            name => format!("{name}      {} definitions  ·  drag a box to move it  ·  click one to read it", self.parts.len()),
        };
        self.title = Some(cx.text().layout(&said, &heading, None));
        let chosen = self.chosen.as_deref().and_then(|chosen| self.parts.iter().find(|part| part.id == chosen));
        let shown = match (chosen, &self.problem) {
            (Some(part), _) => {
                let mut text: Vec<&str> = part.text.lines().take(MOST_LINES).collect();
                if part.text.lines().count() > MOST_LINES {
                    text.push("…");
                }
                Some(text.join("\n"))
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
        graph.show("Shapes.mw", &tree, &source);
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
        graph.show("Shapes.mw", &tree, &source);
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
}
