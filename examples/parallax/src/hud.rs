//! What is written on the screen: where one is, and what a key would do. It fades away when
//! there is nothing to say.

use armature_render::{Color, Fonts, Point, Rect, Renderer, Scene, Size, SurfaceTarget, TextLayout, TextStyle, TextSystem};
use mira::{
    prelude::*,
    render::{slots, Gpu, Pass, PassContext, RenderFrame, RenderGraph},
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

/// The style, smaller where these words would be wider than there is room for.
fn fitted(cx: &mut TextSystem, text: &str, style: TextStyle, room: f32) -> TextStyle {
    let wide = cx.layout(text, &style, None).size().w;
    if wide > room { TextStyle { size: (style.size * room / wide).max(7.0), ..style } } else { style }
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
            // Clear of the walking thumb, and of the figures.
            let y = if thumbs { 44.0 + 15.0 * words.figures.len() as f32 } else { all.h - 184.0 };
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
                let (named, dated) = (fitted(cx, place, style(15.0, 600, 0.1), wide - 28.0), fitted(cx, time, style(12.5, 400, 0.1), wide - 28.0));
                put(cx, place, named, (x + 16.0, top + 17.0), 0.0, if on { PALE } else { DIM });
                put(cx, time, dated, (x + 16.0, top + 43.0), 0.0, if on { BRASS } else { DIM.with_alpha(0.75) });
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
fn round(cx: &mut TextSystem, scene: &mut Scene, all: Size, (buttons, stick, run): (&[Button], Option<(Vec2, Vec2)>, bool), walks: bool) {
    let mut ring = |at: Vec2, r: f32, fill: Color, edge: Color| scene.fill(Rect::new(at.x - r, at.y - r, 2.0 * r, 2.0 * r), r, fill, Some((1.5, edge)));
    if walks {
        let (from, to) = stick.unwrap_or((Vec2::splat(104.0).with_y(all.h - 104.0), Vec2::splat(104.0).with_y(all.h - 104.0)));
        let shown = if stick.is_some() { 1.0 } else { 0.55 };
        ring(from, REACH, Color::rgba(0.03, 0.028, 0.025, 0.22 * shown), if run { BRASS } else { PALE.with_alpha(0.5 * shown) });
        ring(from + (to - from).clamp_length_max(REACH + 14.0), 22.0, PALE.with_alpha(0.28 * shown), PALE.with_alpha(0.7 * shown));
    }
    for Button { at, wide, down, .. } in buttons {
        ring(*at, *wide, Color::rgba(0.03, 0.028, 0.025, if *down { 0.72 } else { 0.4 }), if *down { BRASS } else { PALE.with_alpha(0.55) });
    }
    for Button { says, at, down, .. } in buttons {
        let layout = cx.layout(says, &style(12.0, 600, 0.6), None);
        let size = layout.size();
        scene.text(&layout, Point::new((at.x - size.w * 0.5).round(), (at.y - size.h * 0.5).round()), if *down { BRASS } else { PALE });
    }
}

/// How many of a frame's own pixels there are to one of the lengths the words are measured in, where
/// frames are made smaller than the window and stretched over it: what is written is as large on the
/// screen whatever a frame's size is, and a button is drawn where a finger finds it.
fn on_a_frame(frame: f32, window: f32, scale: f32) -> f32 {
    if window > 0.0 { scale * frame / window } else { scale }
}

/// How many pixels there are to one of the lengths the words are measured in, and the screen's size in those.
pub fn measure(world: &World) -> Option<(f32, Vec2)> {
    let window = world.get_resource::<Window>()?;
    let scale = window.handle().scale_factor() as f32;
    Some((scale, window.size().as_vec2() / scale))
}

/// What draws it. Text that has been laid out is shared within the thread it was laid out on.
struct Pen {
    renderer: Renderer,
    /// What is written, on nothing: made anew when it says something else, and laid over each frame.
    sheet: Option<Sheet>,
    over: wgpu::RenderPipeline,
}

/// What a sheet says, by which it is known whether another is wanted.
#[derive(Clone, PartialEq)]
struct Said {
    words: Words,
    fingers: Option<(Vec<Button>, Option<(Vec2, Vec2)>, bool)>,
    size: (u32, u32),
    scale: f32,
}

struct Sheet {
    said: Said,
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
}

const OVER: &str = "
@group(0) @binding(0) var sheet: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(sheet, vec2<i32>(at.xy), 0);
}
";

pub fn plugin(app: &mut App) {
    // In place of the engine's own pass of that name. That one has what is drawn over a frame sent to
    // the card by itself, after the frame, and a phone's driver may stand waiting between the two.
    app.world.resource_mut::<RenderGraph>().add(Pass::new("overlays", draw).reads(&[slots::FRAME]).writes(&[slots::FRAME]));
}

impl Pen {
    fn new(gpu: &Gpu) -> Self {
        let shader = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("words"), source: wgpu::ShaderSource::Wgsl(OVER.into()) });
        let over = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("words"),
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: gpu.config.format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { renderer: Renderer::new(gpu.device.clone(), gpu.queue.clone(), fonts()), sheet: None, over }
    }

    /// Writes it out, unless that is what the sheet says already.
    fn write(&mut self, gpu: &Gpu, said: Said) {
        if self.sheet.as_ref().is_some_and(|sheet| sheet.said == said) {
            return;
        }
        let (size, format) = (said.size, gpu.config.format);
        let (view, group) = match self.sheet.take().filter(|sheet| sheet.said.size == size) {
            Some(sheet) => (sheet.view, sheet.group),
            None => {
                let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("words"),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let view = texture.create_view(&Default::default());
                let entries = [wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }];
                let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("words"), layout: &self.over.get_bind_group_layout(0), entries: &entries });
                (view, group)
            }
        };
        let all = Size::new(size.0 as f32 / said.scale, size.1 as f32 / said.scale);
        let mut scene = Scene::new(Color::rgba(0.0, 0.0, 0.0, 0.0));
        Page::lay(self.renderer.text(), all, &said.words, said.fingers.is_some()).draw(&mut scene);
        if let Some((buttons, stick, run)) = said.fingers.as_ref().filter(|_| said.words.waiting.is_none()) {
            round(self.renderer.text(), &mut scene, all, (buttons, *stick, *run), said.words.cards.is_empty());
        }
        self.renderer.render(&scene, &view, SurfaceTarget { format, unpremultiply: false }, size.0, size.1, said.scale);
        self.sheet = Some(Sheet { said, view, group });
    }
}

fn draw(world: &mut World, cx: &mut PassContext) {
    // Not on the picture of the desk's monitor.
    if world.resource::<RenderFrame>().is_beside() {
        return;
    }
    let window = measure(world);
    if !world.contains_resource::<Pen>() {
        let pen = Pen::new(world.resource::<Gpu>());
        world.insert_resource(pen);
        world.pin_to_main_thread::<Pen>();
    }
    let mut pen = world.remove_resource::<Pen>().expect("made just above");
    let gpu = world.resource::<Gpu>();
    let size = (gpu.config.width, gpu.config.height);
    let scale = window.map_or(1.0, |(scale, all)| on_a_frame(size.0 as f32, all.x * scale, scale));
    let fingers = world.get_resource::<Fingers>().map(|fingers| (fingers.buttons.clone(), fingers.stick, fingers.run));
    pen.write(gpu, Said { words: world.resource::<Words>().clone(), fingers, size, scale });
    if let Some(sheet) = &pen.sheet {
        let view = cx.view(slots::FRAME).clone();
        let mut pass = cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("words"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            ..Default::default()
        });
        pass.set_pipeline(&pen.over);
        pass.set_bind_group(0, &sheet.group, &[]);
        pass.draw(0..3, 0..1);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone's frames are made smaller than its screen and stretched over it. A button at the right
    /// edge went off it, with the words laid out by the frame and the buttons by the screen.
    #[test]
    fn the_whole_screen_is_the_same_lengths_across_whatever_a_frame_is_made_at() {
        let (screen, scale) = (Vec2::new(2243.0, 1080.0), 2.4375);
        for part in [1.0, 0.66, 0.25] {
            let frame = (screen * part).round();
            let across = frame.x / on_a_frame(frame.x, screen.x, scale);
            assert!((across - screen.x / scale).abs() < 0.1, "{part}: {across}");
        }
        assert_eq!(on_a_frame(800.0, 0.0, 2.0), 2.0, "a window of no width");
    }

    #[test]
    fn what_a_desks_card_says_stays_on_it() {
        let mut cx = TextSystem::new(fonts());
        let words = Words { cards: vec![("Ansa, moon of Orrin".into(), "Five billion years on".into()); 4], ..Default::default() };
        for wide in [560.0, 920.0, 1440.0] {
            let all = Size::new(wide, 443.0);
            let page = Page::lay(&mut cx, all, &words, true);
            for (i, (layout, at, _)) in page.laid.iter().enumerate() {
                let (left, size) = card(i / 2, 4, Vec2::new(all.w, all.h));
                assert!(at.x >= left.x && at.x + layout.size().w <= left.x + size.x, "{wide}: {} to {} on {} to {}", at.x, at.x + layout.size().w, left.x, left.x + size.x);
            }
        }
    }
}
