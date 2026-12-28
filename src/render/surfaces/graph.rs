//! Surfaces made of boxes and wires: a texture graph. Each box works something out for every
//! texel (a pattern, a mix of two colours, a ramp from dark to light), wires carry what one box
//! works out into another, and a Surface box at the end says what the texel is: its colour, how
//! high it stands, how rough and how metal. A graph is a [`Recipe`] like the engine's own, so a
//! thing can be [`MadeOf`](super::MadeOf) it by name:
//!
//! ```ignore
//! let graph = TextureGraph::from_json(&std::fs::read_to_string("textures/moss.texture.json")?)?;
//! app.add_texture_graph("moss", graph);
//! commands.spawn((at, Mesh3d(mesh), MadeOf::new("moss")));
//! ```
//!
//! The engine app's Textures panel draws and edits them; a project's `textures/*.texture.json`
//! are added when the game starts. Every graph tiles: patterns are laid on a whole number of
//! times across, and places are only moved, turned by quarter turns and repeated whole numbers
//! of times. See `docs/SURFACES.md`.

use std::collections::{HashMap, HashSet};

use glam::{Vec2, Vec3};

use super::{
    maps::{scratches, Maps, Texel},
    Recipe,
};
use crate::{
    noise::{cells2, fractal2, hash2, lerp, mix, on_every_core, ridged2, smoothstep, unit},
    reflect::{json, Value},
};

/// What a wire carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// One number, mostly 0 to 1.
    Number,
    /// A linear colour.
    Colour,
    /// A place on the picture, 0 to 1 across it and down it.
    Place,
}

/// A value on a wire, or an input's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Val {
    Number(f32),
    Colour(Vec3),
    Place(Vec2),
}

impl Val {
    /// As a number: a colour by its average, a place by how far across it is.
    pub fn number(self) -> f32 {
        match self {
            Val::Number(n) => n,
            Val::Colour(c) => (c.x + c.y + c.z) / 3.0,
            Val::Place(p) => p.x,
        }
    }

    /// As a colour: a number as a grey, a place as red across and green down.
    pub fn colour(self) -> Vec3 {
        match self {
            Val::Number(n) => Vec3::splat(n),
            Val::Colour(c) => c,
            Val::Place(p) => Vec3::new(p.x, p.y, 0.0),
        }
    }

    /// As a place: a number as the place that far both ways, a colour by its red and green.
    pub fn place(self) -> Vec2 {
        match self {
            Val::Number(n) => Vec2::splat(n),
            Val::Colour(c) => Vec2::new(c.x, c.y),
            Val::Place(p) => p,
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Val::Number(_) => Kind::Number,
            Val::Colour(_) => Kind::Colour,
            Val::Place(_) => Kind::Place,
        }
    }

    /// The same value as another kind.
    pub fn to(self, kind: Kind) -> Val {
        match kind {
            Kind::Number => Val::Number(self.number()),
            Kind::Colour => Val::Colour(self.colour()),
            Kind::Place => Val::Place(self.place()),
        }
    }
}

/// Which family a box is of: what its title strip is coloured by, and where it is offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Input,
    Pattern,
    Change,
    Output,
}

impl Family {
    pub const ALL: [Family; 4] = [Family::Input, Family::Pattern, Family::Change, Family::Output];

    pub fn name(self) -> &'static str {
        match self {
            Family::Input => "Input",
            Family::Pattern => "Pattern",
            Family::Change => "Change",
            Family::Output => "Output",
        }
    }
}

/// What a setting of a box can be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// A whole number from the first to the second, the third as it comes.
    Whole(i32, i32, i32),
    /// A number from the first to the second, the third as it comes.
    Amount(f32, f32, f32),
    /// One of these, the one at the index as it comes.
    Choice(&'static [&'static str], usize),
    /// The stops of a ramp.
    Stops,
}

/// A setting of a box: what is not wired in, but chosen once for the whole picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingDef {
    pub name: &'static str,
    pub shape: Shape,
}

/// One kind of box.
#[derive(Clone, Copy, Debug)]
pub struct Def {
    /// As written in a file: `noise`.
    pub name: &'static str,
    /// As its box says: `Noise`.
    pub title: &'static str,
    pub family: Family,
    /// What it takes in: each by name, kind and its own value when no wire leads to it. A place
    /// with no wire is the texel's own.
    pub inputs: &'static [(&'static str, Kind, Val)],
    pub outputs: &'static [(&'static str, Kind)],
    pub settings: &'static [SettingDef],
    /// One line on what it does.
    pub about: &'static str,
}

/// A value a setting has.
#[derive(Clone, Debug, PartialEq)]
pub enum Set {
    Whole(i32),
    Amount(f32),
    Choice(usize),
    Stops(Vec<Stop>),
}

/// A colour at a place along a ramp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub at: f32,
    pub colour: Vec3,
}

const fn grey(n: f32) -> Val {
    Val::Colour(Vec3::new(n, n, n))
}
const NOWHERE: Val = Val::Place(Vec2::ZERO);
const fn number(n: f32) -> Val {
    Val::Number(n)
}
const fn whole(name: &'static str, low: i32, high: i32, then: i32) -> SettingDef {
    SettingDef { name, shape: Shape::Whole(low, high, then) }
}
const fn amount(name: &'static str, low: f32, high: f32, then: f32) -> SettingDef {
    SettingDef { name, shape: Shape::Amount(low, high, then) }
}
const fn choice(name: &'static str, options: &'static [&'static str], then: usize) -> SettingDef {
    SettingDef { name, shape: Shape::Choice(options, then) }
}

const MATHS: &[&str] = &["add", "subtract", "multiply", "divide", "power", "minimum", "maximum", "absolute", "sine", "snap", "above"];
const BLENDS: &[&str] = &["mix", "add", "multiply", "screen", "overlay", "darken", "lighten", "difference"];

/// Every kind of box there is.
pub const DEFS: &[Def] = &[
    Def { name: "place", title: "Place", family: Family::Input, inputs: &[], outputs: &[("Place", Kind::Place)], settings: &[], about: "Where the texel is: 0 to 1 across the picture and down it." },
    Def { name: "number", title: "Number", family: Family::Input, inputs: &[], outputs: &[("Number", Kind::Number)], settings: &[amount("value", -10.0, 10.0, 0.5)], about: "One number, the same everywhere." },
    Def { name: "colour", title: "Colour", family: Family::Input, inputs: &[("Colour", Kind::Colour, grey(0.5))], outputs: &[("Colour", Kind::Colour)], settings: &[], about: "One colour, the same everywhere." },
    Def {
        name: "noise",
        title: "Noise",
        family: Family::Pattern,
        inputs: &[("Place", Kind::Place, NOWHERE)],
        outputs: &[("Value", Kind::Number)],
        settings: &[whole("scale", 1, 256, 6), whole("detail", 1, 10, 5), amount("roughness", 0.0, 1.0, 0.55), choice("kind", &["smooth", "ridged", "billows"], 0), whole("seed", 0, 999, 0)],
        about: "Clouds of gradient noise, 0 to 1, laid on a whole number of times across.",
    },
    Def {
        name: "cells",
        title: "Cells",
        family: Family::Pattern,
        inputs: &[("Place", Kind::Place, NOWHERE)],
        outputs: &[("Distance", Kind::Number), ("Edges", Kind::Number), ("Number", Kind::Number), ("Colour", Kind::Colour)],
        settings: &[whole("scale", 1, 256, 8), whole("seed", 0, 999, 0)],
        about: "Cells round scattered points: how far the nearest is, how near an edge, and each cell's own number and colour.",
    },
    Def {
        name: "waves",
        title: "Waves",
        family: Family::Pattern,
        inputs: &[("Place", Kind::Place, NOWHERE), ("Wobble", Kind::Number, number(0.0))],
        outputs: &[("Value", Kind::Number)],
        settings: &[whole("count", 1, 256, 8), choice("way", &["across", "down", "slanted", "rings"], 0), choice("profile", &["round", "saw", "peak"], 0)],
        about: "Bands or rings, 0 to 1, a whole number of them across; Wobble bends them.",
    },
    Def {
        name: "bricks",
        title: "Bricks",
        family: Family::Pattern,
        inputs: &[("Place", Kind::Place, NOWHERE)],
        outputs: &[("Brick", Kind::Number), ("Number", Kind::Number), ("Colour", Kind::Colour)],
        settings: &[whole("across", 1, 64, 4), whole("rows", 2, 128, 8), amount("mortar", 0.0, 0.3, 0.04), amount("soft", 0.0, 1.0, 0.3), amount("shift", 0.0, 1.0, 0.5), whole("seed", 0, 999, 0)],
        about: "Courses of bricks: 1 on a brick, 0 in the mortar, and each brick's own number and colour.",
    },
    Def { name: "checker", title: "Checker", family: Family::Pattern, inputs: &[("Place", Kind::Place, NOWHERE)], outputs: &[("Value", Kind::Number)], settings: &[whole("count", 2, 256, 8)], about: "Squares, 1 and 0 by turns." },
    Def {
        name: "scratches",
        title: "Scratches",
        family: Family::Pattern,
        inputs: &[("Place", Kind::Place, NOWHERE)],
        outputs: &[("Value", Kind::Number)],
        settings: &[amount("way", 0.0, 180.0, 20.0), amount("fine", 20.0, 400.0, 140.0), whole("seed", 0, 999, 0)],
        about: "Fine straight scratches lying about one way, in patches.",
    },
    Def {
        name: "math",
        title: "Math",
        family: Family::Change,
        inputs: &[("A", Kind::Number, number(0.5)), ("B", Kind::Number, number(0.5))],
        outputs: &[("Value", Kind::Number)],
        settings: &[choice("do", MATHS, 2)],
        about: "Two numbers made one: added, multiplied, the larger, and so on.",
    },
    Def {
        name: "mix",
        title: "Mix",
        family: Family::Change,
        inputs: &[("Factor", Kind::Number, number(0.5)), ("A", Kind::Colour, grey(0.2)), ("B", Kind::Colour, grey(0.8))],
        outputs: &[("Colour", Kind::Colour)],
        settings: &[choice("blend", BLENDS, 0)],
        about: "B laid over A, by Factor.",
    },
    Def {
        name: "range",
        title: "Range",
        family: Family::Change,
        inputs: &[("Value", Kind::Number, number(0.5))],
        outputs: &[("Value", Kind::Number)],
        settings: &[amount("from low", -2.0, 2.0, 0.0), amount("from high", -2.0, 2.0, 1.0), amount("to low", -2.0, 2.0, 0.0), amount("to high", -2.0, 2.0, 1.0), choice("ends", &["clamped", "smooth", "free"], 0)],
        about: "A number taken from one range into another.",
    },
    Def { name: "ramp", title: "Ramp", family: Family::Change, inputs: &[("Factor", Kind::Number, number(0.5))], outputs: &[("Colour", Kind::Colour)], settings: &[SettingDef { name: "stops", shape: Shape::Stops }], about: "A number turned into a colour along a ramp of stops." },
    Def { name: "invert", title: "Invert", family: Family::Change, inputs: &[("Colour", Kind::Colour, grey(0.0))], outputs: &[("Colour", Kind::Colour)], settings: &[], about: "One take away the colour: light for dark." },
    Def { name: "split", title: "Split", family: Family::Change, inputs: &[("Colour", Kind::Colour, grey(0.5))], outputs: &[("Red", Kind::Number), ("Green", Kind::Number), ("Blue", Kind::Number)], settings: &[], about: "A colour's red, green and blue as numbers." },
    Def {
        name: "join",
        title: "Join",
        family: Family::Change,
        inputs: &[("Red", Kind::Number, number(0.5)), ("Green", Kind::Number, number(0.5)), ("Blue", Kind::Number, number(0.5))],
        outputs: &[("Colour", Kind::Colour)],
        settings: &[],
        about: "Three numbers as a colour's red, green and blue.",
    },
    Def {
        name: "warp",
        title: "Warp",
        family: Family::Change,
        inputs: &[("Place", Kind::Place, NOWHERE), ("Amount", Kind::Number, number(0.05))],
        outputs: &[("Place", Kind::Place)],
        settings: &[whole("scale", 1, 64, 4), whole("detail", 1, 8, 3), whole("seed", 0, 999, 0)],
        about: "A place pushed about by noise, so what is laid on it wanders.",
    },
    Def {
        name: "repeat",
        title: "Repeat",
        family: Family::Change,
        inputs: &[("Place", Kind::Place, NOWHERE)],
        outputs: &[("Place", Kind::Place)],
        settings: &[whole("times", 1, 64, 2), amount("move across", 0.0, 1.0, 0.0), amount("move down", 0.0, 1.0, 0.0), whole("quarter turns", 0, 3, 0)],
        about: "A place repeated a whole number of times, moved and turned by quarter turns.",
    },
    Def {
        name: "surface",
        title: "Surface",
        family: Family::Output,
        inputs: &[("Colour", Kind::Colour, grey(0.3)), ("Height", Kind::Number, number(0.5)), ("Roughness", Kind::Number, number(0.7)), ("Metal", Kind::Number, number(0.0))],
        outputs: &[],
        settings: &[],
        about: "What the texel is: its colour, how high it stands, how rough and how metal.",
    },
];

/// The kind of box of that name.
pub fn def(name: &str) -> Option<&'static Def> {
    DEFS.iter().find(|def| def.name == name)
}

/// A ramp from dark to light, as a new Ramp box has.
fn first_stops() -> Vec<Stop> {
    vec![Stop { at: 0.0, colour: Vec3::new(0.03, 0.03, 0.035) }, Stop { at: 1.0, colour: Vec3::new(0.6, 0.58, 0.55) }]
}

/// One box.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Its own number in the graph, which wires name it by.
    pub id: u32,
    /// Its kind, by name.
    pub op: String,
    /// Where it is on the board, in points.
    pub at: [f32; 2],
    /// Each input's own value, used where no wire leads to it.
    pub inputs: Vec<Val>,
    /// Its settings, in the order of its kind's.
    pub settings: Vec<Set>,
}

impl Node {
    /// A box of that kind, as it comes.
    pub fn new(id: u32, op: &'static Def, at: [f32; 2]) -> Self {
        let settings = op
            .settings
            .iter()
            .map(|setting| match setting.shape {
                Shape::Whole(_, _, then) => Set::Whole(then),
                Shape::Amount(_, _, then) => Set::Amount(then),
                Shape::Choice(_, then) => Set::Choice(then),
                Shape::Stops => Set::Stops(first_stops()),
            })
            .collect();
        Self { id, op: op.name.to_owned(), at, inputs: op.inputs.iter().map(|(_, _, own)| *own).collect(), settings }
    }

    pub fn def(&self) -> Option<&'static Def> {
        def(&self.op)
    }

    fn whole(&self, at: usize) -> i32 {
        match (self.settings.get(at), self.def().and_then(|def| def.settings.get(at))) {
            (Some(Set::Whole(n)), Some(SettingDef { shape: Shape::Whole(low, high, _), .. })) => (*n).clamp(*low, *high),
            (_, Some(SettingDef { shape: Shape::Whole(_, _, then), .. })) => *then,
            _ => 1,
        }
    }

    fn amount(&self, at: usize) -> f32 {
        let then = match self.def().and_then(|def| def.settings.get(at)) {
            Some(SettingDef { shape: Shape::Amount(_, _, then), .. }) => *then,
            _ => 0.0,
        };
        match self.settings.get(at) {
            Some(Set::Amount(n)) if n.is_finite() => *n,
            _ => then,
        }
    }

    fn choice(&self, at: usize) -> usize {
        match (self.settings.get(at), self.def().and_then(|def| def.settings.get(at))) {
            (Some(Set::Choice(n)), Some(SettingDef { shape: Shape::Choice(options, _), .. })) if *n < options.len() => *n,
            (_, Some(SettingDef { shape: Shape::Choice(_, then), .. })) => *then,
            _ => 0,
        }
    }

    fn stops(&self, at: usize) -> Vec<Stop> {
        match self.settings.get(at) {
            Some(Set::Stops(stops)) if !stops.is_empty() => {
                let mut stops: Vec<Stop> = stops.iter().filter(|stop| stop.at.is_finite() && stop.colour.is_finite()).copied().collect();
                stops.sort_by(|a, b| a.at.total_cmp(&b.at));
                if stops.is_empty() {
                    first_stops()
                } else {
                    stops
                }
            }
            _ => first_stops(),
        }
    }
}

/// A wire from one box's output to another's input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Wire {
    pub from: u32,
    pub output: usize,
    pub to: u32,
    pub input: usize,
}

/// A surface made of boxes and wires.
#[derive(Clone, Debug, PartialEq)]
pub struct TextureGraph {
    pub nodes: Vec<Node>,
    pub wires: Vec<Wire>,
    /// Metres the picture covers before it repeats.
    pub across: f32,
    /// Metres from its lowest height to its highest.
    pub relief: f32,
}

impl Default for TextureGraph {
    /// A Surface box alone.
    fn default() -> Self {
        let mut graph = Self { nodes: Vec::new(), wires: Vec::new(), across: 1.0, relief: 0.01 };
        graph.add("surface", [520.0, 120.0]);
        graph
    }
}

/// Where an input gets its value from, worked out once for a whole picture.
#[derive(Clone, Copy)]
enum From {
    Slot(usize),
    Own(Val),
    Texel,
}

/// A graph made ready to work out texels: its boxes in an order where each comes after those
/// that feed it, and where each one's inputs come from.
struct Ready<'a> {
    order: Vec<(&'a Node, Vec<From>, usize, u32)>,
    slots: usize,
    out: Option<Vec<From>>,
    /// Where each box's outputs begin among the slots.
    first: HashMap<u32, usize>,
}

impl TextureGraph {
    /// A graph to start from: a weathered stone of cells and noise.
    pub fn starter() -> Self {
        let mut graph = Self { nodes: Vec::new(), wires: Vec::new(), across: 1.0, relief: 0.012 };
        let place = graph.add("place", [20.0, 160.0]);
        let warp = graph.add("warp", [190.0, 160.0]);
        let cells = graph.add("cells", [370.0, 60.0]);
        let noise = graph.add("noise", [370.0, 290.0]);
        let edges = graph.add("range", [560.0, 40.0]);
        let mix = graph.add("math", [740.0, 170.0]);
        let ramp = graph.add("ramp", [920.0, 60.0]);
        let rough = graph.add("range", [920.0, 300.0]);
        let surface = graph.add("surface", [1110.0, 150.0]);
        for (from, output, to, input) in [(place, 0, warp, 0), (warp, 0, cells, 0), (warp, 0, noise, 0), (cells, 1, edges, 0), (edges, 0, mix, 0), (noise, 0, mix, 1), (mix, 0, ramp, 0), (mix, 0, surface, 1), (noise, 0, rough, 0), (ramp, 0, surface, 0), (rough, 0, surface, 2)] {
            graph.connect(Wire { from, output, to, input }).expect("the starter has no loops");
        }
        graph.set(edges, 1, Set::Amount(0.12));
        graph.set(rough, 2, Set::Amount(0.95));
        graph.set(rough, 3, Set::Amount(0.6));
        graph.set(ramp, 0, Set::Stops(vec![Stop { at: 0.0, colour: Vec3::new(0.03, 0.028, 0.025) }, Stop { at: 0.45, colour: Vec3::new(0.16, 0.15, 0.12) }, Stop { at: 1.0, colour: Vec3::new(0.42, 0.4, 0.34) }]));
        graph
    }

    /// Adds a box of the kind of that name, as it comes, and gives its number. One of a kind
    /// there is not is a Number box.
    pub fn add(&mut self, op: &str, at: [f32; 2]) -> u32 {
        let id = self.nodes.iter().map(|node| node.id + 1).max().unwrap_or(1);
        self.nodes.push(Node::new(id, def(op).unwrap_or(&DEFS[1]), at));
        id
    }

    pub fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn node_mut(&mut self, id: u32) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    /// Changes a setting of a box.
    pub fn set(&mut self, id: u32, setting: usize, to: Set) {
        if let Some(slot) = self.node_mut(id).and_then(|node| node.settings.get_mut(setting)) {
            *slot = to;
        }
    }

    /// Takes a box away, and the wires to and from it.
    pub fn remove(&mut self, id: u32) {
        self.nodes.retain(|node| node.id != id);
        self.wires.retain(|wire| wire.from != id && wire.to != id);
    }

    /// The wire that leads to that input, if one does.
    pub fn wire_to(&self, to: u32, input: usize) -> Option<Wire> {
        self.wires.iter().copied().find(|wire| wire.to == to && wire.input == input)
    }

    /// Takes away the wire to that input, if there is one.
    pub fn unwire(&mut self, to: u32, input: usize) {
        self.wires.retain(|wire| !(wire.to == to && wire.input == input));
    }

    /// Wires an output into an input, in place of what led there before. Refused, leaving the
    /// graph as it was, where either end is not there or the wire would make a loop.
    pub fn connect(&mut self, wire: Wire) -> Result<(), String> {
        let (Some(from), Some(to)) = (self.node(wire.from), self.node(wire.to)) else { return Err("a box at one end of the wire is not there".into()) };
        let (Some(from_def), Some(to_def)) = (from.def(), to.def()) else { return Err("a box of a kind there is not".into()) };
        if wire.output >= from_def.outputs.len() || wire.input >= to_def.inputs.len() {
            return Err(format!("{} has no such output, or {} no such input", from_def.title, to_def.title));
        }
        if wire.from == wire.to || self.feeds(wire.to, wire.from) {
            return Err(format!("that wire would make a loop: {} is worked out from {} already", from_def.title, to_def.title));
        }
        self.unwire(wire.to, wire.input);
        self.wires.push(wire);
        Ok(())
    }

    /// Whether what box `from` works out goes, by any wires, into box `to`.
    pub fn feeds(&self, from: u32, to: u32) -> bool {
        let mut seen = HashSet::new();
        let mut next = vec![from];
        while let Some(at) = next.pop() {
            if at == to {
                return true;
            }
            if seen.insert(at) {
                next.extend(self.wires.iter().filter(|wire| wire.from == at).map(|wire| wire.to));
            }
        }
        false
    }

    /// The boxes in an order where each comes after those that feed it: all of them, or those
    /// the Surface box is worked out from.
    fn ready(&self, all: bool, seed: u32) -> Ready<'_> {
        let surface = self.nodes.iter().find(|node| node.op == "surface");
        let wanted: Vec<&Node> = match (all, surface) {
            (true, _) | (false, None) => self.nodes.iter().collect(),
            (false, Some(surface)) => self.nodes.iter().filter(|node| node.id == surface.id || self.feeds(node.id, surface.id)).collect(),
        };
        let mut placed: HashSet<u32> = HashSet::new();
        let mut order: Vec<&Node> = Vec::new();
        let mut left = wanted;
        // Each round takes those whose feeds are all placed; a loop, which `connect` refuses but
        // a file may have, is left out.
        loop {
            let (now, later): (Vec<&Node>, Vec<&Node>) = left.into_iter().partition(|node| self.wires.iter().filter(|wire| wire.to == node.id).all(|wire| placed.contains(&wire.from) || self.node(wire.from).is_none()));
            if now.is_empty() {
                break;
            }
            placed.extend(now.iter().map(|node| node.id));
            order.extend(now);
            left = later;
        }
        let mut first = HashMap::new();
        let mut slots = 0;
        for node in &order {
            first.insert(node.id, slots);
            slots += node.def().map_or(0, |def| def.outputs.len());
        }
        let froms = |node: &Node| -> Vec<From> {
            let Some(def) = node.def() else { return Vec::new() };
            def.inputs
                .iter()
                .enumerate()
                .map(|(input, (_, kind, own))| match self.wire_to(node.id, input).and_then(|wire| first.get(&wire.from).map(|at| at + wire.output)) {
                    Some(slot) => From::Slot(slot),
                    None if *kind == Kind::Place => From::Texel,
                    None => From::Own(node.inputs.get(input).copied().unwrap_or(*own).to(*kind)),
                })
                .collect()
        };
        let out = surface.filter(|surface| placed.contains(&surface.id)).map(|surface| froms(surface));
        let order = order.into_iter().map(|node| (node, froms(node), first[&node.id], mix(seed.wrapping_mul(1009) ^ node.id.wrapping_mul(0x9e37_79b9)))).collect();
        Ready { order, slots, out, first }
    }

    /// What one texel is, at a place from 0 to 1 across the picture and down it.
    pub fn texel(&self, p: Vec2, seed: u32) -> Texel {
        let ready = self.ready(false, seed);
        let mut slots = vec![Val::Number(0.0); ready.slots];
        ready.texel(p, &mut slots)
    }

    /// The whole surface, `size` texels along each side. Takes every core but one.
    pub fn maps(&self, size: u32, seed: u32) -> Maps {
        let ready = self.ready(false, seed);
        let size = size.clamp(1, 4096);
        let rows = on_every_core(size as usize, |y| {
            let mut slots = vec![Val::Number(0.0); ready.slots];
            (0..size).map(|x| ready.texel(Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / size as f32, &mut slots)).collect::<Vec<_>>()
        });
        Maps { size, across: self.sound_across(), relief: self.sound_relief(), texels: rows.concat() }
    }

    fn sound_across(&self) -> f32 {
        if self.across.is_finite() { self.across.clamp(0.01, 1000.0) } else { 1.0 }
    }

    fn sound_relief(&self) -> f32 {
        if self.relief.is_finite() { self.relief.clamp(0.0, 10.0) } else { 0.01 }
    }

    /// A small picture of what each box works out, by its number: its first output, `size`
    /// texels along each side, as bytes to show (red, green, blue, alpha).
    pub fn previews(&self, size: u32, seed: u32) -> HashMap<u32, Vec<u8>> {
        let ready = self.ready(true, seed);
        let size = size.clamp(1, 512) as usize;
        let mut pictures: HashMap<u32, Vec<u8>> = ready.order.iter().filter(|(node, ..)| node.def().is_some_and(|def| !def.outputs.is_empty())).map(|(node, ..)| (node.id, Vec::with_capacity(size * size * 4))).collect();
        let mut slots = vec![Val::Number(0.0); ready.slots];
        let mut surfaces: Vec<u8> = Vec::with_capacity(size * size * 4);
        for y in 0..size {
            for x in 0..size {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / size as f32;
                let texel = ready.texel(p, &mut slots);
                for (node, ..) in &ready.order {
                    if let (Some(picture), Some(&at)) = (pictures.get_mut(&node.id), ready.first.get(&node.id)) {
                        picture.extend(shown(slots[at]));
                    }
                }
                surfaces.extend(shown(Val::Colour(texel.color)));
            }
        }
        if let Some(surface) = self.nodes.iter().find(|node| node.op == "surface") {
            pictures.insert(surface.id, surfaces);
        }
        pictures
    }

    /// As a [`Recipe`], for things to be made of. The seed a thing is made with goes into every
    /// box's own.
    pub fn recipe(&self) -> Recipe {
        let graph = self.clone();
        Recipe::new(move |size, seed| graph.maps(size, seed))
    }

    /// The graph as JSON, as it is kept in a file.
    pub fn to_json(&self) -> String {
        let f = |n: f32| Value::Float(n as f64);
        let val = |v: Val| match v {
            Val::Number(n) => f(n),
            Val::Colour(c) => Value::List(vec![f(c.x), f(c.y), f(c.z)]),
            Val::Place(p) => Value::List(vec![f(p.x), f(p.y)]),
        };
        let nodes = self
            .nodes
            .iter()
            .map(|node| {
                let def = node.def();
                let inputs = node.inputs.iter().enumerate().map(|(at, v)| (def.and_then(|def| def.inputs.get(at)).map_or_else(|| at.to_string(), |(name, ..)| name.to_lowercase()), val(*v))).collect();
                let settings = node
                    .settings
                    .iter()
                    .enumerate()
                    .map(|(at, set)| {
                        let name = def.and_then(|def| def.settings.get(at)).map_or_else(|| at.to_string(), |setting| setting.name.to_owned());
                        let value = match set {
                            Set::Whole(n) => Value::Int(*n as i64),
                            Set::Amount(n) => f(*n),
                            Set::Choice(n) => match def.and_then(|def| def.settings.get(at)).map(|setting| setting.shape) {
                                Some(Shape::Choice(options, _)) => Value::Text(options.get(*n).copied().unwrap_or("").to_owned()),
                                _ => Value::Int(*n as i64),
                            },
                            Set::Stops(stops) => Value::List(stops.iter().map(|stop| Value::Map(vec![("at".into(), f(stop.at)), ("colour".into(), val(Val::Colour(stop.colour)))])).collect()),
                        };
                        (name, value)
                    })
                    .collect();
                Value::Map(vec![
                    ("id".into(), Value::Int(node.id as i64)),
                    ("op".into(), Value::Text(node.op.clone())),
                    ("at".into(), Value::List(vec![f(node.at[0]), f(node.at[1])])),
                    ("inputs".into(), Value::Map(inputs)),
                    ("settings".into(), Value::Map(settings)),
                ])
            })
            .collect();
        let wires = self.wires.iter().map(|w| Value::List(vec![Value::Int(w.from as i64), Value::Int(w.output as i64), Value::Int(w.to as i64), Value::Int(w.input as i64)])).collect();
        json::to_string(&Value::Map(vec![("across".into(), f(self.across)), ("relief".into(), f(self.relief)), ("nodes".into(), Value::List(nodes)), ("wires".into(), Value::List(wires))]))
    }

    /// A graph read back from its JSON. What a file leaves out is as it comes; a wire that
    /// would make a loop, or leads nowhere, is left out.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let value = json::parse(text).map_err(|why| format!("not a texture graph: {why:?}"))?;
        let number = |v: &Value| v.as_f64().map(|n| n as f32);
        let list = |v: Option<&Value>| match v {
            Some(Value::List(items)) => items.clone(),
            _ => Vec::new(),
        };
        let floats = |v: &Value| list(Some(v)).iter().filter_map(number).collect::<Vec<f32>>();
        let mut graph = Self { nodes: Vec::new(), wires: Vec::new(), across: value.field("across").and_then(number).unwrap_or(1.0), relief: value.field("relief").and_then(number).unwrap_or(0.01) };
        for item in list(value.field("nodes")) {
            let Some(Value::Text(op)) = item.field("op") else { continue };
            let Some(def) = def(op) else { return Err(format!("there is no kind of box called {op}")) };
            let id = item.field("id").and_then(|v| v.as_f64()).map(|n| n as u32).ok_or("a box with no id")?;
            if graph.node(id).is_some() {
                return Err(format!("two boxes are numbered {id}"));
            }
            let at = item.field("at").map(floats).unwrap_or_default();
            let mut node = Node::new(id, def, [at.first().copied().unwrap_or(0.0), at.get(1).copied().unwrap_or(0.0)]);
            for (input, (name, kind, _)) in def.inputs.iter().enumerate() {
                let Some(v) = item.field("inputs").and_then(|inputs| inputs.field(&name.to_lowercase())) else { continue };
                let n = floats(v);
                node.inputs[input] = match (kind, n.as_slice()) {
                    (Kind::Number, _) => number(v).map_or(node.inputs[input], Val::Number),
                    (Kind::Colour, [r, g, b, ..]) => Val::Colour(Vec3::new(*r, *g, *b)),
                    (Kind::Place, [x, y, ..]) => Val::Place(Vec2::new(*x, *y)),
                    _ => node.inputs[input],
                };
            }
            for (at, setting) in def.settings.iter().enumerate() {
                let Some(v) = item.field("settings").and_then(|settings| settings.field(setting.name)) else { continue };
                node.settings[at] = match setting.shape {
                    Shape::Whole(..) => number(v).map_or(node.settings[at].clone(), |n| Set::Whole(n.round() as i32)),
                    Shape::Amount(..) => number(v).map_or(node.settings[at].clone(), Set::Amount),
                    Shape::Choice(options, then) => Set::Choice(match v {
                        Value::Text(text) => options.iter().position(|option| option == text).unwrap_or(then),
                        other => number(other).map_or(then, |n| n as usize),
                    }),
                    Shape::Stops => Set::Stops(
                        list(Some(v))
                            .iter()
                            .filter_map(|stop| {
                                let colour = floats(stop.field("colour")?);
                                Some(Stop { at: stop.field("at").and_then(number)?, colour: Vec3::new(*colour.first()?, *colour.get(1)?, *colour.get(2)?) })
                            })
                            .collect(),
                    ),
                };
            }
            graph.nodes.push(node);
        }
        for wire in list(value.field("wires")) {
            let n: Vec<u32> = list(Some(&wire)).iter().filter_map(|v| v.as_f64()).map(|n| n as u32).collect();
            if let [from, output, to, input] = n[..] {
                // One that leads nowhere is let go, as `connect` would have refused it.
                let _ = graph.connect(Wire { from, output: output as usize, to, input: input as usize });
            }
        }
        Ok(graph)
    }
}

/// A value as a pixel to show: colours made fit for the screen.
fn shown(v: Val) -> [u8; 4] {
    let encode = |c: f32| (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    match v {
        // A number as it is, not as light: 0.5 looks half way.
        Val::Number(n) => [byte(n), byte(n), byte(n), 255],
        Val::Colour(c) => [encode(c.x), encode(c.y), encode(c.z), 255],
        Val::Place(p) => [byte(p.x.rem_euclid(1.0)), byte(p.y.rem_euclid(1.0)), 0, 255],
    }
}

impl Ready<'_> {
    fn texel(&self, p: Vec2, slots: &mut [Val]) -> Texel {
        for (node, froms, first, seed) in &self.order {
            let ins: Vec<Val> = froms
                .iter()
                .map(|from| match from {
                    From::Slot(at) => slots[*at],
                    From::Own(v) => *v,
                    From::Texel => Val::Place(p),
                })
                .collect();
            let count = node.def().map_or(0, |def| def.outputs.len());
            work(node, &ins, p, *seed, &mut slots[*first..*first + count]);
        }
        let Some(out) = &self.out else { return Texel { color: Vec3::splat(0.3), height: 0.5, rough: 0.7, metal: 0.0 } };
        let get = |at: usize, or: Val| match out.get(at) {
            Some(From::Slot(slot)) => slots[*slot],
            Some(From::Own(v)) => *v,
            _ => or,
        };
        let sound = |n: f32, or: f32| if n.is_finite() { n.clamp(0.0, 1.0) } else { or };
        let colour = get(0, Val::Number(0.3)).colour();
        let colour = if colour.is_finite() { colour.clamp(Vec3::ZERO, Vec3::splat(4.0)) } else { Vec3::splat(0.3) };
        Texel { color: colour, height: sound(get(1, Val::Number(0.5)).number(), 0.5), rough: sound(get(2, Val::Number(0.7)).number(), 0.7), metal: sound(get(3, Val::Number(0.0)).number(), 0.0) }
    }
}

/// A place's own number for a whole-numbered cell, wrapped round `period`.
fn cell_number(cell: glam::IVec2, period: glam::IVec2, seed: u32) -> u32 {
    hash2(glam::IVec2::new(cell.x.rem_euclid(period.x.max(1)), cell.y.rem_euclid(period.y.max(1))), seed)
}

fn cell_colour(h: u32) -> Vec3 {
    Vec3::new(unit(h), unit(mix(h ^ 0x1234)), unit(mix(h ^ 0x9876)))
}

/// What one box works out for one texel.
fn work(node: &Node, ins: &[Val], texel: Vec2, seed: u32, out: &mut [Val]) {
    let n = |at: usize| ins.get(at).map_or(0.0, |v| v.number());
    let c = |at: usize| ins.get(at).map_or(Vec3::ZERO, |v| v.colour());
    let p = |at: usize| ins.get(at).map_or(Vec2::ZERO, |v| v.place());
    let mut put = |at: usize, v: Val| {
        if let Some(slot) = out.get_mut(at) {
            *slot = v;
        }
    };
    let own_seed = |at: usize| seed.wrapping_add(node.whole(at) as u32 * 7919);
    match node.op.as_str() {
        "place" => put(0, Val::Place(texel)),
        "number" => put(0, Val::Number(node.amount(0))),
        "colour" => put(0, Val::Colour(c(0))),
        "noise" => {
            let scale = node.whole(0);
            let (octaves, gain, q) = (node.whole(1) as u32, node.amount(2).clamp(0.0, 1.0), p(0) * scale as f32);
            let value = match node.choice(3) {
                1 => ridged2(q, scale, octaves, gain, own_seed(4)),
                2 => fractal2(q, scale, octaves, gain, own_seed(4)).abs(),
                _ => fractal2(q, scale, octaves, gain, own_seed(4)) * 0.5 + 0.5,
            };
            put(0, Val::Number(value));
        }
        "cells" => {
            let scale = node.whole(0);
            let (near, next, own) = cells2(p(0) * scale as f32, scale, own_seed(1));
            put(0, Val::Number(near.min(1.5)));
            put(1, Val::Number((next - near).min(1.5)));
            put(2, Val::Number(unit(mix(own))));
            put(3, Val::Colour(cell_colour(mix(own))));
        }
        "waves" => {
            let count = node.whole(0) as f32;
            let q = p(0);
            let along = match node.choice(1) {
                1 => q.y * count,
                2 => (q.x + q.y) * count,
                3 => (q * count).fract().distance(Vec2::splat(0.5)) * 2.0 * 2.0,
                _ => q.x * count,
            } + n(1) * 4.0;
            let t = along.rem_euclid(1.0);
            let value = match node.choice(2) {
                1 => t,
                2 => 1.0 - (t * 2.0 - 1.0).abs(),
                _ => 0.5 - 0.5 * (t * std::f32::consts::TAU).cos(),
            };
            put(0, Val::Number(value));
        }
        "bricks" => {
            let (across, rows) = (node.whole(0), node.whole(1) + node.whole(1) % 2);
            let (mortar, soft, shift) = (node.amount(2).clamp(0.0, 0.45), node.amount(3).clamp(0.0, 1.0), node.amount(4));
            let q = p(0) * Vec2::new(across as f32, rows as f32);
            let row = q.y.floor();
            let x = q.x + if (row as i32).rem_euclid(2) == 1 { shift } else { 0.0 };
            let cell = glam::IVec2::new(x.floor() as i32, row as i32);
            let inside = Vec2::new(x.fract().rem_euclid(1.0), q.y - row);
            // How far in from the nearest edge, in the brick's own height.
            let aspect = rows as f32 / across as f32;
            let edge = (inside.x.min(1.0 - inside.x) / aspect).min(inside.y.min(1.0 - inside.y));
            let brick = if soft > 0.0 { smoothstep(mortar, mortar + soft * 0.2 + 1e-4, edge) } else if edge > mortar { 1.0 } else { 0.0 };
            let h = mix(cell_number(cell, glam::IVec2::new(across, rows), own_seed(5)));
            put(0, Val::Number(brick));
            put(1, Val::Number(unit(h)));
            put(2, Val::Colour(cell_colour(h)));
        }
        "checker" => {
            let count = node.whole(0) + node.whole(0) % 2;
            let q = (p(0) * count as f32).floor();
            put(0, Val::Number(((q.x + q.y) as i32).rem_euclid(2) as f32));
        }
        "scratches" => {
            let way = node.amount(0).to_radians();
            put(0, Val::Number(scratches(p(0), Vec2::new(way.cos(), way.sin()), node.amount(1).max(1.0), own_seed(2))));
        }
        "math" => {
            let (a, b) = (n(0), n(1));
            let value = match MATHS.get(node.choice(0)).copied().unwrap_or("add") {
                "add" => a + b,
                "subtract" => a - b,
                "multiply" => a * b,
                "divide" if b.abs() > 1e-6 => a / b,
                "divide" => 0.0,
                "power" => a.max(0.0).powf(b),
                "minimum" => a.min(b),
                "maximum" => a.max(b),
                "absolute" => a.abs(),
                "sine" => (a * std::f32::consts::TAU).sin() * 0.5 + 0.5,
                "snap" if b.abs() > 1e-6 => (a / b).floor() * b,
                "snap" => a,
                _ => (a > b) as u8 as f32,
            };
            put(0, Val::Number(if value.is_finite() { value } else { 0.0 }));
        }
        "mix" => {
            let (t, a, b) = (n(0).clamp(0.0, 1.0), c(1), c(2));
            let laid = match BLENDS.get(node.choice(0)).copied().unwrap_or("mix") {
                "add" => a + b,
                "multiply" => a * b,
                "screen" => Vec3::ONE - (Vec3::ONE - a) * (Vec3::ONE - b),
                "overlay" => Vec3::new(overlay(a.x, b.x), overlay(a.y, b.y), overlay(a.z, b.z)),
                "darken" => a.min(b),
                "lighten" => a.max(b),
                "difference" => (a - b).abs(),
                _ => b,
            };
            put(0, Val::Colour(a.lerp(laid, t)));
        }
        "range" => {
            let (from_low, from_high, to_low, to_high) = (node.amount(0), node.amount(1), node.amount(2), node.amount(3));
            let span = from_high - from_low;
            let t = if span.abs() < 1e-6 { 0.0 } else { (n(0) - from_low) / span };
            let t = match node.choice(4) {
                0 => t.clamp(0.0, 1.0),
                1 => smoothstep(0.0, 1.0, t),
                _ => t,
            };
            put(0, Val::Number(lerp(to_low, to_high, t)));
        }
        "ramp" => {
            let stops = node.stops(0);
            let t = n(0);
            let colour = match stops.iter().position(|stop| stop.at > t) {
                None => stops.last().map_or(Vec3::ZERO, |stop| stop.colour),
                Some(0) => stops[0].colour,
                Some(i) => {
                    let (a, b) = (stops[i - 1], stops[i]);
                    a.colour.lerp(b.colour, ((t - a.at) / (b.at - a.at).max(1e-6)).clamp(0.0, 1.0))
                }
            };
            put(0, Val::Colour(colour));
        }
        "invert" => put(0, Val::Colour(Vec3::ONE - c(0))),
        "split" => {
            let colour = c(0);
            put(0, Val::Number(colour.x));
            put(1, Val::Number(colour.y));
            put(2, Val::Number(colour.z));
        }
        "join" => put(0, Val::Colour(Vec3::new(n(0), n(1), n(2)))),
        "warp" => {
            let (scale, octaves) = (node.whole(0), node.whole(1) as u32);
            let q = p(0) * scale as f32;
            let push = Vec2::new(fractal2(q, scale, octaves, 0.5, own_seed(2)), fractal2(q, scale, octaves, 0.5, own_seed(2) + 1));
            put(0, Val::Place(p(0) + push * n(1)));
        }
        "repeat" => {
            let times = node.whole(0) as f32;
            let mut q = (p(0) * times + Vec2::new(node.amount(1), node.amount(2))).fract();
            q = q.rem_euclid(Vec2::ONE);
            for _ in 0..node.whole(3).rem_euclid(4) {
                q = Vec2::new(q.y, 1.0 - q.x);
            }
            put(0, Val::Place(q));
        }
        _ => {}
    }
}

fn overlay(a: f32, b: f32) -> f32 {
    if a < 0.5 {
        2.0 * a * b
    } else {
        1.0 - 2.0 * (1.0 - a) * (1.0 - b)
    }
}

impl crate::app::App {
    /// Adds a texture graph for things to be [`MadeOf`](super::MadeOf), by name, in place of
    /// one of that name: a surface like the engine's own.
    pub fn add_texture_graph(&mut self, name: impl Into<String>, graph: TextureGraph) -> &mut Self {
        self.init_resource::<crate::asset_server::AssetServer>();
        self.world.resource_mut::<crate::asset_server::AssetServer>().add_surface(name, graph.recipe());
        self
    }
}

/// Where a project keeps its texture graphs, and what their files end with.
pub const FOLDER: &str = "textures";
pub const ENDING: &str = ".texture.json";

/// The texture graphs in a project's folder, each by the name its file gives it.
pub fn in_folder(project: &std::path::Path) -> Vec<(String, Result<TextureGraph, String>)> {
    let Ok(read) = std::fs::read_dir(project.join(FOLDER)) else { return Vec::new() };
    let mut found: Vec<(String, Result<TextureGraph, String>)> = read
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().to_string_lossy().into_owned();
            let name = file.strip_suffix(ENDING)?.to_owned();
            Some((name, std::fs::read_to_string(entry.path()).map_err(|why| why.to_string()).and_then(|text| TextureGraph::from_json(&text))))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}
