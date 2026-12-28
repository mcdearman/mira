//! What is written on the screen: the keys, once, at the start; what E would do, near the car;
//! and in the tour, what each part shows.

use mira::ecs::World;
use mira_ui::armature::{App, Color, Cx, DrawCx, Element, Fonts, Limits, Point, Size, TextLayout, TextStyle, Widget};

/// What there is to say. A resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    /// The keys, and how much they show (they fade after a while).
    pub keys: Vec<String>,
    pub keyed: f32,
    /// A line at the foot of the screen, and how much it shows.
    pub hint: String,
    pub hinted: f32,
    /// What the tour is showing, and how much.
    pub caption: String,
    pub captioned: f32,
}

/// The keys, as they are shown.
pub const KEYS: [&str; 7] = [
    "W A S D  walk      Shift  run      Space  jump      mouse  look (click to take it)",
    "E  get into the car, or out of it",
    "W S  drive and brake      A D  steer      Space  handbrake",
    "B  set off the barrels",
    "K  knock down whoever is nearest",
    "F2  save a picture",
    "Esc  let go of the mouse, and again to leave",
];

#[derive(Default)]
pub struct Hud {
    pub words: Words,
}

#[derive(Clone)]
pub enum Never {}

struct Page {
    words: Words,
    laid: Vec<(TextLayout, Point, Color)>,
}

const PALE: Color = Color::rgb(0.96, 0.95, 0.9);
const WARM: Color = Color::rgb(0.98, 0.8, 0.5);

fn style(size: f32, weight: u16) -> TextStyle {
    TextStyle { size, weight, letter_spacing: 0.3, ..Default::default() }
}

impl<M> Widget<M> for Page {
    fn layout(&mut self, cx: &mut Cx, limits: Limits) -> Size {
        let all = limits.max;
        let words = self.words.clone();
        self.laid.clear();
        let mut put = |cx: &mut Cx, text: &str, style: TextStyle, at: (f32, f32), across: f32, color: Color| {
            let layout = cx.text().layout(text, &style, None);
            let width = layout.size().w;
            self.laid.push((layout, Point::new((at.0 - width * across).round(), at.1.round()), color));
        };
        if words.keyed > 0.01 {
            put(cx, "PHYSICS YARD", style(22.0, 600), (40.0, 34.0), 0.0, WARM.with_alpha(words.keyed));
            for (n, line) in words.keys.iter().enumerate() {
                put(cx, line, style(15.0, 500), (40.0, 72.0 + n as f32 * 24.0), 0.0, PALE.with_alpha(words.keyed * 0.95));
            }
        }
        if words.hinted > 0.01 && !words.hint.is_empty() {
            put(cx, &words.hint, style(17.0, 600), (all.w * 0.5, all.h - 64.0), 0.5, PALE.with_alpha(words.hinted));
        }
        if words.captioned > 0.01 && !words.caption.is_empty() {
            put(cx, &words.caption, style(20.0, 500), (56.0, all.h - 70.0), 0.0, PALE.with_alpha(words.captioned * 0.95));
        }
        all
    }

    fn draw(&self, cx: &mut DrawCx) {
        for (layout, at, color) in &self.laid {
            // A soft dark edge, so that it reads on a pale sky.
            for (dx, dy) in [(0.0, 1.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 2.0)] {
                cx.scene.text(layout, Point::new(at.x + dx, at.y + dy), Color::rgba(0.0, 0.0, 0.0, 0.3 * color.a));
            }
            cx.scene.text(layout, *at, *color);
        }
    }
}

impl App for Hud {
    type Message = Never;

    fn update(&mut self, message: Never) {
        match message {}
    }

    fn view(&self) -> Element<Never> {
        Element::new(Page { words: self.words.clone(), laid: vec![] })
    }

    fn fonts(&self) -> Fonts {
        mira_ui::system_fonts()
    }
}

/// Brings the words in from the game.
pub fn read(world: &World, hud: &mut Hud) {
    if let Some(words) = world.get_resource::<Words>() {
        if hud.words != *words {
            hud.words = words.clone();
        }
    }
}
