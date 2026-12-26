//! What is written on the screen: where one is, and what a key would do. It fades away when
//! there is nothing to say.

use mira::ecs::World;
use mira_ui::armature::{App, Color, Cx, DrawCx, Element, Fonts, Limits, Point, Rect, Size, TextLayout, TextStyle, Widget};

/// What there is to say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    /// The place and the time, large, and how much they show.
    pub title: [String; 2],
    pub shown: f32,
    /// One line at the foot of the screen, and how much it shows.
    pub hint: String,
    pub hinted: f32,
    /// The chart desk's cards, one for each world, and which is chosen: name, time, and
    /// whether the late one.
    pub cards: Vec<(String, String)>,
    pub chosen: usize,
    /// The monitor's figures while the ship is flown.
    pub gauge: Vec<(&'static str, String)>,
    /// Where the ship is on the screen, from its top left corner to 1, 1, how far off, and how much that
    /// shows.
    pub ship: Option<(f32, f32, String, f32)>,
    /// While it is all being made.
    pub waiting: Option<String>,
    /// Frames a second and so on, when asked for.
    pub figures: Option<String>,
}

#[derive(Default)]
pub struct Hud {
    pub words: Words,
}

#[derive(Clone)]
pub enum Never {}

struct Page {
    words: Words,
    laid: Vec<(TextLayout, Point, Color)>,
    boxes: Vec<(Rect, Color, Option<Color>)>,
}

const PALE: Color = Color::rgb(0.95, 0.93, 0.88);
const DIM: Color = Color::rgb(0.74, 0.71, 0.65);
const BRASS: Color = Color::rgb(0.93, 0.74, 0.44);

fn style(size: f32, weight: u16, spaced: f32) -> TextStyle {
    TextStyle { size, weight, letter_spacing: spaced, ..Default::default() }
}

impl<M> Widget<M> for Page {
    fn layout(&mut self, cx: &mut Cx, limits: Limits) -> Size {
        let all = limits.max;
        let (words, middle) = (self.words.clone(), all.w * 0.5);
        self.laid.clear();
        self.boxes.clear();
        let mut put = |cx: &mut Cx, text: &str, style: TextStyle, at: (f32, f32), across: f32, color: Color| {
            let layout = cx.text().layout(text, &style, None);
            let size = layout.size();
            self.laid.push((layout, Point::new((at.0 - size.w * across).round(), at.1.round()), color));
            size
        };
        if let Some(waiting) = &words.waiting {
            put(cx, "PARALLAX", style(40.0, 300, 18.0), (middle + 9.0, all.h * 0.43), 0.5, PALE);
            put(cx, waiting, style(14.0, 400, 0.4), (middle, all.h * 0.43 + 66.0), 0.5, DIM);
        }
        if words.shown > 0.01 {
            let y = all.h - 184.0;
            put(cx, &words.title[0], style(38.0, 300, 1.5), (56.0, y), 0.0, PALE.with_alpha(words.shown));
            put(cx, &words.title[1], style(16.0, 400, 0.6), (58.0, y + 54.0), 0.0, BRASS.with_alpha(words.shown));
        }
        if words.hinted > 0.01 && !words.hint.is_empty() {
            put(cx, &words.hint, style(15.0, 500, 0.3), (middle, all.h - 46.0), 0.5, PALE.with_alpha(words.hinted * 0.92));
        }
        if !words.cards.is_empty() {
            let count = words.cards.len() as f32;
            let (wide, gap) = (((all.w - 80.0) / count - 12.0).clamp(120.0, 236.0), 12.0);
            let left = middle - (count * (wide + gap) - gap) * 0.5;
            let top = all.h - 158.0;
            for (i, (place, time)) in words.cards.iter().enumerate() {
                let x = left + i as f32 * (wide + gap);
                let on = i == words.chosen;
                self.boxes.push((Rect::new(x, top, wide, 82.0), Color::rgba(0.03, 0.028, 0.025, if on { 0.72 } else { 0.42 }), on.then_some(BRASS)));
                put(cx, place, style(15.0, 600, 0.1), (x + 16.0, top + 17.0), 0.0, if on { PALE } else { DIM });
                put(cx, time, style(12.5, 400, 0.1), (x + 16.0, top + 43.0), 0.0, if on { BRASS } else { DIM.with_alpha(0.75) });
            }
        }
        let across = 190.0;
        for (i, (name, figure)) in words.gauge.iter().enumerate() {
            let x = middle + (i as f32 - (words.gauge.len() as f32 - 1.0) * 0.5) * across;
            put(cx, name, style(11.0, 600, 2.0), (x, all.h - 128.0), 0.5, BRASS.with_alpha(0.9));
            put(cx, figure, style(26.0, 300, 0.5), (x, all.h - 112.0), 0.5, PALE);
        }
        if let Some((x, y, far, shown)) = &words.ship {
            let (x, y) = ((x * all.w).min(all.w - 46.0).max(46.0).round(), (y * all.h).min(all.h - 96.0).max(40.0).round());
            self.boxes.push((Rect::new(x - 5.0, y - 5.0, 10.0, 10.0), Color::rgba(0.03, 0.028, 0.025, 0.5 * shown), Some(BRASS.with_alpha(*shown))));
            put(cx, far, style(12.5, 600, 0.2), (x, y + 9.0), 0.5, PALE.with_alpha(0.9 * shown));
        }
        if let Some(figures) = &words.figures {
            put(cx, figures, style(12.0, 500, 0.0), (20.0, 16.0), 0.0, PALE.with_alpha(0.85));
        }
        all
    }

    fn draw(&self, cx: &mut DrawCx) {
        for (rect, fill, edge) in &self.boxes {
            cx.scene.fill(*rect, 8.0, *fill, edge.map(|c| (1.0, c)));
        }
        for (layout, at, color) in &self.laid {
            // A soft dark edge, so that it reads on snow as well as at night.
            for (dx, dy) in [(0.0, 1.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 2.0)] {
                cx.scene.text(layout, Point::new(at.x + dx, at.y + dy), Color::rgba(0.0, 0.0, 0.0, 0.22 * color.a));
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
        Element::new(Page { words: self.words.clone(), laid: vec![], boxes: vec![] })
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
