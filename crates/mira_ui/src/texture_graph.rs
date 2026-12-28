//! A texture graph (`mira::render::surfaces::graph`) as boxes and wires, to build a surface
//! with: an Armature app, as the signal graph and the script graph are.
//!
//! - Each box has a strip of its family's colour, its outputs on the right and its inputs on
//!   the left, each with a dot coloured by what it carries (grey a number, gold a colour,
//!   violet a place), and a small picture of what it works out, made again at every change.
//! - Drag from an output's dot to an input's to wire them; drag a wired input's dot away to
//!   take its wire off (and let it go on another input to move it there).
//! - Drag a box to move it, the empty board to move them all. Click a box to choose it.
//!
//! What the graph is changed to is kept here; whoever shows the board takes it from
//! [`TextureBoard::graph`] (after [`TextureBoard::take_changed`] says it has changed, to make
//! the surface again).

use std::{cell::Cell, collections::HashMap, rc::Rc};

use armature::{
    App, Color, Cx, DrawCx, Element, Event, EventCx, FontFamily, Image, Limits, Point, PointerButton, Rect, Size, Status, TextLayout, TextStyle, Widget,
};
use mira::render::surfaces::graph::{Family, Kind, Set, TextureGraph, Val, Wire};

/// What the pointer has hold of.
#[derive(Clone, Debug, Default, PartialEq)]
enum Held {
    #[default]
    Nothing,
    Node { id: u32, grip: Point },
    /// A wire being drawn out of an output.
    Wire { from: u32, output: usize },
    Board { grip: Point },
}

/// What a press landed on, as the board's widget found it.
#[derive(Clone, Debug, PartialEq)]
pub enum HeldAt {
    Node { id: u32, grip: Point },
    Output { node: u32, output: usize },
    Input { node: u32, input: usize },
    Board,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Pointer(Point),
    Hold(HeldAt),
    /// Let go, over an input's dot or not.
    Release { onto: Option<(u32, usize)> },
    /// The wheel or a pinch: nearer (above 1) or further, about a point on the board.
    Zoom { at: Point, by: f32 },
}

/// How the board is looked at: where its nought is on the widget, how near, how big the widget
/// was last laid out, and whether everything is to be brought into view at the next layout.
/// Shared with the widget, which lays the board out.
#[derive(Clone, Copy, Debug)]
struct Look {
    pan: Point,
    zoom: f32,
    size: Size,
    fit: bool,
}

const NEAREST: f32 = 1.6;
const FURTHEST: f32 = 0.3;

/// How big the pictures in the boxes are made, in texels.
const PREVIEW_TEXELS: u32 = 48;

/// The board.
pub struct TextureBoard {
    graph: TextureGraph,
    previews: HashMap<u32, Image>,
    /// The seed the pictures in the boxes are made with.
    seed: u32,
    chosen: Option<u32>,
    held: Held,
    pointer: Point,
    pressed: Point,
    moved: bool,
    /// How the board is looked at: moved by dragging the empty board, nearer by the wheel.
    look: Rc<Cell<Look>>,
    /// The graph has changed since it was last taken: what is made of it is to be made again.
    changed: bool,
    /// Why the last wire was not made, if it wasn't.
    refused: Option<String>,
}

impl Default for TextureBoard {
    fn default() -> Self {
        Self::new(TextureGraph::starter())
    }
}

impl TextureBoard {
    pub fn new(graph: TextureGraph) -> Self {
        let mut board = Self { graph, previews: HashMap::new(), seed: 0, chosen: None, held: Held::Nothing, pointer: Point::new(0.0, 0.0), pressed: Point::new(0.0, 0.0), moved: false, look: Rc::new(Cell::new(Look { pan: Point::new(16.0, 16.0), zoom: 1.0, size: Size::new(0.0, 0.0), fit: true })), changed: false, refused: None };
        board.redraw();
        board
    }

    pub fn graph(&self) -> &TextureGraph {
        &self.graph
    }

    /// Shows another graph: nothing is chosen, and the pictures are made afresh.
    pub fn set_graph(&mut self, graph: TextureGraph) {
        self.graph = graph;
        self.chosen = None;
        self.held = Held::Nothing;
        self.refused = None;
        self.fit();
        self.redraw();
    }

    /// Brings every box into view, at the next layout.
    pub fn fit(&mut self) {
        let mut look = self.look.get();
        look.fit = true;
        self.look.set(look);
    }

    /// How near the board is looked at: 1 as it is drawn, less to see more of it.
    pub fn zoom(&self) -> f32 {
        self.look.get().zoom
    }

    /// Whether the graph has changed since this was last asked.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    pub fn chosen(&self) -> Option<u32> {
        self.chosen.filter(|id| self.graph.node(*id).is_some())
    }

    pub fn choose(&mut self, id: Option<u32>) {
        self.chosen = id;
    }

    /// Why the last wire was not made, if it wasn't.
    pub fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// The small picture of what a box works out, as bytes.
    pub fn preview(&self, id: u32) -> Option<&Image> {
        self.previews.get(&id)
    }

    /// Adds a box of a kind by name, to the right of the one chosen or in the board's top
    /// left, and chooses it.
    pub fn add(&mut self, op: &str) {
        let at = match self.chosen().and_then(|id| self.graph.node(id)) {
            Some(node) => [node.at[0] + WIDTH + 40.0, node.at[1]],
            None => {
                let look = self.look.get();
                [(40.0 - look.pan.x) / look.zoom, (40.0 - look.pan.y) / look.zoom]
            }
        };
        let at = self.free_place(op, at);
        let id = self.graph.add(op, at);
        self.chosen = Some(id);
        self.edited();
    }

    /// The nearest place at or below `at` where a new box of that kind covers none other.
    fn free_place(&self, op: &str, at: [f32; 2]) -> [f32; 2] {
        let mut trial = self.graph.clone();
        let id = trial.add(op, at);
        let mut at = at;
        for _ in 0..40 {
            if let Some(node) = trial.node_mut(id) {
                node.at = at;
            }
            let plan = Plan::of(&trial, Point::new(0.0, 0.0), 1.0);
            let mine = plan.boxes[&id].rect;
            let hit = plan.boxes.iter().filter(|(other, _)| **other != id).map(|(_, laid)| laid.rect).find(|r| mine.x < r.x + r.w + 12.0 && r.x < mine.x + mine.w + 12.0 && mine.y < r.y + r.h + 12.0 && r.y < mine.y + mine.h + 12.0);
            match hit {
                Some(r) => at[1] = r.y + r.h + 20.0,
                None => return at,
            }
        }
        at
    }

    /// Takes away the box chosen, and its wires. The Surface box stays.
    pub fn delete_chosen(&mut self) {
        let Some(id) = self.chosen() else { return };
        if self.graph.node(id).is_some_and(|node| node.op == "surface") {
            self.refused = Some("the Surface box is what the graph makes, and stays".into());
            return;
        }
        self.graph.remove(id);
        self.chosen = None;
        self.edited();
    }

    /// Changes a setting of a box.
    pub fn set_setting(&mut self, node: u32, at: usize, to: Set) {
        if self.graph.node(node).and_then(|node| node.settings.get(at)) != Some(&to) {
            self.graph.set(node, at, to);
            self.edited();
        }
    }

    /// Changes an input's own value, used where no wire leads to it.
    pub fn set_input(&mut self, node: u32, at: usize, to: Val) {
        if let Some(slot) = self.graph.node_mut(node).and_then(|node| node.inputs.get_mut(at)) {
            if *slot != to {
                *slot = to;
                self.edited();
            }
        }
    }

    /// Changes how many metres the surface covers, and how deep its relief is.
    pub fn set_size(&mut self, across: f32, relief: f32) {
        if (self.graph.across, self.graph.relief) != (across, relief) {
            (self.graph.across, self.graph.relief) = (across, relief);
            self.edited();
        }
    }

    /// Wires an output to an input, as a drag from one to the other does.
    pub fn connect(&mut self, wire: Wire) {
        match self.graph.connect(wire) {
            Ok(()) => {
                self.refused = None;
                self.edited();
            }
            Err(why) => self.refused = Some(why),
        }
    }

    fn edited(&mut self) {
        self.changed = true;
        self.redraw();
    }

    /// Makes the pictures in the boxes again.
    fn redraw(&mut self) {
        self.previews = self.graph.previews(PREVIEW_TEXELS, self.seed).into_iter().map(|(id, bytes)| (id, Image::new(PREVIEW_TEXELS, PREVIEW_TEXELS, bytes))).collect();
    }

    /// Where an input's dot is on the board's widget.
    pub fn input_dot(&self, node: u32, input: usize) -> Option<Point> {
        self.plan().boxes.get(&node).and_then(|b| b.inputs.get(input).copied())
    }

    /// Where an output's dot is on the board's widget.
    pub fn output_dot(&self, node: u32, output: usize) -> Option<Point> {
        self.plan().boxes.get(&node).and_then(|b| b.outputs.get(output).copied())
    }

    /// Where a box's title is on the board's widget.
    pub fn title_of(&self, node: u32) -> Option<Point> {
        self.plan().boxes.get(&node).map(|b| Point::new(b.rect.x + 40.0, b.rect.y + 10.0))
    }

    fn plan(&self) -> Plan {
        let look = self.look.get();
        Plan::of(&self.graph, look.pan, look.zoom)
    }
}

impl App for TextureBoard {
    type Message = Message;

    fn update(&mut self, message: Message) {
        match message {
            Message::Pointer(at) => {
                self.moved |= (at.x - self.pressed.x).abs() > 3.0 || (at.y - self.pressed.y).abs() > 3.0;
                self.pointer = at;
                let mut look = self.look.get();
                match &self.held {
                    Held::Node { id, grip } if self.moved => {
                        let (id, grip) = (*id, *grip);
                        if let Some(node) = self.graph.node_mut(id) {
                            node.at = [(at.x - grip.x - look.pan.x) / look.zoom, (at.y - grip.y - look.pan.y) / look.zoom];
                        }
                    }
                    Held::Board { grip } => {
                        look.pan = Point::new(at.x - grip.x, at.y - grip.y);
                        self.look.set(look);
                    }
                    _ => {}
                }
            }
            Message::Hold(at) => {
                self.pressed = self.pointer;
                self.moved = false;
                self.held = match at {
                    HeldAt::Node { id, grip } => Held::Node { id, grip },
                    HeldAt::Output { node, output } => Held::Wire { from: node, output },
                    // A wired input's wire is taken off and held by its other end, to be let
                    // go on another input or nowhere.
                    HeldAt::Input { node, input } => match self.graph.wire_to(node, input) {
                        Some(wire) => {
                            self.graph.unwire(node, input);
                            self.edited();
                            Held::Wire { from: wire.from, output: wire.output }
                        }
                        None => Held::Nothing,
                    },
                    HeldAt::Board => {
                        let pan = self.look.get().pan;
                        Held::Board { grip: Point::new(self.pointer.x - pan.x, self.pointer.y - pan.y) }
                    }
                };
            }
            Message::Release { onto } => match std::mem::take(&mut self.held) {
                Held::Wire { from, output } => {
                    if let Some((to, input)) = onto {
                        self.connect(Wire { from, output, to, input });
                    }
                }
                // A box let go where it was picked up was clicked: it is chosen.
                Held::Node { id, .. } if !self.moved => self.chosen = Some(id),
                Held::Board { .. } if !self.moved => self.chosen = None,
                _ => {}
            },
            Message::Zoom { at, by } => {
                let mut look = self.look.get();
                let zoom = (look.zoom * by).clamp(FURTHEST, NEAREST);
                // What is under the pointer stays under it.
                let on_board = Point::new((at.x - look.pan.x) / look.zoom, (at.y - look.pan.y) / look.zoom);
                look.pan = Point::new(at.x - on_board.x * zoom, at.y - on_board.y * zoom);
                look.zoom = zoom;
                self.look.set(look);
            }
        }
    }

    fn view(&self) -> Element<Message> {
        let wiring = match &self.held {
            Held::Wire { from, output } => Some((*from, *output, self.pointer)),
            _ => None,
        };
        Element::new(Board { plan: self.plan(), graph: self.graph.clone(), previews: self.previews.clone(), chosen: self.chosen(), wiring, refused: self.refused.clone(), look: self.look.clone(), texts: Texts::default() })
    }
}

const WIDTH: f32 = 168.0;
const TITLE: f32 = 26.0;
const ROW: f32 = 20.0;
const PICTURE: f32 = 88.0;
const DOT: f32 = 5.5;

/// Where each box and its dots are, in the widget's own coordinates.
#[derive(Clone, Debug, Default)]
struct Plan {
    zoom: f32,
    boxes: HashMap<u32, Laid>,
    /// In the order they are drawn.
    order: Vec<u32>,
}

#[derive(Clone, Debug)]
struct Laid {
    rect: Rect,
    inputs: Vec<Point>,
    outputs: Vec<Point>,
    picture: Rect,
}

impl Plan {
    fn of(graph: &TextureGraph, pan: Point, zoom: f32) -> Self {
        let mut plan = Plan { zoom, ..Plan::default() };
        let z = zoom;
        for node in &graph.nodes {
            let Some(def) = node.def() else { continue };
            let (x, y) = (node.at[0] * z + pan.x, node.at[1] * z + pan.y);
            let outputs: Vec<Point> = (0..def.outputs.len()).map(|at| Point::new(x + WIDTH * z, y + (TITLE + ROW * (at as f32 + 0.5)) * z)).collect();
            let top = y + (TITLE + ROW * def.outputs.len() as f32) * z;
            let inputs: Vec<Point> = (0..def.inputs.len()).map(|at| Point::new(x, top + ROW * (at as f32 + 0.5) * z)).collect();
            let below = top + (ROW * def.inputs.len() as f32 + 6.0) * z;
            let picture = Rect::new(x + (WIDTH - PICTURE) * 0.5 * z, below, PICTURE * z, PICTURE * z);
            let rect = Rect::new(x, y, WIDTH * z, below + (PICTURE + 8.0) * z - y);
            plan.boxes.insert(node.id, Laid { rect, inputs, outputs, picture });
            plan.order.push(node.id);
        }
        plan
    }

    /// The look that brings every box into view in a widget of that size, no nearer than 1.
    fn fitting(graph: &TextureGraph, size: Size) -> (Point, f32) {
        let all = Plan::of(graph, Point::new(0.0, 0.0), 1.0);
        let (mut low, mut high) = (Point::new(f32::MAX, f32::MAX), Point::new(f32::MIN, f32::MIN));
        for laid in all.boxes.values() {
            let r = laid.rect;
            (low.x, low.y, high.x, high.y) = (low.x.min(r.x), low.y.min(r.y), high.x.max(r.x + r.w), high.y.max(r.y + r.h));
        }
        if all.boxes.is_empty() || size.w < 40.0 || size.h < 40.0 {
            return (Point::new(16.0, 16.0), 1.0);
        }
        let margin = 24.0;
        let zoom = ((size.w - margin * 2.0) / (high.x - low.x)).min((size.h - margin * 2.0) / (high.y - low.y)).clamp(FURTHEST, 1.0);
        let pan = Point::new((size.w - (high.x - low.x) * zoom) * 0.5 - low.x * zoom, (size.h - (high.y - low.y) * zoom) * 0.5 - low.y * zoom);
        (pan, zoom)
    }

    /// The dot under a point: an output or an input, the topmost box first.
    fn dot(&self, at: Point) -> Option<HeldAt> {
        let reach = (DOT + 5.0) * self.zoom.max(0.6);
        let near = |p: &Point| (p.x - at.x).powi(2) + (p.y - at.y).powi(2) <= reach * reach;
        for id in self.order.iter().rev() {
            let laid = &self.boxes[id];
            if let Some(output) = laid.outputs.iter().position(near) {
                return Some(HeldAt::Output { node: *id, output });
            }
            if let Some(input) = laid.inputs.iter().position(near) {
                return Some(HeldAt::Input { node: *id, input });
            }
        }
        None
    }

    fn input_under(&self, at: Point) -> Option<(u32, usize)> {
        match self.dot(at) {
            Some(HeldAt::Input { node, input }) => Some((node, input)),
            _ => None,
        }
    }

    fn node_under(&self, at: Point) -> Option<u32> {
        self.order.iter().rev().copied().find(|id| {
            let r = self.boxes[id].rect;
            at.x >= r.x && at.x <= r.x + r.w && at.y >= r.y && at.y <= r.y + r.h
        })
    }
}

fn kind_colour(kind: Kind) -> Color {
    match kind {
        Kind::Number => Color::hex(0xa3a8b3),
        Kind::Colour => Color::hex(0xe8c26a),
        Kind::Place => Color::hex(0x9b8cf2),
    }
}

fn family_colour(family: Family) -> Color {
    match family {
        Family::Input => Color::hex(0x5fb3a1),
        Family::Pattern => Color::hex(0xd9825b),
        Family::Change => Color::hex(0x6c9bd8),
        Family::Output => Color::hex(0xc36fb4),
    }
}

const CHOSEN: Color = Color::hex(0xffc857);
const WARN: Color = Color::hex(0xff6b6b);

/// What an input says beside its name when no wire leads to it.
fn own_value(v: Val, kind: Kind) -> String {
    match (kind, v) {
        (Kind::Place, _) => "here".into(),
        (Kind::Colour, _) => String::new(),
        (_, v) => format!("{:.2}", v.number()),
    }
}

#[derive(Default)]
struct Texts {
    titles: HashMap<u32, TextLayout>,
    rows: HashMap<u32, Vec<(TextLayout, Option<TextLayout>)>>,
    outs: HashMap<u32, Vec<TextLayout>>,
    said: Option<TextLayout>,
}

struct Board {
    plan: Plan,
    graph: TextureGraph,
    previews: HashMap<u32, Image>,
    chosen: Option<u32>,
    wiring: Option<(u32, usize, Point)>,
    refused: Option<String>,
    look: Rc<Cell<Look>>,
    texts: Texts,
}

impl Board {
    fn wire(scene: &mut armature::Scene, from: Point, to: Point, colour: Color, thickness: f32) {
        let reach = ((to.x - from.x).abs() * 0.5).clamp(30.0, 120.0);
        let (c1, c2) = (Point::new(from.x + reach, from.y), Point::new(to.x - reach, to.y));
        let points: Vec<Point> = (0..=28)
            .map(|step| {
                let t = step as f32 / 28.0;
                let u = 1.0 - t;
                let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                Point::new(a * from.x + b * c1.x + c * c2.x + d * to.x, a * from.y + b * c1.y + c * c2.y + d * to.y)
            })
            .collect();
        scene.polyline(&points, thickness, colour);
    }

    fn output_kind(&self, node: u32, output: usize) -> Kind {
        self.graph.node(node).and_then(|node| node.def()).and_then(|def| def.outputs.get(output)).map_or(Kind::Number, |(_, kind)| *kind)
    }

    fn paint(&self, cx: &mut DrawCx, size: Size) {
        // The board: dark, with a faint grid of dots that moves with it.
        cx.scene.fill(Rect::new(0.0, 0.0, size.w, size.h), 0.0, Color::hex(0x111216), None);
        let step = 28.0;
        let look = self.look.get();
        let step = step * look.zoom;
        let (ox, oy) = (look.pan.x.rem_euclid(step), look.pan.y.rem_euclid(step));
        let mut y = oy;
        while y < size.h {
            let mut x = ox;
            while x < size.w {
                cx.scene.fill(Rect::new(x - 1.0, y - 1.0, 2.0, 2.0), 1.0, Color::WHITE.with_alpha(0.06), None);
                x += step;
            }
            y += step;
        }
        // Wires under the boxes, each the colour of what it carries.
        for wire in &self.graph.wires {
            let (Some(from), Some(to)) = (self.plan.boxes.get(&wire.from), self.plan.boxes.get(&wire.to)) else { continue };
            let (Some(a), Some(b)) = (from.outputs.get(wire.output), to.inputs.get(wire.input)) else { continue };
            let lit = self.chosen.is_some_and(|chosen| chosen == wire.from || chosen == wire.to);
            let colour = kind_colour(self.output_kind(wire.from, wire.output));
            Self::wire(cx.scene, *a, *b, if lit { colour } else { colour.with_alpha(0.7) }, if lit { 3.0 } else { 2.0 });
        }
        cx.scene.push_layer();
        let z = look.zoom;
        for id in &self.plan.order {
            let (Some(node), Some(laid)) = (self.graph.node(*id), self.plan.boxes.get(id)) else { continue };
            let Some(def) = node.def() else { continue };
            let r = laid.rect;
            let edge = if self.chosen == Some(*id) { (2.0, CHOSEN) } else { (1.0, Color::WHITE.with_alpha(0.13)) };
            cx.scene.fill(Rect::new(r.x + 2.0 * z, r.y + 4.0 * z, r.w, r.h), 10.0 * z, Color::BLACK.with_alpha(0.35), None);
            cx.scene.fill(r, 10.0 * z, Color::hex(0x1a1c21).with_alpha(0.97), Some(edge));
            // The title: a dot of the family's colour, and a line under it.
            let family = family_colour(def.family);
            cx.scene.fill(Rect::new(r.x + 10.0 * z, r.y + (TITLE * 0.5 - 4.0) * z, 8.0 * z, 8.0 * z), 4.0 * z, family, None);
            cx.scene.fill(Rect::new(r.x + 1.0, r.y + TITLE * z - 1.0, r.w - 2.0, 1.0), 0.0, family.with_alpha(0.45), None);
            if let Some(title) = self.texts.titles.get(id) {
                cx.scene.text(title, Point::new(r.x + 24.0 * z, r.y + (TITLE * z - title.size().h) * 0.5), Color::WHITE.with_alpha(0.93));
            }
            for (at, dot) in laid.outputs.iter().enumerate() {
                let kind = def.outputs[at].1;
                cx.scene.fill(Rect::new(dot.x - DOT * z, dot.y - DOT * z, DOT * 2.0 * z, DOT * 2.0 * z), DOT * z, kind_colour(kind), Some((1.5, Color::hex(0x1a1c21))));
                if let Some(label) = self.texts.outs.get(id).and_then(|outs| outs.get(at)) {
                    cx.scene.text(label, Point::new(dot.x - 12.0 * z - label.size().w, dot.y - label.size().h * 0.5), Color::WHITE.with_alpha(0.75));
                }
            }
            for (at, dot) in laid.inputs.iter().enumerate() {
                let (_, kind, _) = def.inputs[at];
                let wired = self.graph.wire_to(*id, at).is_some();
                let fill = if wired { kind_colour(kind) } else { Color::hex(0x1a1c21) };
                cx.scene.fill(Rect::new(dot.x - DOT * z, dot.y - DOT * z, DOT * 2.0 * z, DOT * 2.0 * z), DOT * z, fill, Some((1.5, kind_colour(kind))));
                if let Some((label, own)) = self.texts.rows.get(id).and_then(|rows| rows.get(at)) {
                    cx.scene.text(label, Point::new(dot.x + 12.0 * z, dot.y - label.size().h * 0.5), Color::WHITE.with_alpha(0.75));
                    if !wired {
                        let swatch_at = Rect::new(r.x + r.w - 34.0 * z, dot.y - 6.0 * z, 24.0 * z, 12.0 * z);
                        match (kind, node.inputs.get(at)) {
                            (Kind::Colour, Some(v)) => {
                                let c = v.colour();
                                let show = |n: f32| n.clamp(0.0, 1.0).powf(1.0 / 2.2);
                                cx.scene.fill(swatch_at, 3.0 * z, Color::rgb(show(c.x), show(c.y), show(c.z)), Some((1.0, Color::WHITE.with_alpha(0.2))));
                            }
                            _ => {
                                if let Some(own) = own {
                                    cx.scene.text(own, Point::new(r.x + r.w - 10.0 * z - own.size().w, dot.y - own.size().h * 0.5), Color::WHITE.with_alpha(0.45));
                                }
                            }
                        }
                    }
                }
            }
            cx.scene.fill(laid.picture, 4.0 * z, Color::BLACK, Some((1.0, Color::WHITE.with_alpha(0.1))));
            if let Some(picture) = self.previews.get(id) {
                cx.scene.image(picture, laid.picture);
            }
            // Each box in a layer of its own, so that one laid over another covers its picture.
            cx.scene.push_layer();
        }
        // The wire being drawn out, over everything.
        if let Some((from, output, to)) = self.wiring {
            if let Some(a) = self.plan.boxes.get(&from).and_then(|laid| laid.outputs.get(output)) {
                Self::wire(cx.scene, *a, to, kind_colour(self.output_kind(from, output)), 2.5);
            }
        }
        if let Some(said) = &self.texts.said {
            cx.scene.fill(Rect::new(8.0, size.h - said.size().h - 20.0, said.size().w + 20.0, said.size().h + 12.0), 6.0, Color::hex(0x2a1416).with_alpha(0.95), Some((1.0, WARN.with_alpha(0.5))));
            cx.scene.text(said, Point::new(18.0, size.h - said.size().h - 14.0), WARN);
        }
    }

    fn heard(&mut self, cx: &mut EventCx<Message>, event: &Event) -> Status {
        match event {
            Event::PointerMoved { pos } => {
                cx.emit(Message::Pointer(*pos));
                Status::Ignored
            }
            Event::PointerPressed { pos, button: PointerButton::Primary } => {
                cx.emit(Message::Pointer(*pos));
                let held = match (self.plan.dot(*pos), self.plan.node_under(*pos)) {
                    (Some(dot), _) => dot,
                    (None, Some(id)) => {
                        let r = self.plan.boxes[&id].rect;
                        HeldAt::Node { id, grip: Point::new(pos.x - r.x, pos.y - r.y) }
                    }
                    (None, None) => HeldAt::Board,
                };
                cx.emit(Message::Hold(held));
                Status::Captured
            }
            Event::PointerReleased { pos, button: PointerButton::Primary } => {
                cx.emit(Message::Pointer(*pos));
                cx.emit(Message::Release { onto: self.plan.input_under(*pos) });
                Status::Ignored
            }
            Event::Wheel { pos, delta } => {
                cx.emit(Message::Zoom { at: *pos, by: (delta.y * 0.002).clamp(-0.5, 0.5).exp() });
                Status::Captured
            }
            Event::Pinch { pos, factor } => {
                cx.emit(Message::Zoom { at: *pos, by: *factor });
                Status::Captured
            }
            _ => Status::Ignored,
        }
    }
}

impl Widget<Message> for Board {
    fn layout(&mut self, cx: &mut Cx, limits: Limits) -> Size {
        // The board is the whole area it is given. Brought into view now, where that was asked.
        let mut look = self.look.get();
        look.size = limits.max;
        if look.fit && limits.max.w > 40.0 && limits.max.h > 40.0 {
            (look.pan, look.zoom) = Plan::fitting(&self.graph, limits.max);
            look.fit = false;
        }
        self.look.set(look);
        self.plan = Plan::of(&self.graph, look.pan, look.zoom);
        let z = look.zoom;
        let title = TextStyle { size: 12.5 * z, weight: 650, family: FontFamily::Sans, line_height: 1.25, letter_spacing: 0.0 };
        let label = TextStyle { size: 11.0 * z, weight: 500, ..title };
        let own = TextStyle { family: FontFamily::Mono, size: 10.5 * z, ..label };
        for node in &self.graph.nodes {
            let Some(def) = node.def() else { continue };
            self.texts.titles.insert(node.id, cx.text().layout(def.title, &title, None));
            self.texts.outs.insert(node.id, def.outputs.iter().map(|(name, _)| cx.text().layout(name, &label, None)).collect());
            let rows = def
                .inputs
                .iter()
                .enumerate()
                .map(|(at, (name, kind, _))| {
                    let said = node.inputs.get(at).map(|v| own_value(*v, *kind)).filter(|said| !said.is_empty());
                    (cx.text().layout(name, &label, None), said.map(|said| cx.text().layout(&said, &own, None)))
                })
                .collect();
            self.texts.rows.insert(node.id, rows);
        }
        let plain = TextStyle { size: 11.5, weight: 500, family: FontFamily::Sans, line_height: 1.25, letter_spacing: 0.0 };
        self.texts.said = self.refused.as_ref().map(|why| cx.text().layout(why, &plain, Some(560.0)));
        limits.max
    }

    fn draw(&self, cx: &mut DrawCx) {
        let within = cx.bounds();
        cx.scene.push_clip(within);
        cx.scene.push_offset(Point::new(within.x, within.y));
        self.paint(cx, Size::new(within.w, within.h));
        cx.scene.pop_offset();
        cx.scene.pop_clip();
    }

    fn event(&mut self, cx: &mut EventCx<Message>, event: &Event) -> Status {
        let within = cx.bounds();
        if let Event::PointerPressed { pos, .. } | Event::Wheel { pos, .. } | Event::Pinch { pos, .. } = event {
            if pos.x < within.x || pos.y < within.y || pos.x > within.x + within.w || pos.y > within.y + within.h {
                return Status::Ignored;
            }
        }
        let near = |pos: &Point| Point::new(pos.x - within.x, pos.y - within.y);
        let event = match event {
            Event::PointerMoved { pos } => Event::PointerMoved { pos: near(pos) },
            Event::PointerPressed { pos, button } => Event::PointerPressed { pos: near(pos), button: *button },
            Event::PointerReleased { pos, button } => Event::PointerReleased { pos: near(pos), button: *button },
            Event::Wheel { pos, delta } => Event::Wheel { pos: near(pos), delta: *delta },
            Event::Pinch { pos, factor } => Event::Pinch { pos: near(pos), factor: *factor },
            other => other.clone(),
        };
        self.heard(cx, &event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(board: &mut TextureBoard, at: Point, held: HeldAt) {
        board.update(Message::Pointer(at));
        board.update(Message::Hold(held));
    }

    fn id_of(board: &TextureBoard, op: &str) -> u32 {
        board.graph().nodes.iter().find(|node| node.op == op).unwrap().id
    }

    #[test]
    fn dragging_from_an_output_to_an_input_wires_them() {
        let mut board = TextureBoard::new(TextureGraph::default());
        board.add("noise");
        let (noise, surface) = (id_of(&board, "noise"), id_of(&board, "surface"));
        let from = board.output_dot(noise, 0).unwrap();
        let to = board.input_dot(surface, 1).unwrap();
        // The board finds the dots where they are drawn.
        let plan = board.plan();
        assert_eq!(plan.dot(from), Some(HeldAt::Output { node: noise, output: 0 }));
        assert_eq!(plan.input_under(to), Some((surface, 1)));
        board.take_changed();
        press(&mut board, from, HeldAt::Output { node: noise, output: 0 });
        board.update(Message::Pointer(to));
        board.update(Message::Release { onto: Some((surface, 1)) });
        assert_eq!(board.graph().wire_to(surface, 1), Some(Wire { from: noise, output: 0, to: surface, input: 1 }));
        assert!(board.take_changed());
    }

    #[test]
    fn dragging_a_wired_input_off_unwires_it() {
        let mut board = TextureBoard::new(TextureGraph::starter());
        let surface = id_of(&board, "surface");
        let at = board.input_dot(surface, 0).unwrap();
        assert!(board.graph().wire_to(surface, 0).is_some());
        press(&mut board, at, HeldAt::Input { node: surface, input: 0 });
        board.update(Message::Pointer(Point::new(at.x - 200.0, at.y)));
        board.update(Message::Release { onto: None });
        assert!(board.graph().wire_to(surface, 0).is_none());
        // And one let go on another input moves there.
        let ramp = board.graph().nodes.iter().find(|node| node.op == "ramp").unwrap().id;
        board.connect(Wire { from: ramp, output: 0, to: surface, input: 0 });
        press(&mut board, at, HeldAt::Input { node: surface, input: 0 });
        board.update(Message::Release { onto: Some((surface, 3)) });
        assert_eq!(board.graph().wire_to(surface, 3).map(|wire| wire.from), Some(ramp));
    }

    #[test]
    fn a_click_chooses_a_box_and_a_drag_moves_it() {
        let mut board = TextureBoard::new(TextureGraph::default());
        let surface = id_of(&board, "surface");
        let at = board.title_of(surface).unwrap();
        press(&mut board, at, HeldAt::Node { id: surface, grip: Point::new(40.0, 10.0) });
        board.update(Message::Release { onto: None });
        assert_eq!(board.chosen(), Some(surface));
        let was = board.graph().node(surface).unwrap().at;
        press(&mut board, at, HeldAt::Node { id: surface, grip: Point::new(40.0, 10.0) });
        board.update(Message::Pointer(Point::new(at.x + 50.0, at.y + 20.0)));
        board.update(Message::Release { onto: None });
        let now = board.graph().node(surface).unwrap().at;
        assert_eq!([now[0] - was[0], now[1] - was[1]], [50.0, 20.0]);
        // Moving a box changes nothing a surface is made of.
        assert!(!board.take_changed());
    }

    #[test]
    fn zooming_keeps_what_is_under_the_pointer_there() {
        let mut board = TextureBoard::new(TextureGraph::default());
        let surface = id_of(&board, "surface");
        let at = board.input_dot(surface, 1).unwrap();
        board.update(Message::Zoom { at, by: 0.5 });
        let now = board.input_dot(surface, 1).unwrap();
        assert!((now.x - at.x).abs() < 0.01 && (now.y - at.y).abs() < 0.01, "{at:?} {now:?}");
        assert_eq!(board.zoom(), 0.5);
        // And a drag at that zoom still moves the box with the pointer.
        let title = board.title_of(surface).unwrap();
        let rect = board.plan().boxes[&surface].rect;
        press(&mut board, title, HeldAt::Node { id: surface, grip: Point::new(title.x - rect.x, title.y - rect.y) });
        board.update(Message::Pointer(Point::new(title.x + 30.0, title.y)));
        board.update(Message::Release { onto: None });
        let moved = board.title_of(surface).unwrap();
        assert!((moved.x - title.x - 30.0).abs() < 0.01);
        // Never nearer or further than it can be read.
        board.update(Message::Zoom { at, by: 100.0 });
        assert_eq!(board.zoom(), NEAREST);
    }

    #[test]
    fn a_fit_brings_every_box_into_view() {
        let graph = TextureGraph::starter();
        let size = Size::new(700.0, 300.0);
        let (pan, zoom) = Plan::fitting(&graph, size);
        let plan = Plan::of(&graph, pan, zoom);
        for laid in plan.boxes.values() {
            let r = laid.rect;
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= size.w + 0.5 && r.y + r.h <= size.h + 0.5, "{r:?}");
        }
    }

    #[test]
    fn a_new_box_covers_no_other() {
        let mut board = TextureBoard::new(TextureGraph::starter());
        let ramp = id_of(&board, "ramp");
        board.choose(Some(ramp));
        board.add("bricks");
        let plan = board.plan();
        let new = plan.boxes[&board.chosen().unwrap()].rect;
        for (id, laid) in &plan.boxes {
            let r = laid.rect;
            let apart = new.x >= r.x + r.w || r.x >= new.x + new.w || new.y >= r.y + r.h || r.y >= new.y + new.h;
            assert!(*id == board.chosen().unwrap() || apart, "the new box covers box {id}");
        }
    }

    #[test]
    fn a_loop_is_not_made() {
        let mut board = TextureBoard::new(TextureGraph::default());
        board.add("math");
        board.add("math");
        let maths: Vec<u32> = board.graph().nodes.iter().filter(|node| node.op == "math").map(|node| node.id).collect();
        board.connect(Wire { from: maths[0], output: 0, to: maths[1], input: 0 });
        board.connect(Wire { from: maths[1], output: 0, to: maths[0], input: 0 });
        assert_eq!(board.graph().wires.len(), 1);
        assert!(board.refused().is_some_and(|why| why.contains("loop")));
    }

    #[test]
    fn the_surface_box_stays_and_others_go() {
        let mut board = TextureBoard::new(TextureGraph::starter());
        let surface = id_of(&board, "surface");
        board.choose(Some(surface));
        board.delete_chosen();
        assert!(board.graph().node(surface).is_some());
        let noise = id_of(&board, "noise");
        board.choose(Some(noise));
        board.delete_chosen();
        assert!(board.graph().node(noise).is_none());
        assert!(board.preview(noise).is_none());
    }
}
