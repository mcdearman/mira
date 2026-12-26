//! A flat sheet laid over the finished picture, to draw the readouts on: lines, plates, arcs
//! and lettering, all made of triangles with a soft edge a pixel wide.
//!
//! [`Canvas`] only gathers triangles, so what is drawn can be tested with no window; [`paint`]
//! puts them on the frame in one draw. The two alphabets are drawn here too, as strokes on a
//! small grid: a square one with every letter as wide as the next, like an instrument's, and a
//! broad one like the lettering down the side of a bus.
//!
//! The sheet is a thousand units from top to bottom whatever the window, so a layout made on a
//! small screen is the same one on a large screen, and lines keep their thickness by eye.

use mira::{glam::Vec2, prelude::World, render::Gpu};
use std::{collections::HashMap, f32::consts::TAU, sync::OnceLock};

/// Red, green, blue as they are shown (not light), and how much covers what is under it.
pub type Ink = [f32; 4];

/// The same ink with `part` of its strength.
pub fn faint(ink: Ink, part: f32) -> Ink {
    [ink[0], ink[1], ink[2], ink[3] * part.clamp(0.0, 1.0)]
}

/// Between two inks: `t` is nought for the first and one for the second.
pub fn blend(a: Ink, b: Ink, t: f32) -> Ink {
    let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Font {
    /// Square and even, every character as wide as the next.
    Plain,
    /// Wide and rounded, for titles and large figures. Small letters are small capitals.
    Broad,
}

/// Which part of a line of text stands at the place it is given.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Middle,
    Right,
}

/// How a line of text looks.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub font: Font,
    /// How tall a capital is, from the top of its ink to the bottom.
    pub size: f32,
    /// How thick its strokes are.
    pub weight: f32,
    /// The gap between letters.
    pub spacing: f32,
    pub ink: Ink,
    /// How far an edge of another ink shows round the letters. None at nought.
    pub edge: f32,
    pub edge_ink: Ink,
    pub align: Align,
}

impl Style {
    pub fn plain(size: f32, ink: Ink) -> Self {
        Self { font: Font::Plain, size, weight: size * 0.125, spacing: size * 0.24, ink, edge: 0.0, edge_ink: [0.0, 0.0, 0.0, 1.0], align: Align::Left }
    }

    pub fn broad(size: f32, ink: Ink) -> Self {
        Self { font: Font::Broad, weight: size * 0.2, spacing: size * 0.13, ..Self::plain(size, ink) }
    }

    pub fn weight(self, weight: f32) -> Self {
        Self { weight, ..self }
    }

    pub fn spacing(self, spacing: f32) -> Self {
        Self { spacing, ..self }
    }

    pub fn edge(self, edge: f32, edge_ink: Ink) -> Self {
        Self { edge, edge_ink, ..self }
    }

    pub fn middle(self) -> Self {
        Self { align: Align::Middle, ..self }
    }

    pub fn right(self) -> Self {
        Self { align: Align::Right, ..self }
    }
}

// ---------------------------------------------------------------------------------------------
// The alphabets.

/// Letters are drawn on a grid: a capital's strokes run from 0 at the top to 12 at the foot, and
/// what hangs below goes on to 16. Each stroke is written as pairs of figures, across then down,
/// in base 36; strokes are parted by spaces. After a pair, `!` keeps that corner sharp in the
/// rounded font; after a stroke, `_` cuts its ends level with the line instead of square to the
/// stroke. A stroke of one place twice is a dot.
const PLAIN: &[(char, &str)] = &[
    ('A', "0c022060828c 1878"),
    ('B', "060060828466060c6c8a8866"),
    ('C', "826020020a2c6c8a"),
    ('D', "0060828a6c0c00"),
    ('E', "80000c8c 1666"),
    ('F', "80000c 1666"),
    ('G', "826020020a2c6c8a8757"),
    ('H', "000c 808c 1676"),
    ('I', "2060 404c 2c6c"),
    ('J', "808a6c2c0a09"),
    ('K', "000c 0626 8026 268c"),
    ('L', "000c8c"),
    ('M', "0c00 808c 004680"),
    ('N', "0c00 808c 008c"),
    ('O', "2060828a6c2c0a0220"),
    ('P', "0c006082856707"),
    ('Q', "2060828a6c2c0a0220 598c"),
    ('R', "0c006082846606 568c"),
    ('S', "82602002042666888a6c2c0a"),
    ('T', "0080 414c"),
    ('U', "000a2c6c8a80"),
    ('V', "00074c8780"),
    ('W', "000c 808c 0c468c"),
    ('X', "008c_ 800c_"),
    ('Y', "0002478280 474c"),
    ('Z', "0080 800c 0c8c"),
    ('a', "2464868c 88280a2c6c8a"),
    ('b', "000c 0624 64868a6c2c0a"),
    ('c', "866424060a2c6c8a"),
    ('d', "808c 866424060a2c6c8a"),
    ('e', "0888866424060a2c6c8b"),
    ('f', "8060424c 1575"),
    ('g', "866424060a2c6c8a 848e6g2g0f"),
    ('h', "000c 0624 64868c"),
    ('i', "24444c 2c6c 4141"),
    ('j', "24646e4g1g 6161"),
    ('k', "000c 0828 8428 288c"),
    ('l', "20404c 2c6c"),
    ('m', "0c04 0624464c 4664868c"),
    ('n', "0c04 0624 64868c"),
    ('o', "2464868a6c2c0a0624"),
    ('p', "040g 0624 64868a6c2c0a"),
    ('q', "848g 866424060a2c6c8a"),
    ('r', "0c04 0624 6486"),
    ('s', "8664240628688a6c2c0a"),
    ('t', "404a6c8b 1474"),
    ('u', "040a2c6c8a 848c"),
    ('v', "04084c8884"),
    ('w', "040a2c4a6c8a84 474a"),
    ('x', "048c 840c"),
    ('y', "040a2c6c8a 848e6g2g0f"),
    ('z', "0484 840c 0c8c"),
    ('0', "2060828a6c2c0a0220 5438"),
    ('1', "13404c 1c7c"),
    ('2', "0220608284 840c 0c8c"),
    ('3', "022060828466888a6c2c0a 3666"),
    ('4', "6008 0888 646c"),
    ('5', "80000565878a6c2c0a"),
    ('6', "826020020a2c6c8a876505"),
    ('7', "0080823c"),
    ('8', "206082846626040220 26080a2c6c8a886626"),
    ('9', "0a2c6c8a82602002052787"),
    ('.', "4c4c"),
    (':', "4545 4b4b"),
    (';', "4545 5a2f"),
    (',', "5a2f"),
    ('/', "800c"),
    ('\\', "008c"),
    ('-', "1676"),
    ('+', "1676 4349"),
    ('=', "1474 1878"),
    ('_', "0c8c"),
    ('\'', "4043"),
    ('"', "2023 6063"),
    ('!', "4047 4c4c"),
    ('?', "022060828447 48 4c4c"),
    ('(', "60424a6c"),
    (')', "20424a2c"),
    ('[', "60303c6c"),
    (']', "20505c2c"),
    ('<', "72167a"),
    ('>', "12761a"),
    ('#', "202c 606c 0484 0888"),
    ('%', "800c 0020220200 6a8a8c6c6a"),
    ('&', "8c232130506163080a2c5c88"),
    ('*', "4349 2448 6428"),
    ('°', "305061635434232130"),
    ('·', "4646"),
    ('×', "2468 6428"),
    ('←', "0686 330639"),
    ('→', "0686 538659"),
    ('↑', "404c 134073"),
    ('↓', "404c 194c79"),
];

/// The broad letters: how far across each goes, then its strokes.
const BROAD: &[(char, f32, &str)] = &[
    ('A', 12.0, "1c50!70!bc_ 3898"),
    ('B', 10.0, "06!00!909606!0c!aca606!"),
    ('C', 10.0, "a3a0000caca9"),
    ('D', 10.0, "00!a0ac0c!00!"),
    ('E', 9.0, "9000!0c!9c 1686"),
    ('F', 9.0, "9000!0c 1686"),
    ('G', 10.0, "a3a0000caca7!67"),
    ('H', 10.0, "000c a0ac 1696"),
    ('I', 0.0, "000c"),
    ('J', 8.0, "808c0c08"),
    ('K', 10.0, "000c 0880 359c"),
    ('L', 8.0, "000c!8c"),
    ('M', 12.0, "0c00 c0cc 2068!a0_"),
    ('N', 10.0, "0c00 a0ac 208c_"),
    ('O', 10.0, "00a0ac0c00"),
    ('P', 10.0, "0c00!a0a717"),
    ('Q', 10.0, "00a0ac0c00 68ac"),
    ('R', 10.0, "0c00!a0a717 578c_"),
    ('S', 10.0, "a3a00006a6ac0c09"),
    ('T', 10.0, "00a0 515c"),
    ('U', 10.0, "000caca0"),
    ('V', 12.0, "105c!7c!b0_"),
    ('W', 16.0, "103c!5c!72!92!bc!dc!f0_"),
    ('X', 12.0, "20ac_ a02c_"),
    ('Y', 12.0, "2066a0_ 666c"),
    ('Z', 9.0, "0090 900c 0c9c"),
    ('0', 9.0, "00909c0c00"),
    ('1', 9.0, "1350 505c"),
    ('2', 9.0, "030090950c 0c9c"),
    ('3', 9.0, "0200909636 56969c0c0a"),
    ('4', 9.0, "707c 7008 0898"),
    ('5', 9.0, "9000!05!959c0c0a"),
    ('6', 9.0, "9290000c9c9505"),
    ('7', 9.0, "0090!5c_"),
    ('8', 9.0, "0090960600 06969c0c06"),
    ('9', 9.0, "0a0c9c90000797"),
    ('.', 0.0, "0c0c"),
    (':', 0.0, "0404 0b0b"),
    (';', 1.0, "1414 1b0f"),
    (',', 1.0, "1b0f"),
    ('/', 8.0, "701c_"),
    ('\\', 8.0, "107c_"),
    ('-', 5.0, "0757"),
    ('+', 8.0, "0787 434b"),
    ('=', 8.0, "0484 0989"),
    ('_', 9.0, "0c9c"),
    ('\'', 0.0, "0003"),
    ('"', 4.0, "0003 4043"),
    ('!', 0.0, "0007 0c0c"),
    ('?', 8.0, "0200808646!47 4c4c"),
    ('(', 3.0, "30020a3c"),
    (')', 3.0, "00323a0c"),
    ('[', 3.0, "30!00!0c!3c"),
    (']', 3.0, "00!30!3c!0c"),
    ('<', 7.0, "71177d"),
    ('>', 7.0, "01770d"),
    ('#', 11.0, "303c 808c 04b4 08b8"),
    ('%', 13.0, "a03c 0040440400 98d8dc9c98"),
    ('&', 11.0, "bc34207073070c7ca8"),
    ('*', 6.0, "3036 0165 6105"),
    ('°', 4.0, "0040440400"),
    ('·', 0.0, "0707"),
    ('×', 7.0, "037a 730a"),
    ('←', 11.0, "06b6 51065b"),
    ('→', 11.0, "06b6 61b66b"),
    ('↑', 10.0, "505c 0550a5"),
    ('↓', 10.0, "505c 075ca7"),
];

/// Dots: drawn as squares of the pen's own width.
struct Stroke {
    points: Vec<Vec2>,
    closed: bool,
    ends: [Ends; 2],
}

struct Letter {
    /// How far across the grid it goes.
    across: f32,
    strokes: Vec<Stroke>,
}

/// How the ends of a stroke are cut.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ends {
    /// Where the line stops, square to it.
    Flush,
    /// Half the line's thickness further on.
    Past,
    /// Level with the line of writing, half the thickness further up or down.
    Level,
}

/// How far from a corner of the broad font its curve begins, on the grid.
const ROUND: f32 = 3.6;

fn letter(across: f32, drawn: &str, round: Option<usize>) -> Letter {
    let mut strokes = Vec::new();
    for stroke in drawn.split(' ').filter(|s| !s.is_empty()) {
        let level = stroke.ends_with('_');
        let figures: Vec<char> = stroke.trim_end_matches('_').chars().collect();
        let mut corners: Vec<(Vec2, bool)> = Vec::new();
        let mut at = 0;
        while at + 1 < figures.len() {
            let figure = |c: char| c.to_digit(36).unwrap_or(0) as f32;
            let sharp = figures.get(at + 2) == Some(&'!');
            corners.push((Vec2::new(figure(figures[at]), figure(figures[at + 1])), sharp));
            at += if sharp { 3 } else { 2 };
        }
        let dot = corners.len() == 2 && corners[0].0 == corners[1].0;
        let closed = corners.len() > 3 && corners.first().map(|c| c.0) == corners.last().map(|c| c.0);
        if closed {
            corners.pop();
        }
        let points = match round {
            Some(steps) if !dot => rounded(&corners, closed, steps),
            _ => corners.iter().map(|c| c.0).collect(),
        };
        // A stroke along the grid runs on past its last place, as the corners of others do; one
        // on a slant would stick out there, and stops where it is.
        let last = corners.len().saturating_sub(1);
        let ends = [(0, 1), (last, last.saturating_sub(1))].map(|(end, next)| {
            let slanted = corners.get(next).is_some_and(|c| c.0.x != corners[end].0.x && c.0.y != corners[end].0.y);
            if level { Ends::Level } else if slanted { Ends::Flush } else { Ends::Past }
        });
        strokes.push(Stroke { points, closed, ends });
    }
    Letter { across, strokes }
}

/// The corners of a stroke made into curves, but for those that are to stay sharp.
fn rounded(corners: &[(Vec2, bool)], closed: bool, steps: usize) -> Vec<Vec2> {
    let count = corners.len();
    let mut points = Vec::new();
    for (i, &(corner, sharp)) in corners.iter().enumerate() {
        let end = !closed && (i == 0 || i + 1 == count);
        if end || sharp || count < 3 {
            points.push(corner);
            continue;
        }
        // Each curve may use half of a side it shares with another curve, and all of one it
        // has to itself.
        let side = |other: usize| {
            let (place, other_sharp) = corners[other];
            let alone = other_sharp || (!closed && (other == 0 || other + 1 == count));
            let toward = place - corner;
            let long = toward.length().max(1e-3);
            (toward / long, if alone { long } else { long * 0.5 })
        };
        let ((back, room_back), (on, room_on)) = (side((i + count - 1) % count), side((i + 1) % count));
        let reach = ROUND.min(room_back).min(room_on);
        let (a, b) = (corner + back * reach, corner + on * reach);
        // A quarter of a circle, near enough, with the handles this far along.
        let (c, d) = (a - back * reach * 0.552, b - on * reach * 0.552);
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let u = 1.0 - t;
            points.push(a * (u * u * u) + c * (3.0 * u * u * t) + d * (3.0 * u * t * t) + b * (t * t * t));
        }
    }
    points
}

/// Every letter of both fonts, read once: the broad ones coarsely curved for small writing and
/// finely for large.
struct Shapes {
    plain: HashMap<char, Letter>,
    broad: [HashMap<char, Letter>; 2],
}

fn shapes() -> &'static Shapes {
    static SHAPES: OnceLock<Shapes> = OnceLock::new();
    SHAPES.get_or_init(|| Shapes {
        plain: PLAIN.iter().map(|&(c, drawn)| (c, letter(8.0, drawn, None))).collect(),
        broad: [3, 10].map(|steps| BROAD.iter().map(|&(c, across, drawn)| (c, letter(across, drawn, Some(steps)))).collect()),
    })
}

/// How a character is found in a font: its letter, and how large against a capital.
fn shape(c: char, font: Font, large: bool) -> Option<(&'static Letter, f32)> {
    let shapes = shapes();
    let c = match c {
        '’' | '‘' | '`' => '\'',
        '“' | '”' => '"',
        '–' | '—' | '−' => '-',
        '•' => '·',
        other => other,
    };
    match font {
        Font::Plain => shapes.plain.get(&c).map(|letter| (letter, 1.0)),
        Font::Broad => {
            let size = if c.is_ascii_lowercase() { 0.8 } else { 1.0 };
            shapes.broad[large as usize].get(&c.to_ascii_uppercase()).map(|letter| (letter, size))
        }
    }
}

/// Whether a font has a character. A space needs no shape.
pub fn has_shape(c: char, font: Font) -> bool {
    c == ' ' || shape(c, font, false).is_some()
}

/// The plain letters are drawn narrower than their grid.
fn grid(style: &Style, size: f32) -> Vec2 {
    let up = (size - style.weight).max(0.0) / 12.0;
    match style.font {
        Font::Plain => Vec2::new(up * 0.82, up),
        Font::Broad => Vec2::splat(up),
    }
}

/// How far across one character's ink may go.
fn room(c: char, style: &Style) -> f32 {
    match (c, style.font) {
        (' ', Font::Broad) => style.size * 0.34,
        _ => match shape(c, style.font, false) {
            Some((letter, part)) => letter.across * grid(style, style.size * part).x + style.weight,
            // What stands in for a letter there isn't.
            None => 8.0 * grid(style, style.size).x + style.weight,
        },
    }
}

/// Pairs that leave a hole between them, one leaning away from the other or hanging over it.
const LOOSE: &[&str] = &["PA", "FA", "TA", "AT", "AY", "YA", "AV", "VA", "AW", "WA", "LT", "LY", "LV", "KY", "RY", "TY"];

/// How much closer than usual a character stands to the one before it.
fn tuck(before: Option<char>, c: char, style: &Style) -> f32 {
    let Some(before) = before.filter(|_| style.font == Font::Broad) else {
        return 0.0;
    };
    let pair = [before.to_ascii_uppercase(), c.to_ascii_uppercase()];
    if LOOSE.iter().any(|loose| loose.chars().eq(pair)) { style.size * 0.12 } else { 0.0 }
}

/// How long a line of text is, and how tall its capitals are.
pub fn measure(text: &str, style: &Style) -> Vec2 {
    let mut before = None;
    let mut long = -style.spacing;
    for c in text.chars() {
        long += room(c, style) + style.spacing - tuck(before, c, style);
        before = Some(c);
    }
    Vec2::new(long.max(0.0), if text.is_empty() { 0.0 } else { style.size })
}

/// The most of a line of text that fits in `long`, cut short with two dots where it must be.
pub fn fitted(text: &str, long: f32, style: &Style) -> String {
    if measure(text, style).x <= long {
        return text.to_string();
    }
    let mut kept: Vec<char> = Vec::new();
    let mut used = measure("..", style).x;
    for c in text.chars() {
        used += room(c, style) + style.spacing;
        // Not `used > long`, which a length that is no number would never be.
        if !matches!(used.partial_cmp(&long), Some(std::cmp::Ordering::Less)) {
            break;
        }
        kept.push(c);
    }
    kept.into_iter().chain("..".chars()).collect()
}

// ---------------------------------------------------------------------------------------------
// The sheet.

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub at: [f32; 2],
    pub ink: [u8; 4],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// What is drawn this frame, in the order it is drawn.
pub struct Canvas {
    pub width: f32,
    pub height: f32,
    /// How many units one of the screen's own pixels is.
    pub pixel: f32,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Characters asked for that no font has. Something was drawn in their place.
    pub unknown: Vec<char>,
}

/// Nothing is drawn further out than this: a sum gone wrong, not a place.
const FAR: f32 = 1.0e6;

fn sound(at: Vec2) -> bool {
    at.is_finite() && at.abs().max_element() < FAR
}

/// Past this many times the line's half thickness a corner's point is cut off.
const POINTED: f32 = 2.6;

impl Canvas {
    /// A clear sheet for a frame of so many pixels.
    pub fn new(width: u32, height: u32) -> Self {
        let (width, height) = (width.max(1) as f32, height.max(1) as f32);
        Self { width: width * 1000.0 / height, height: 1000.0, pixel: 1000.0 / height, vertices: Vec::new(), indices: Vec::new(), unknown: Vec::new() }
    }

    /// Clears it, keeping the room it has taken.
    pub fn begin(&mut self, width: u32, height: u32) {
        let (mut vertices, mut indices) = (std::mem::take(&mut self.vertices), std::mem::take(&mut self.indices));
        vertices.clear();
        indices.clear();
        *self = Self { vertices, indices, ..Self::new(width, height) };
    }

    /// Makes every unit smaller, if need be, until at least so many go across: a layout that
    /// needs the width is then drawn smaller in a narrow window, and not on top of itself.
    /// Call it before drawing.
    pub fn at_least_wide(&mut self, units: f32) {
        if self.width < units {
            let more = units / self.width;
            self.width = units;
            self.height *= more;
            self.pixel *= more;
        }
    }

    /// A place so far in from a corner, right and down being further in from the top left.
    pub fn corner(&self, corner: Corner, right: f32, down: f32) -> Vec2 {
        match corner {
            Corner::TopLeft => Vec2::new(right, down),
            Corner::TopRight => Vec2::new(self.width - right, down),
            Corner::BottomLeft => Vec2::new(right, self.height - down),
            Corner::BottomRight => Vec2::new(self.width - right, self.height - down),
        }
    }

    pub fn middle(&self) -> Vec2 {
        Vec2::new(self.width, self.height) * 0.5
    }

    fn vertex(&mut self, at: Vec2, ink: Ink, part: f32) -> u32 {
        let ink = [ink[0], ink[1], ink[2], ink[3] * part].map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        self.vertices.push(Vertex { at: at.into(), ink });
        self.vertices.len() as u32 - 1
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend([a, b, c, a, c, d]);
    }

    /// One cut across a stroke: nothing, ink, ink, nothing. Joined to the cut before if there
    /// is one. `out` goes from the middle to the stroke's side, for a half thickness of one.
    fn cut(&mut self, at: Vec2, out: Vec2, half: f32, ink: Ink, part: f32, before: Option<u32>) -> u32 {
        let soft = self.pixel * 0.5;
        let (full, clear) = (out * (half - soft).max(0.0), out * (half + soft));
        let first = self.vertex(at - clear, ink, 0.0);
        self.vertex(at - full, ink, part);
        self.vertex(at + full, ink, part);
        self.vertex(at + clear, ink, 0.0);
        if let Some(b) = before {
            for i in 0..3 {
                self.quad(b + i, b + i + 1, first + i + 1, first + i);
            }
        }
        first
    }

    fn stroke(&mut self, points: &[Vec2], closed: bool, width: f32, ends: [Ends; 2], ink: Ink) {
        if !points.iter().copied().all(sound) || !(width > 0.0 && width < FAR) || ink[3] <= 0.0 {
            return;
        }
        // Thinner than a pixel can't be drawn: a pixel is, that much fainter.
        let (part, half) = ((width / self.pixel).min(1.0), width.max(self.pixel) * 0.5);
        let mut path: Vec<Vec2> = Vec::with_capacity(points.len());
        for &point in points {
            if path.last().is_none_or(|last| last.distance_squared(point) > 1e-6) {
                path.push(point);
            }
        }
        if closed && path.len() > 1 && path[0].distance_squared(path[path.len() - 1]) <= 1e-6 {
            path.pop();
        }
        let count = path.len();
        if count < 2 {
            // A dot, as wide as the pen.
            if let (Some(&at), Ends::Past) = (path.first(), ends[0]) {
                self.fill(at - Vec2::splat(half), Vec2::splat(half * 2.0), 0.0, faint(ink, part));
            }
            return;
        }
        let closed = closed && count > 2;
        let along = |i: usize| (path[(i + 1) % count] - path[i % count]).normalize_or(Vec2::X);
        let side = |d: Vec2| Vec2::new(-d.y, d.x);
        let mut last = None;
        if !closed {
            let d = along(0);
            let (at, out, soft) = self.end(path[0], -d, half, ends[0]);
            last = Some(self.cut(at + soft, -out, half, ink, 0.0, last));
            last = Some(self.cut(at - soft, -out, half, ink, part, last));
        }
        let mut opening = None;
        for i in if closed { 0..count } else { 1..count - 1 } {
            let (into, on) = (along(i + count - 1), along(i));
            let between = (side(into) + side(on)) * 0.5;
            let squared = between.length_squared();
            if squared * POINTED * POINTED > 1.0 {
                last = Some(self.cut(path[i], between / squared, half, ink, part, last));
                opening = opening.or(last);
            } else {
                // Too sharp to come to a point: the corner is cut off flat.
                last = Some(self.cut(path[i], side(into), half, ink, part, last));
                opening = opening.or(last);
                last = Some(self.cut(path[i], side(on), half, ink, part, last));
            }
        }
        if closed {
            if let (Some(from), Some(to)) = (last, opening) {
                for i in 0..3 {
                    self.quad(from + i, from + i + 1, to + i + 1, to + i);
                }
            }
        } else {
            let d = along(count - 2);
            let (at, out, soft) = self.end(path[count - 1], d, half, ends[1]);
            last = Some(self.cut(at - soft, out, half, ink, part, last));
            self.cut(at + soft, out, half, ink, 0.0, last);
        }
    }

    /// Where a stroke that leaves by `d` is cut: the place, the way across (for a half thickness
    /// of one), and half a pixel on.
    fn end(&self, at: Vec2, d: Vec2, half: f32, ends: Ends) -> (Vec2, Vec2, Vec2) {
        let (across, soft) = (Vec2::new(-d.y, d.x), d * self.pixel * 0.5);
        match ends {
            Ends::Flush => (at, across, soft),
            Ends::Past => (at + d * half, across, soft),
            Ends::Level if d.y.abs() > 0.3 => {
                let up = d.y.abs();
                (at + d * (half / up), Vec2::new(-d.y.signum() / up, 0.0), soft / up)
            }
            Ends::Level => (at + d * half, across, soft),
        }
    }

    /// A straight line that stops where it is told to.
    pub fn line(&mut self, from: Vec2, to: Vec2, width: f32, ink: Ink) {
        self.stroke(&[from, to], false, width, [Ends::Flush; 2], ink);
    }

    /// A line through many places, its corners pointed.
    pub fn path(&mut self, points: &[Vec2], closed: bool, width: f32, ink: Ink) {
        self.stroke(points, closed, width, [Ends::Flush; 2], ink);
    }

    /// A flat shape with no hollows in it, its corners given in order either way about.
    pub fn shape(&mut self, points: &[Vec2], ink: Ink) {
        if points.len() < 3 || !points.iter().copied().all(sound) || ink[3] <= 0.0 {
            return;
        }
        let count = points.len();
        let area: f32 = (0..count).map(|i| points[i].perp_dot(points[(i + 1) % count])).sum();
        if area.abs() < 1e-4 {
            return;
        }
        let soft = self.pixel * 0.5 * area.signum();
        let first = self.vertices.len() as u32;
        for i in 0..count {
            let (before, at, after) = (points[(i + count - 1) % count], points[i], points[(i + 1) % count]);
            let out = |d: Vec2| Vec2::new(d.y, -d.x);
            let between = (out((at - before).normalize_or_zero()) + out((after - at).normalize_or_zero())) * 0.5;
            let away = between / between.length_squared().max(0.15) * soft;
            self.vertex(at - away, ink, 1.0);
            self.vertex(at + away, ink, 0.0);
        }
        for i in 0..count as u32 {
            let next = (i + 1) % count as u32;
            if i > 0 && next > 0 {
                self.indices.extend([first, first + i * 2, first + next * 2]);
            }
            self.quad(first + i * 2, first + i * 2 + 1, first + next * 2 + 1, first + next * 2);
        }
    }

    pub fn triangle(&mut self, a: Vec2, b: Vec2, c: Vec2, ink: Ink) {
        self.shape(&[a, b, c], ink);
    }

    /// A filled plate, its corners rounded by `radius`.
    pub fn fill(&mut self, at: Vec2, size: Vec2, radius: f32, ink: Ink) {
        if size.min_element() > 0.0 {
            let points = self.plate(at, size, radius);
            self.shape(&points, ink);
        }
    }

    /// The line round a plate, all of it inside.
    pub fn outline(&mut self, at: Vec2, size: Vec2, radius: f32, width: f32, ink: Ink) {
        if size.min_element() > width {
            let points = self.plate(at + Vec2::splat(width * 0.5), size - Vec2::splat(width), radius - width * 0.5);
            self.path(&points, true, width, ink);
        }
    }

    fn plate(&self, at: Vec2, size: Vec2, radius: f32) -> Vec<Vec2> {
        let radius = radius.min(size.min_element() * 0.5);
        if radius < self.pixel * 0.5 {
            return vec![at, at + Vec2::new(size.x, 0.0), at + size, at + Vec2::new(0.0, size.y)];
        }
        let steps = self.steps(radius, TAU * 0.25);
        let middles = [Vec2::new(size.x - radius, radius), size - Vec2::splat(radius), Vec2::new(radius, size.y - radius), Vec2::splat(radius)];
        let mut points = Vec::with_capacity((steps + 1) * 4);
        for (corner, middle) in middles.into_iter().enumerate() {
            for step in 0..=steps {
                let turn = TAU * 0.25 * (corner as f32 - 1.0 + step as f32 / steps as f32);
                points.push(at + middle + Vec2::from_angle(turn) * radius);
            }
        }
        points
    }

    /// Straight pieces enough that a curve looks like one.
    fn steps(&self, radius: f32, turn: f32) -> usize {
        // Each bows out from the true curve by less than a sixth of a pixel.
        let each = (8.0 * 0.16 * self.pixel / radius.max(1e-3)).sqrt().clamp(0.02, 0.8);
        ((turn.abs() / each).ceil() as usize).clamp(1, 200)
    }

    /// Part of a circle's line. Angles are from the top, clockwise, as on a compass.
    pub fn arc(&mut self, middle: Vec2, radius: f32, from: f32, to: f32, width: f32, ink: Ink) {
        if !(sound(middle) && radius > 0.0 && radius < FAR && from.is_finite() && to.is_finite()) {
            return;
        }
        let to = from + (to - from).clamp(-TAU, TAU);
        let steps = self.steps(radius + width * 0.5, to - from);
        let points: Vec<Vec2> = (0..=steps).map(|i| middle + compass(from + (to - from) * i as f32 / steps as f32) * radius).collect();
        self.path(&points, (to - from).abs() > TAU - 1e-4, width, ink);
    }

    pub fn ring(&mut self, middle: Vec2, radius: f32, width: f32, ink: Ink) {
        self.arc(middle, radius, 0.0, TAU, width, ink);
    }

    pub fn disc(&mut self, middle: Vec2, radius: f32, ink: Ink) {
        if sound(middle) && radius > 0.0 && radius < FAR {
            let steps = self.steps(radius, TAU).max(8);
            let points: Vec<Vec2> = (0..steps).map(|i| middle + compass(TAU * i as f32 / steps as f32) * radius).collect();
            self.shape(&points, ink);
        }
    }

    /// A slice of a disc.
    pub fn pie(&mut self, middle: Vec2, radius: f32, from: f32, to: f32, ink: Ink) {
        self.arc(middle, (radius - self.pixel) * 0.5, from, to, radius + self.pixel, ink);
    }

    /// A plate with an ink at each corner (from the top left, clockwise) running into one
    /// another, and no soft edge: for a whole side of the picture.
    pub fn wash(&mut self, at: Vec2, size: Vec2, inks: [Ink; 4]) {
        if !(sound(at) && sound(size)) {
            return;
        }
        let places = [at, at + Vec2::new(size.x, 0.0), at + size, at + Vec2::new(0.0, size.y)];
        let [a, b, c, d] = std::array::from_fn(|i| self.vertex(places[i], inks[i], 1.0));
        self.quad(a, b, c, d);
    }

    /// Darkness (or light) gathered in a corner and gone by `reach`, for writing to stand out
    /// against. From a place that is not a corner, `corner` says which way it spreads.
    pub fn shade(&mut self, from: Vec2, corner: Corner, reach: Vec2, ink: Ink) {
        if !(sound(from) && sound(reach)) {
            return;
        }
        const AROUND: u32 = 14;
        const OUT: u32 = 9;
        let way = match corner {
            Corner::TopLeft => Vec2::ONE,
            Corner::TopRight => Vec2::new(-1.0, 1.0),
            Corner::BottomLeft => Vec2::new(1.0, -1.0),
            Corner::BottomRight => Vec2::NEG_ONE,
        };
        let first = self.vertices.len() as u32;
        for ring in 0..=OUT {
            let t = ring as f32 / OUT as f32;
            let left = 1.0 - t * t * (3.0 - 2.0 * t);
            for step in 0..=AROUND {
                let turn = TAU * 0.25 * step as f32 / AROUND as f32;
                self.vertex(from + Vec2::from_angle(turn).max(Vec2::ZERO) * reach * t * way, ink, left);
            }
        }
        for ring in 0..OUT {
            for step in 0..AROUND {
                let at = first + ring * (AROUND + 1) + step;
                self.quad(at, at + 1, at + AROUND + 2, at + AROUND + 1);
            }
        }
    }

    /// Writes a line of text, the tops of its capitals at `at`, and says how long it was.
    pub fn text(&mut self, at: Vec2, text: &str, style: &Style) -> f32 {
        let long = measure(text, style).x;
        if !sound(at) || !(style.size > 0.0 && style.size < FAR && long.is_finite() && style.weight > 0.0) {
            return 0.0;
        }
        let left = match style.align {
            Align::Left => 0.0,
            Align::Middle => long * 0.5,
            Align::Right => long,
        };
        let from = at - Vec2::new(left, 0.0);
        // The edge under every letter first, or one letter's would lie on the last.
        if style.edge > 0.0 {
            self.write(from, text, style, style.weight + style.edge * 2.0, style.edge_ink);
        }
        self.write(from, text, style, style.weight, style.ink);
        long
    }

    fn write(&mut self, from: Vec2, text: &str, style: &Style, pen: f32, ink: Ink) {
        let large = style.size > self.pixel * 60.0;
        let mut across = from.x;
        let mut before = None;
        for c in text.chars() {
            across -= tuck(before, c, style);
            before = Some(c);
            let start = across;
            across += room(c, style) + style.spacing;
            if c == ' ' {
                continue;
            }
            let (letter, part) = match shape(c, style.font, large) {
                Some(found) => found,
                None => {
                    if !self.unknown.contains(&c) {
                        self.unknown.push(c);
                    }
                    let grid = grid(style, style.size);
                    let at = Vec2::new(start, from.y) + Vec2::splat(style.weight * 0.5);
                    let far = at + grid * Vec2::new(8.0, 12.0);
                    self.path(&[at, Vec2::new(far.x, at.y), far, Vec2::new(at.x, far.y)], true, pen, ink);
                    continue;
                }
            };
            let grid = grid(style, style.size * part);
            let origin = Vec2::new(start, from.y + style.size * (1.0 - part)) + Vec2::splat(style.weight * 0.5);
            let mut points = Vec::new();
            for stroke in &letter.strokes {
                points.clear();
                points.extend(stroke.points.iter().map(|&p| origin + p * grid));
                self.stroke(&points, stroke.closed, pen, stroke.ends, ink);
            }
        }
    }
}

/// The way a compass bearing points on the sheet: nought is up, and it turns clockwise.
pub fn compass(bearing: f32) -> Vec2 {
    let (sin, cos) = bearing.sin_cos();
    Vec2::new(sin, -cos)
}

// ---------------------------------------------------------------------------------------------
// Onto the frame.

const SHADER: &str = "
struct Out { @builtin(position) at: vec4<f32>, @location(0) ink: vec4<f32> }

@vertex
fn vertex(@location(0) at: vec2<f32>, @location(1) ink: vec4<f32>) -> Out {
    return Out(vec4<f32>(at, 0.0, 1.0), ink);
}

// Inks are given as they are to look; a surface that turns light into that is handed light.
@fragment
fn to_light(in: Out) -> @location(0) vec4<f32> {
    let ink = in.ink.rgb;
    let light = select(pow((ink + 0.055) / 1.055, vec3<f32>(2.4)), ink / 12.92, ink <= vec3<f32>(0.04045));
    return vec4<f32>(light * in.ink.a, in.ink.a);
}

@fragment
fn as_shown(in: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(in.ink.rgb * in.ink.a, in.ink.a);
}
";

/// What the GPU keeps between frames.
struct Press {
    pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    placed: Vec<Vertex>,
}

fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some("readouts"), size, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
}

impl Press {
    fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("readouts"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("readouts"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Unorm8x4],
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if gpu.config.format.is_srgb() { "to_light" } else { "as_shown" }),
                targets: &[Some(wgpu::ColorTargetState {
                    format: gpu.config.format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            vertices: buffer(device, 1 << 20, wgpu::BufferUsages::VERTEX),
            indices: buffer(device, 1 << 20, wgpu::BufferUsages::INDEX),
            placed: Vec::new(),
        }
    }
}

/// Draws the sheet over the frame. Call it from an [`Overlay`](mira::render::Overlay).
pub fn paint(world: &mut World, target: &wgpu::TextureView, canvas: &Canvas) {
    if canvas.indices.is_empty() {
        return;
    }
    if !world.contains_resource::<Press>() {
        let press = Press::new(world.resource::<Gpu>());
        world.insert_resource(press);
    }
    world.resource_scope(|world, press: &mut Press| {
        let gpu = world.resource::<Gpu>();
        let across = Vec2::new(2.0 / canvas.width, -2.0 / canvas.height);
        press.placed.clear();
        press.placed.extend(canvas.vertices.iter().map(|v| Vertex { at: (Vec2::from(v.at) * across + Vec2::new(-1.0, 1.0)).into(), ink: v.ink }));
        let (vertices, indices): (&[u8], &[u8]) = (bytemuck::cast_slice(&press.placed), bytemuck::cast_slice(&canvas.indices));
        if press.vertices.size() < vertices.len() as u64 {
            press.vertices = buffer(&gpu.device, (vertices.len() as u64).next_power_of_two(), wgpu::BufferUsages::VERTEX);
        }
        if press.indices.size() < indices.len() as u64 {
            press.indices = buffer(&gpu.device, (indices.len() as u64).next_power_of_two(), wgpu::BufferUsages::INDEX);
        }
        gpu.queue.write_buffer(&press.vertices, 0, vertices);
        gpu.queue.write_buffer(&press.indices, 0, indices);
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("readouts") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("readouts"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&press.pipeline);
            pass.set_vertex_buffer(0, press.vertices.slice(..));
            pass.set_index_buffer(press.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..canvas.indices.len() as u32, 0, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Ink = [1.0; 4];
    const USUAL: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.:,/-+'!?()#&%°←→↑↓\"_=<>[]·×;*";

    /// The box round everything drawn that can be seen.
    fn extents(canvas: &Canvas) -> (Vec2, Vec2) {
        let seen = canvas.vertices.iter().filter(|v| v.ink[3] > 0).map(|v| Vec2::from(v.at));
        seen.fold((Vec2::MAX, Vec2::MIN), |(low, high), at| (low.min(at), high.max(at)))
    }

    #[test]
    fn a_thousand_units_from_top_to_bottom_whatever_the_window() {
        for (width, height) in [(1280, 720), (2560, 1600), (800, 1000)] {
            let canvas = Canvas::new(width, height);
            assert_eq!(canvas.height, 1000.0);
            assert!((canvas.width / 1000.0 - width as f32 / height as f32).abs() < 1e-4);
            assert!((canvas.pixel * height as f32 - 1000.0).abs() < 1e-2);
        }
    }

    #[test]
    fn a_narrow_window_is_drawn_smaller_to_fit() {
        let mut canvas = Canvas::new(800, 1000);
        canvas.at_least_wide(1200.0);
        assert!((canvas.width - 1200.0).abs() < 0.01 && (canvas.height - 1500.0).abs() < 0.01);
        assert!((canvas.pixel - 1.5).abs() < 1e-4);
        let mut wide = Canvas::new(2560, 720);
        wide.at_least_wide(1200.0);
        assert_eq!(wide.height, 1000.0);
    }

    #[test]
    fn text_is_measured_as_it_is_drawn() {
        for style in [Style::plain(40.0, WHITE), Style::broad(90.0, WHITE)] {
            for text in ["H", "HEH", "BED 80", "8", "DOOR", "PATH", "LAYERED"] {
                let mut canvas = Canvas::new(2000, 1000);
                let at = Vec2::new(100.0, 200.0);
                let long = canvas.text(at, text, &style);
                let (low, high) = extents(&canvas);
                let size = measure(text, &style);
                assert_eq!(long, size.x);
                let off = (low - at).abs().max((high - at - size).abs());
                assert!(off.max_element() < 1.0, "{text:?} is out by {off} in {:?}", style.font);
            }
        }
    }

    #[test]
    fn no_letter_leaves_the_room_measured_for_it() {
        let mut out = Vec::new();
        for style in [Style::plain(100.0, WHITE), Style::broad(100.0, WHITE)] {
            for shape in USUAL.chars() {
                let mut canvas = Canvas::new(1000, 1000);
                canvas.text(Vec2::new(300.0, 300.0), &shape.to_string(), &style);
                let (low, high) = extents(&canvas);
                let size = measure(&shape.to_string(), &style);
                // A tail may hang below the line, but not into the next.
                let kept = low.x > 296.5 && high.x < 303.5 + size.x && low.y > 296.5 && high.y < 300.0 + size.y * 1.45;
                if !kept {
                    out.push(format!("{shape} {:?}: {} to {}, room {}", style.font, low - 300.0, high - 300.0, size));
                }
            }
        }
        assert!(out.is_empty(), "{}", out.join("\n"));
    }

    #[test]
    fn text_sits_by_the_side_it_is_set_to() {
        let mut style = Style::plain(30.0, WHITE);
        for (align, side) in [(Align::Left, 0.0), (Align::Middle, 0.5), (Align::Right, 1.0)] {
            style.align = align;
            let mut canvas = Canvas::new(1000, 1000);
            let long = canvas.text(Vec2::new(500.0, 500.0), "HH", &style);
            let (low, _) = extents(&canvas);
            assert!((low.x - (500.0 - side * long)).abs() < 1.0);
        }
    }

    #[test]
    fn every_usual_character_has_a_shape_in_both_fonts() {
        for font in [Font::Plain, Font::Broad] {
            for shape in USUAL.chars() {
                assert!(has_shape(shape, font), "{shape:?} in {font:?}");
                let mut canvas = Canvas::new(1000, 1000);
                canvas.text(Vec2::splat(500.0), &shape.to_string(), &Style { font, ..Style::plain(50.0, WHITE) });
                assert!(!canvas.vertices.is_empty(), "{shape:?} in {font:?} draws nothing");
            }
        }
        // One without says so, and is still seen to be there.
        let mut canvas = Canvas::new(1000, 1000);
        canvas.text(Vec2::splat(500.0), "é", &Style::plain(50.0, WHITE));
        assert_eq!(canvas.unknown, ['é']);
        assert!(!canvas.vertices.is_empty());
    }

    #[test]
    fn a_line_is_as_thick_as_asked_with_a_pixel_of_softness() {
        let mut canvas = Canvas::new(1000, 1000);
        canvas.line(Vec2::new(100.0, 500.0), Vec2::new(300.0, 500.0), 10.0, WHITE);
        let all = canvas.vertices.iter().map(|v| v.at[1]).fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
        assert!((all.1 - all.0 - 11.0).abs() < 0.01, "{all:?}");
        let (low, high) = extents(&canvas);
        assert!((high.y - low.y - 9.0).abs() < 0.01, "{low} {high}");
    }

    #[test]
    fn a_line_thinner_than_a_pixel_is_a_fainter_pixel() {
        let mut canvas = Canvas::new(1000, 1000);
        canvas.line(Vec2::new(100.0, 500.0), Vec2::new(300.0, 500.0), 0.5, WHITE);
        let strongest = canvas.vertices.iter().map(|v| v.ink[3]).max().unwrap();
        assert!((100..=155).contains(&strongest), "{strongest}");
    }

    #[test]
    fn what_is_not_a_number_is_not_drawn() {
        let mut canvas = Canvas::new(1000, 1000);
        let bad = Vec2::new(f32::NAN, 3.0);
        canvas.line(bad, Vec2::ONE, 1.0, WHITE);
        canvas.path(&[Vec2::ZERO, bad, Vec2::ONE], true, f32::INFINITY, WHITE);
        canvas.fill(bad, Vec2::ONE, 1.0, WHITE);
        canvas.fill(Vec2::ZERO, Vec2::ONE, f32::NAN, WHITE);
        canvas.text(bad, "AB", &Style::plain(10.0, WHITE));
        canvas.text(Vec2::ZERO, "AB", &Style::plain(f32::NAN, WHITE));
        assert!(canvas.vertices.iter().all(|v| v.at[0].is_finite() && v.at[1].is_finite()));
    }
}
