//! What is written on the screen: where one is, and what a key would do. It fades away when
//! there is nothing to say.

use armature_render::{Color, Fonts, Point, Rect, Renderer, Scene, Size, SurfaceTarget, TextLayout, TextStyle, TextSystem};
use mira::{
    prelude::*,
    render::{Gpu, Overlays},
};

use crate::fingers::{Button, Fingers, REACH};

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
    pub figures: Vec<String>,
}

/// What is on the screen, laid out.
#[derive(Default)]
struct Page {
    laid: Vec<(TextLayout, Point, Color)>,
    boxes: Vec<(Rect, Color, Option<Color>)>,
}

const PALE: Color = Color::rgb(0.95, 0.93, 0.88);
const DIM: Color = Color::rgb(0.74, 0.71, 0.65);
const BRASS: Color = Color::rgb(0.93, 0.74, 0.44);

fn style(size: f32, weight: u16, spaced: f32) -> TextStyle {
    TextStyle { size, weight, letter_spacing: spaced, ..Default::default() }
}

/// Where one of the desk's cards is on a screen of this size.
pub fn card(i: usize, count: usize, all: Vec2) -> (Vec2, Vec2) {
    let (count, gap) = (count as f32, 12.0);
    let wide = ((all.x - 80.0) / count - 12.0).clamp(120.0, 236.0);
    let left = (all.x - (count * (wide + gap) - gap)) * 0.5;
    (Vec2::new(left + i as f32 * (wide + gap), all.y - 158.0), Vec2::new(wide, 82.0))
}

impl Page {
    fn lay(cx: &mut TextSystem, all: Size, words: &Words, thumbs: bool) -> Self {
        let (mut page, middle) = (Self::default(), all.w * 0.5);
        let mut put = |cx: &mut TextSystem, text: &str, style: TextStyle, at: (f32, f32), across: f32, color: Color| {
            let layout = cx.layout(text, &style, None);
            let size = layout.size();
            page.laid.push((layout, Point::new((at.0 - size.w * across).round(), at.1.round()), color));
            size
        };
        if let Some(waiting) = &words.waiting {
            put(cx, "PARALLAX", style(40.0, 300, 18.0), (middle + 9.0, all.h * 0.43), 0.5, PALE);
            put(cx, waiting, style(14.0, 400, 0.4), (middle, all.h * 0.43 + 66.0), 0.5, DIM);
        }
        if words.shown > 0.01 {
            // Clear of the walking thumb.
            let y = if thumbs { 44.0 } else { all.h - 184.0 };
            put(cx, &words.title[0], style(38.0, 300, 1.5), (56.0, y), 0.0, PALE.with_alpha(words.shown));
            put(cx, &words.title[1], style(16.0, 400, 0.6), (58.0, y + 54.0), 0.0, BRASS.with_alpha(words.shown));
        }
        if words.hinted > 0.01 && !words.hint.is_empty() {
            put(cx, &words.hint, style(15.0, 500, 0.3), (middle, all.h - 46.0), 0.5, PALE.with_alpha(words.hinted * 0.92));
        }
        if !words.cards.is_empty() {
            for (i, (place, time)) in words.cards.iter().enumerate() {
                let (Vec2 { x, y: top }, Vec2 { x: wide, .. }) = card(i, words.cards.len(), Vec2::new(all.w, all.h));
                let on = i == words.chosen;
                page.boxes.push((Rect::new(x, top, wide, 82.0), Color::rgba(0.03, 0.028, 0.025, if on { 0.72 } else { 0.42 }), on.then_some(BRASS)));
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
            page.boxes.push((Rect::new(x - 5.0, y - 5.0, 10.0, 10.0), Color::rgba(0.03, 0.028, 0.025, 0.5 * shown), Some(BRASS.with_alpha(*shown))));
            put(cx, far, style(12.5, 600, 0.2), (x, y + 9.0), 0.5, PALE.with_alpha(0.9 * shown));
        }
        for (i, line) in words.figures.iter().enumerate() {
            let (size, alpha) = if i == 0 { (12.0, 0.85) } else { (9.5, 0.7) };
            put(cx, line, style(size, 500, 0.0), (20.0, 16.0 + i as f32 * 15.0), 0.0, PALE.with_alpha(alpha));
        }
        page
    }

    fn draw(&self, scene: &mut Scene) {
        for (rect, fill, edge) in &self.boxes {
            scene.fill(*rect, 8.0, *fill, edge.map(|c| (1.0, c)));
        }
        for (layout, at, color) in &self.laid {
            // A soft dark edge, so that it reads on snow as well as at night.
            for (dx, dy) in [(0.0, 1.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 2.0)] {
                scene.text(layout, Point::new(at.x + dx, at.y + dy), Color::rgba(0.0, 0.0, 0.0, 0.22 * color.a));
            }
            scene.text(layout, *at, *color);
        }
    }
}

/// The buttons and the walking thumb's ring, where the game is played with fingers.
fn round(cx: &mut TextSystem, scene: &mut Scene, all: Size, fingers: &Fingers, walks: bool) {
    let mut ring = |at: Vec2, r: f32, fill: Color, edge: Color| scene.fill(Rect::new(at.x - r, at.y - r, 2.0 * r, 2.0 * r), r, fill, Some((1.5, edge)));
    if walks {
        let (from, to) = fingers.stick.unwrap_or((Vec2::splat(104.0).with_y(all.h - 104.0), Vec2::splat(104.0).with_y(all.h - 104.0)));
        let shown = if fingers.stick.is_some() { 1.0 } else { 0.55 };
        ring(from, REACH, Color::rgba(0.03, 0.028, 0.025, 0.22 * shown), if fingers.run { BRASS } else { PALE.with_alpha(0.5 * shown) });
        ring(from + (to - from).clamp_length_max(REACH + 14.0), 22.0, PALE.with_alpha(0.28 * shown), PALE.with_alpha(0.7 * shown));
    }
    for Button { at, wide, down, .. } in &fingers.buttons {
        ring(*at, *wide, Color::rgba(0.03, 0.028, 0.025, if *down { 0.72 } else { 0.4 }), if *down { BRASS } else { PALE.with_alpha(0.55) });
    }
    for Button { says, at, down, .. } in &fingers.buttons {
        let layout = cx.layout(says, &style(12.0, 600, 0.6), None);
        let size = layout.size();
        scene.text(&layout, Point::new((at.x - size.w * 0.5).round(), (at.y - size.h * 0.5).round()), if *down { BRASS } else { PALE });
    }
}

/// How many pixels there are to one of the lengths the words are measured in, and the screen's size in those.
pub fn measure(world: &World) -> Option<(f32, Vec2)> {
    let window = world.get_resource::<Window>()?;
    let scale = window.handle().scale_factor() as f32;
    Some((scale, window.size().as_vec2() / scale))
}

/// What draws it. Text that has been laid out is shared within the thread it was laid out on.
struct Pen(Renderer);

pub fn plugin(app: &mut App) {
    app.world.init_resource::<Overlays>();
    app.world.resource_mut::<Overlays>().0.push(draw);
}

fn draw(world: &mut World, target: &wgpu::TextureView) {
    let scale = measure(world).map_or(1.0, |(scale, _)| scale);
    if !world.contains_resource::<Pen>() {
        let gpu = world.resource::<Gpu>();
        let pen = Pen(Renderer::new(gpu.device.clone(), gpu.queue.clone(), fonts()));
        world.insert_resource(pen);
        world.pin_to_main_thread::<Pen>();
    }
    let mut pen = world.remove_resource::<Pen>().expect("made just above");
    let gpu = world.resource::<Gpu>();
    let (format, width, height) = (gpu.config.format, gpu.config.width, gpu.config.height);
    let all = Size::new(width as f32 / scale, height as f32 / scale);
    let words = world.resource::<Words>();
    let mut scene = Scene::new(Color::rgba(0.0, 0.0, 0.0, 0.0));
    Page::lay(pen.0.text(), all, words, world.contains_resource::<Fingers>()).draw(&mut scene);
    if let Some(fingers) = world.get_resource::<Fingers>().filter(|_| words.waiting.is_none()) {
        round(pen.0.text(), &mut scene, all, fingers, words.cards.is_empty());
    }
    pen.0.render_over(&scene, target, SurfaceTarget { format, unpremultiply: false }, width, height, scale);
    world.insert_resource(pen);
}

/// The system's own. On Android nothing finds those by itself, and without one no word can be written.
fn fonts() -> Fonts {
    let mut fonts = Fonts::system();
    if cfg!(target_os = "android") {
        match std::fs::read("/system/fonts/Roboto-Regular.ttf") {
            Ok(face) => {
                fonts.data.push(face.into());
                fonts.sans = "Roboto".into();
            }
            Err(err) => log::error!("no Roboto to write with: {err}"),
        }
    }
    fonts
}
