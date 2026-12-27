//! The pictures a sky is shown by, and when each is painted.
//!
//! Two of them are on the card at a time. What is seen goes from the one to the other as the
//! time the second was painted for comes round, so that the sky is always on its way somewhere
//! and never waits for a picture or jumps to one. The clouds of each are looked up where the
//! wind has since carried them, so that both have them in the same place all the while.
//!
//! A picture is painted a row at a time on the threads that work in the background. How fine
//! it is goes by how soon the next is wanted and how long the last one took: a slow machine or
//! a short day gets coarser ones, and never a frame that waits. When a setting is changed a
//! small one is painted first, which takes less than a tenth of a second, and a fine one after it.

use std::{
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::Sender,
        Arc, Mutex, OnceLock,
    },
    time::Instant,
};

use glam::{Quat, Vec2, Vec3, Vec4};
use half::f16;
use wgpu::util::DeviceExt;

use super::{
    super::environment::{harmonics, uv_to_direction},
    air::Air,
    canvas::{Canvas, Lamp},
    look::Look,
};
use crate::ecs::Pool;

/// How wide a picture is at its finest, the coarsest that is shown for long, and the first there
/// is, before it is known how long one takes. While a setting is being changed they are as wide
/// as the coarsest, where that takes no longer than this many seconds.
pub(crate) const FULL: u32 = 2_048;
const LEAST: u32 = 512;
const QUICK: u32 = 256;
const SOON: f64 = 0.2;
/// How many sizes the finest is on the card at, each half the last.
pub(crate) const LEVELS: u32 = 9;

/// How far the sun goes from one picture to the next, in hours: a degree and a half of its way.
const STEP: f64 = 0.1;
/// How far the wind carries the clouds from one to the next, in metres: four degrees overhead.
const DRIFT: f64 = 100.0;
/// And the longest one is left, in seconds.
const LONGEST: f64 = 60.0;
/// How long a change of the settings takes to show.
const CHANGE: f64 = 0.25;

/// The time a picture is of: the hour, and how far the wind has carried the clouds, in metres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Moment {
    pub hour: f64,
    pub carried: f64,
}

impl Moment {
    /// How many hours later another is, the nearer way round the day.
    fn hours_to(&self, other: &Self) -> f64 {
        (other.hour - self.hour + 12.0).rem_euclid(24.0) - 12.0
    }

    fn after(&self, seconds: f64, pace: Pace) -> Self {
        Self { hour: (self.hour + pace.hours * seconds).rem_euclid(24.0), carried: self.carried + pace.metres * seconds }
    }
}

/// How fast both go on, a second by the clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Pace {
    pub hours: f64,
    pub metres: f64,
}

impl Pace {
    fn stands(&self) -> bool {
        self.hours == 0.0 && self.metres == 0.0
    }

    /// How long one picture is good for.
    fn lasts(&self) -> f64 {
        (STEP / self.hours.abs().max(1e-9)).min(DRIFT / self.metres.abs().max(1e-9)).min(LONGEST)
    }
}

/// A picture to be painted.
#[derive(Clone)]
pub(super) struct Order {
    number: u64,
    pub look: Look,
    pub moment: Moment,
    pub width: u32,
    /// Whether it is only to be seen until there is a finer one.
    quick: bool,
    /// Whether it is of a time to come, for a day that goes by.
    ahead: bool,
    /// The air of the last one, which is worked out already if it is the same.
    pub air: Option<Arc<Air>>,
}

/// One that is done.
pub(super) struct Picture {
    number: u64,
    pub look: Look,
    pub moment: Moment,
    width: u32,
    quick: bool,
    ahead: bool,
    sheet: Sheet,
    pub sh: [Vec3; 9],
    pub air: Arc<Air>,
    /// How much of the sun's light and the moon's comes through the clouds before them.
    pub open: [f32; 2],
    /// Seconds each of its pixels took, by the clock.
    cost: f64,
}

impl Picture {
    /// How many times it is halved from the finest there is.
    pub fn floor(&self) -> u32 {
        (FULL / self.width).ilog2()
    }

    pub fn put(&self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture, layer: u32) {
        self.sheet.put(encoder, texture, layer);
    }
}

/// The colours of a picture in all its sizes, the largest first.
pub(super) enum Sheet {
    /// Where there is no card, which only tests are without.
    #[cfg_attr(not(test), allow(dead_code))]
    Kept(Vec<Vec<[f16; 4]>>),
    /// In what the card copies them from, which is let go once it has.
    Sent(Mutex<Option<wgpu::Buffer>>),
}

impl Sheet {
    /// Halves a picture down to eight wide, handing each size to `see` with how wide it is.
    pub fn new(mut now: Vec<Vec4>, mut wide: usize, device: Option<&wgpu::Device>, mut see: impl FnMut(usize, &[Vec4])) -> Self {
        let mut sizes = Vec::new();
        loop {
            see(wide, &now);
            sizes.push(now.iter().map(|p| p.min(Vec4::splat(60_000.0)).to_array().map(f16::from_f32)).collect::<Vec<_>>());
            if wide <= 8 {
                break;
            }
            let half = wide / 2;
            now = (0..half * half / 2).map(|n| {
                let at = n / half * 2 * wide + n % half * 2;
                (now[at] + now[at + 1] + now[at + wide] + now[at + wide + 1]) * 0.25
            }).collect();
            wide = half;
        }
        let Some(device) = device else { return Self::Kept(sizes) };
        let mut bytes: Vec<u8> = Vec::new();
        for size in sizes {
            let wide = (size.len() * 2).isqrt();
            for row in size.chunks(wide) {
                bytes.extend_from_slice(bytemuck::cast_slice(row));
                bytes.resize(bytes.len() + (row_of(wide as u32) as usize - wide * 8), 0);
            }
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("sky picture"), contents: &bytes, usage: wgpu::BufferUsages::COPY_SRC });
        Self::Sent(Mutex::new(Some(buffer)))
    }

    /// Copies it into a layer of a texture as wide as the finest.
    pub fn put(&self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture, layer: u32) {
        let Self::Sent(buffer) = self else { return };
        let buffer = buffer.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(buffer) = buffer.as_ref() else { return };
        let mut at = 0;
        let bytes = |level: u32| u64::from(row_of(FULL >> level)) * u64::from((FULL / 2) >> level);
        // It begins at whichever size makes the rest of them come out.
        let floor = (0..LEVELS).find(|floor| (*floor..LEVELS).map(bytes).sum::<u64>() == buffer.size()).unwrap_or(LEVELS);
        for level in floor..LEVELS {
            let (width, height) = (FULL >> level, (FULL / 2) >> level);
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo { buffer, layout: wgpu::TexelCopyBufferLayout { offset: at, bytes_per_row: Some(row_of(width)), rows_per_image: Some(height) } },
                wgpu::TexelCopyTextureInfo { texture, mip_level: level, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            );
            at += bytes(level);
        }
    }

    /// It is on the card, and what it was sent in can go.
    pub fn put_away(&self) {
        if let Self::Sent(buffer) = self {
            buffer.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        }
    }
}

/// How many bytes a row takes in a buffer the card copies from.
fn row_of(width: u32) -> u32 {
    (width * 8).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

/// A picture being painted, by whichever threads have the time.
struct Easel {
    order: Order,
    canvas: Canvas,
    air: Arc<Air>,
    began: Instant,
    rows: Vec<OnceLock<Vec<Vec4>>>,
    left: AtomicUsize,
    stop: Arc<AtomicBool>,
    device: Option<wgpu::Device>,
    results: Sender<Picture>,
}

/// Has a picture painted in the background. It stops where it is once `stop` is set, and
/// nothing comes of it.
pub(super) fn paint(order: Order, stop: Arc<AtomicBool>, device: Option<wgpu::Device>, results: Sender<Picture>) {
    Pool::global().spawn(move || {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let air = order.air.clone().filter(|air| air.spec == order.look.air).unwrap_or_else(|| Arc::new(Air::new(order.look.air)));
        let canvas = Canvas::new(order.look.scene(order.moment.hour, order.moment.carried, air.clone()));
        let height = order.width as usize / 2;
        let easel = Arc::new(Easel { order, canvas, air, began: Instant::now(), rows: (0..height).map(|_| OnceLock::new()).collect(), left: AtomicUsize::new(height), stop, device, results });
        for row in 0..height {
            let easel = Arc::clone(&easel);
            Pool::global().spawn(move || easel.row(row));
        }
    });
}

impl Easel {
    fn row(&self, y: usize) {
        if self.stop.load(Ordering::Relaxed) {
            return;
        }
        let width = self.order.width as f32;
        let across = |x: u32| Vec2::new((x as f32 + 0.5) / width, (y as f32 + 0.5) / (width * 0.5));
        let row = (0..self.order.width).map(|x| self.canvas.toward(uv_to_direction(across(x)))).collect();
        let _ = self.rows[y].set(row);
        // Whoever paints the last row does the rest.
        if self.left.fetch_sub(1, Ordering::AcqRel) == 1 {
            // The receiver is gone if the app is shutting down; nothing to do about it.
            let _ = self.results.send(self.done());
        }
    }

    fn done(&self) -> Picture {
        let Order { number, look, moment, width, quick, ahead, .. } = self.order;
        let cost = self.began.elapsed().as_secs_f64() / f64::from(width * width / 2);
        let pixels: Vec<Vec4> = self.rows.iter().filter_map(OnceLock::get).flatten().copied().collect();
        let mut sh = [Vec3::ZERO; 9];
        let sheet = Sheet::new(pixels, width as usize, self.device.as_ref(), |wide, size| {
            if wide == 128 {
                sh = harmonics(128, 64, Quat::IDENTITY, |at| size[at].truncate());
            }
        });
        let open = look.lamps(moment.hour).map(|Lamp { toward, .. }| if toward.y > -0.05 { self.canvas.open(toward) } else { 0.0 });
        Picture { number, look, moment, width, quick, ahead, sheet, sh, air: self.air.clone(), open, cost }
    }
}

/// Part of the way from one light to another as light goes at dusk: by so much of itself at a
/// time. `pbr.wgsl` does the same.
fn between(a: f32, b: f32, part: f32) -> f32 {
    (a.max(1e-7).ln() * (1.0 - part) + b.max(1e-7).ln() * part).exp()
}

/// What is shown, what is to be, and what is being painted.
#[derive(Default)]
pub(super) struct Reel {
    /// The two that are shown, and how far it is from the one to the other, 0 to 1.
    from: Option<Arc<Picture>>,
    to: Option<Arc<Picture>>,
    part: f64,
    /// How many seconds that takes in all.
    takes: f64,
    /// One that waits until then.
    next: Option<Arc<Picture>>,
    asked: Option<(Order, Arc<AtomicBool>)>,
    numbers: u64,
    /// How wide the last fine one was, and what a pixel of it took.
    width: u32,
    cost: f64,
    /// Which of the card's two layers `to` is on, and what is to be put on them.
    layer: u32,
    putting: Vec<(Arc<Picture>, u32)>,
}

/// The two pictures a frame shows, where each is, and how far on it is from one to the other.
pub(super) struct Shown<'a> {
    pub from: &'a Picture,
    pub to: &'a Picture,
    pub layers: [u32; 2],
    pub part: f32,
}

impl Shown<'_> {
    pub fn sh(&self) -> [Vec3; 9] {
        let light = |p: &Picture| p.sh[0].dot(Vec3::new(0.2126, 0.7152, 0.0722)).max(1e-7);
        let (a, b) = (light(self.from), light(self.to));
        let now = between(a, b, self.part);
        std::array::from_fn(|n| (self.from.sh[n] / a).lerp(self.to.sh[n] / b, self.part) * now)
    }

    /// What is left of the sun's light and the moon's on the ground.
    pub fn left(&self, up: [f32; 2]) -> [Vec3; 2] {
        std::array::from_fn(|n| {
            let of = |p: &Picture| p.air.through(0.0, up[n]);
            // The sun's own light gets a little way through the thickest of them.
            of(self.from).lerp(of(self.to), self.part) * (0.03 + 0.97 * (self.from.open[n] * (1.0 - self.part) + self.to.open[n] * self.part))
        })
    }
}

impl Reel {
    pub fn shown(&self) -> Option<Shown<'_>> {
        let (from, to) = (self.from.as_deref()?, self.to.as_deref()?);
        Some(Shown { from, to, layers: [1 - self.layer, self.layer], part: self.part as f32 })
    }

    /// Whether there is nothing new to put there.
    pub fn on_the_card(&self) -> bool {
        self.putting.is_empty()
    }

    /// Puts what is newly shown on the card, in the layers it is looked for on.
    pub fn put(&mut self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) {
        for (picture, layer) in &self.putting {
            picture.put(encoder, texture, *layer);
        }
        for (picture, _) in self.putting.drain(..) {
            picture.sheet.put_away();
        }
    }

    /// Takes in a picture that is done, if it is still wanted.
    pub fn take(&mut self, picture: Picture) {
        if self.asked.take_if(|(order, _)| order.number == picture.number).is_none() {
            return;
        }
        self.cost = picture.cost;
        if !picture.quick {
            self.width = picture.width;
        }
        self.next = Some(Arc::new(picture));
    }

    /// How many seconds one this wide takes, going by the last.
    fn takes_to_paint(&self, width: u32) -> f64 {
        self.cost * f64::from(width) * f64::from(width / 2)
    }

    /// How fine a picture there is time for when one is wanted this often, and how often that
    /// then is.
    fn fineness(&self, pace: Pace) -> (u32, f64) {
        if pace.stands() {
            return (FULL, 0.0);
        }
        let lasts = pace.lasts();
        let takes = |width: u32| self.takes_to_paint(width);
        if pace.hours == 0.0 && takes(FULL) < LONGEST {
            // With only the wind to follow, one may be left a good deal longer sooner than be
            // coarse: its clouds go on where they should.
            return (FULL, lasts.max(takes(FULL) * 1.4));
        }
        // One already as fine as this goes on being so, and is not put up for a moment's ease.
        let there_is_time = |width: u32| takes(width) < lasts * if width <= self.width { 0.7 } else { 0.4 };
        let width = [FULL, FULL / 2].into_iter().find(|width| there_is_time(*width)).unwrap_or(LEAST);
        (width, lasts.max(takes(width) * 1.4))
    }

    /// Whether one of this time is still of use now, and if it isn't, whether that is only
    /// because the day or the wind was stopped on the way to it.
    fn fits(&self, moment: Moment, ahead: bool, now: Moment, pace: Pace) -> (bool, bool) {
        let off = moment.hours_to(&now).abs();
        let near = off < STEP * 3.0;
        // Clouds are looked up where the wind has them, which holds for so far and no more:
        // further off than one is ever painted ahead, the wind has dropped since.
        let ahead_by = 4.0 * self.takes.max(1.0) + 3.0 * self.takes_to_paint(FULL);
        let blown = (moment.carried - now.carried).abs() > DRIFT * 1.5 + pace.metres.abs() * ahead_by;
        if pace.hours == 0.0 {
            let there = off < 0.002 && !blown;
            (there, !there && ahead && near)
        } else {
            (off < STEP * 3.0 + pace.hours.abs() * 4.0 * self.takes.max(1.0) && !blown, false)
        }
    }

    /// Goes on by so many seconds of the clock, and answers with a picture to be painted when
    /// one is wanted.
    pub fn step(&mut self, seconds: f64, look: &Look, now: Moment, pace: Pace) -> Option<(Order, Arc<AtomicBool>)> {
        self.part = if self.takes > 0.0 { (self.part + seconds / self.takes).min(1.0) } else { 1.0 };
        // What is no longer wanted goes. But while a setting is dragged, each quick one is
        // shown before the next is begun.
        let wanted = |look_then: &Look, moment, ahead| look_then == look && self.fits(moment, ahead, now, pace).0;
        let drop_asked = self.asked.as_ref().is_some_and(|(order, _)| !order.quick && !wanted(&order.look, order.moment, order.ahead));
        let drop_next = self.next.as_ref().is_some_and(|next| !next.quick && !wanted(&next.look, next.moment, next.ahead));
        if let Some((_, stop)) = self.asked.take_if(|_| drop_asked) {
            stop.store(true, Ordering::Relaxed);
        }
        if drop_next {
            self.next = None;
        }
        if let Some(next) = &self.next {
            if self.takes > CHANGE && self.to.as_ref().is_none_or(|to| to.look != next.look || !next.ahead) {
                // One that shows a change is not kept waiting: the rest of the way is hurried.
                self.takes = CHANGE;
            }
            if self.part >= 1.0 {
                let next = self.next.take()?;
                let hours = now.hours_to(&next.moment) / pace.hours;
                let metres = (next.moment.carried - now.carried) / pace.metres;
                let till = [hours, metres].into_iter().filter(|till| till.is_finite()).fold(0.0, f64::max);
                self.layer = 1 - self.layer;
                self.putting.push((next.clone(), self.layer));
                self.from = self.to.replace(next.clone());
                (self.part, self.takes) = (0.0, till.clamp(CHANGE, LONGEST * 2.0));
                if self.from.is_none() {
                    (self.from, self.part) = (Some(next.clone()), 1.0);
                    self.putting.push((next, 1 - self.layer));
                }
            }
        }
        if self.asked.is_some() || self.next.as_ref().is_some_and(|next| !next.quick || next.look == *look && self.fits(next.moment, false, now, pace).0) {
            return None;
        }
        let last = self.to.as_ref();
        let (fits, stopped) = last.filter(|last| last.look == *look).map_or((false, false), |last| self.fits(last.moment, last.ahead, now, pace));
        let (width, moment) = match last {
            Some(last) if fits || stopped => {
                let (width, lasts) = self.fineness(pace);
                if stopped {
                    (width, now)
                } else if last.quick {
                    (width, now.after(self.takes_to_paint(width) * 1.2 + CHANGE, pace))
                } else if pace.stands() {
                    return None;
                } else {
                    // Where the last one leaves off, or as soon as it can be there.
                    let (on, soon) = (last.moment.after(lasts, pace), now.after(lasts, pace));
                    let late = on.hours_to(&soon) * pace.hours.signum() > 0.0 || pace.hours == 0.0 && (soon.carried - on.carried) * pace.metres > 0.0;
                    (width, if late { soon } else { on })
                }
            }
            // A change, or the first of all.
            _ => (if self.cost > 0.0 && self.takes_to_paint(LEAST) < SOON { LEAST } else { QUICK }, now),
        };
        let quick = !fits && !stopped;
        self.numbers += 1;
        let order = Order { number: self.numbers, look: *look, moment, width, quick, ahead: !pace.stands() && !quick, air: last.map(|last| last.air.clone()) };
        let stop = Arc::new(AtomicBool::new(false));
        self.asked = Some((order.clone(), stop.clone()));
        Some((order, stop))
    }
}

impl Drop for Reel {
    fn drop(&mut self) {
        if let Some((_, stop)) = &self.asked {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
impl Picture {
    fn sizes(&self) -> &[Vec<[f16; 4]>] {
        match &self.sheet {
            Sheet::Kept(sizes) => sizes,
            Sheet::Sent(_) => &[],
        }
    }
}

/// The number of the pixel that looks this way in a picture this wide.
#[cfg(test)]
fn pixel(d: Vec3, width: u32) -> usize {
    let uv = super::super::environment::direction_to_uv(d);
    (uv.y * (width / 2) as f32) as usize * width as usize + (uv.x * width as f32) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::sky::Sky;

    /// Paints an order at once, as small as `width`.
    fn painted(order: &Order, width: u32, cost: f64) -> Picture {
        let (results, done) = std::sync::mpsc::channel();
        let small = Order { width, ..order.clone() };
        paint(small, Arc::default(), None, results);
        let picture = done.recv_timeout(std::time::Duration::from_secs(300)).expect("it is painted");
        Picture { width: order.width, cost, ..picture }
    }

    /// Shows a sky for so many seconds, thirty frames of each, with a painter who takes this
    /// long over the finest of pictures, and hands each frame to `see`.
    fn show(sky: &Sky, pace: Pace, seconds: f64, slow: f64, mut see: impl FnMut(&Reel, Moment)) -> Vec<Order> {
        let look = Look::of(sky);
        let (mut reel, mut orders, mut at_work) = (Reel::default(), Vec::new(), None::<(f64, Picture)>);
        let start = Moment { hour: f64::from(sky.hour), carried: 0.0 };
        let cost = slow / f64::from(FULL * FULL / 2);
        for frame in 0..(seconds * 30.0) as usize {
            let clock = frame as f64 / 30.0;
            let now = start.after(clock, pace);
            if let Some((_, picture)) = at_work.take_if(|(done, _)| *done <= clock) {
                reel.take(picture);
            }
            if let Some((order, _)) = reel.step(1.0 / 30.0, &look, now, pace) {
                assert!(at_work.is_none(), "one at a time");
                let takes = cost * f64::from(order.width) * f64::from(order.width / 2);
                at_work = Some((clock + takes, painted(&order, 128, cost)));
                orders.push(order);
            }
            see(&reel, now);
        }
        orders
    }

    #[test]
    fn a_picture_is_painted_in_the_background_as_it_would_be_at_once() {
        let look = Look::of(&Sky::default());
        let order = Order { number: 1, look, moment: Moment { hour: 10.0, carried: 0.0 }, width: 256, quick: true, ahead: false, air: None };
        let picture = painted(&order, 256, 1.0);
        assert_eq!(picture.sizes().iter().map(Vec::len).collect::<Vec<_>>(), [32_768, 8_192, 2_048, 512, 128, 32]);
        assert_eq!((picture.floor(), picture.floor() + picture.sizes().len() as u32), (3, LEVELS));
        let canvas = Canvas::new(look.scene(10.0, 0.0, picture.air.clone()));
        for (x, y) in [(3, 5), (200, 40), (128, 63), (90, 100)] {
            let d = uv_to_direction(Vec2::new((x as f32 + 0.5) / 256.0, (y as f32 + 0.5) / 128.0));
            let there = Vec4::from_array(picture.sizes()[0][y * 256 + x].map(f16::to_f32));
            assert!(there.distance(canvas.toward(d)) < 2e-3, "{there}");
        }
        assert!(picture.sh[0].min_element() > 0.0 && picture.open[0] > 0.0);
    }

    #[test]
    fn a_sky_that_stands_still_is_painted_quickly_once_and_finely_once() {
        let orders = show(&Sky::default(), Pace::default(), 5.0, 0.7, |_, _| {});
        assert_eq!(orders.iter().map(|order| (order.width, order.quick)).collect::<Vec<_>>(), [(QUICK, true), (FULL, false)]);
        // Nor does one with clouds that drift get coarser for a painter who takes ten seconds.
        for metres in [6.0, 100.0] {
            let orders = show(&Sky::default(), Pace { hours: 0.0, metres }, 40.0, 10.0, |_, _| {});
            assert!(orders.len() > 2 && orders[1..].iter().all(|order| order.width == FULL), "{:?}", orders.iter().map(|order| order.width).collect::<Vec<_>>());
        }
    }

    #[test]
    fn no_more_pictures_are_painted_than_the_sky_needs() {
        // One for each hundred metres of wind, whichever way it blows, or tenth of an hour, and
        // the first two.
        let many = |hours: f64, metres: f64| show(&Sky::default(), Pace { hours, metres }, 60.0, 0.7, |_, _| {}).len();
        for (hours, metres, wanted) in [(0.0, 6.0, 5), (0.0, -6.0, 5), (0.0, 20.0, 14), (0.0, -20.0, 14), (1.0 / 60.0, 6.0, 12), (1.0 / 60.0, -6.0, 12)] {
            let made = many(hours, metres);
            assert!((wanted - 2..=wanted + 2).contains(&made), "{made} for {hours} hours and {metres} metres a second");
        }
    }

    #[test]
    fn clouds_painted_far_ahead_are_painted_again_when_the_wind_drops() {
        let look = Look::of(&Sky::default());
        let run = |reel: &mut Reel, now: &mut Moment, pace: Pace| (0..100).for_each(|_| {
            *now = now.after(0.1, pace);
            if let Some((order, _)) = reel.step(0.1, &look, *now, pace) {
                reel.take(painted(&order, 128, 1e-6));
            }
        });
        for (hours, metres) in [(0.0, 0.0), (0.0, 6.0), (0.01, 6.0)] {
            let (mut reel, mut now) = (Reel::default(), Moment { hour: 10.0, carried: 0.0 });
            run(&mut reel, &mut now, Pace { hours, metres: 900.0 });
            run(&mut reel, &mut now, Pace { hours, metres });
            let off = (reel.shown().unwrap().to.moment.carried - now.carried).abs();
            assert!(off < 2.0 * DRIFT, "{off} metres, at {hours} {metres}");
        }
    }

    #[test]
    fn what_is_shown_goes_with_the_hour_and_never_jumps() {
        // The end of a day two minutes long, a painter who takes most of a second, and dusk,
        // when the light halves again and again.
        let sky = Sky { hour: 17.0, clouds: 0.0, high_clouds: 0.0, stars: 0.0, ..Sky::default() };
        let look = Look::of(&sky);
        let pace = Pace { hours: 24.0 / 120.0, metres: 8.0 };
        let ways = [Vec3::new(-0.8, 0.25, 0.1).normalize(), Vec3::new(0.3, 0.9, 0.2).normalize(), Vec3::new(0.9, 0.3, -0.3).normalize()].map(|d| {
            // The middle of a pixel, so that nothing but time tells the two apart.
            let at = pixel(d, 128);
            (at, uv_to_direction(Vec2::new((at % 128) as f32 + 0.5, (at / 128 * 2) as f32 + 1.0) / 128.0))
        });
        let (mut last, mut worst, mut air) = (None::<[f32; 3]>, 0.0f32, None);
        let mut frame = 0;
        let orders = show(&sky, pace, 11.0, 0.8, |reel, now| {
            let Some(shown) = reel.shown() else { return };
            let seen = ways.map(|(at, _)| {
                let green = |p: &Picture| p.sizes()[0][at][1].to_f32();
                between(green(shown.from), green(shown.to), shown.part)
            });
            frame += 1;
            if let Some(last) = last {
                for (now, was) in seen.iter().zip(last) {
                    // Two degrees of dusk halve it, in two thirds of a second; no frame may do a tenth of that.
                    assert!((now / was).ln().abs() < 0.12, "{was} and then {now}, at {}", frame);
                }
            }
            last = Some(seen);
            if frame % 11 == 0 && frame > 60 {
                let air = air.get_or_insert_with(|| Arc::new(Air::new(look.air))).clone();
                let truth = Canvas::new(look.scene(now.hour, now.carried, air));
                for (seen, (_, d)) in seen.iter().zip(ways) {
                    worst = worst.max((seen / truth.toward(d).y).ln().abs());
                }
            }
        });
        assert!(worst < 0.17, "never further from what the sky then is than this: {worst}");
        assert!(orders.len() < 30, "{} pictures", orders.len());
    }

    #[test]
    fn a_slow_painter_is_asked_for_coarser_ones_and_the_sky_goes_on() {
        let sky = Sky { hour: 9.0, clouds: 0.0, high_clouds: 0.0, ..Sky::default() };
        let pace = Pace { hours: 0.05, metres: 0.0 };
        // Ten seconds for the finest, with the sun two degrees on every three.
        let mut behind = 0.0f64;
        let orders = show(&sky, pace, 20.0, 10.0, |reel, now| {
            if let Some(shown) = reel.shown() {
                behind = behind.max(shown.to.moment.hours_to(&now));
            }
        });
        assert!(orders[1..].iter().all(|order| order.width < FULL), "{:?}", orders.iter().map(|order| order.width).collect::<Vec<_>>());
        assert!(behind < 0.25, "{behind} hours behind");
    }

    #[test]
    fn a_day_that_is_stopped_is_shown_where_it_stopped_with_nothing_coarse_between() {
        let (sky, pace) = (Sky { hour: 9.0, clouds: 0.0, high_clouds: 0.0, ..Sky::default() }, Pace { hours: 0.01, metres: 0.0 });
        let (look, mut reel, mut now) = (Look::of(&sky), Reel::default(), Moment { hour: 9.0, carried: 0.0 });
        let run = |reel: &mut Reel, now: &mut Moment, pace: Pace, frames: u32| {
            let mut widths = Vec::new();
            for _ in 0..frames {
                *now = now.after(0.1, pace);
                if let Some((order, _)) = reel.step(0.1, &look, *now, pace) {
                    widths.push(order.width);
                    reel.take(painted(&order, 128, 1e-8));
                }
            }
            widths
        };
        assert_eq!(run(&mut reel, &mut now, pace, 200)[0], QUICK);
        let widths = run(&mut reel, &mut now, Pace::default(), 100);
        assert!(widths.iter().all(|width| *width == FULL) && !widths.is_empty(), "{widths:?}");
        assert!(reel.shown().unwrap().to.moment.hours_to(&now).abs() < 0.002);
        assert_eq!(run(&mut reel, &mut now, Pace::default(), 100), [0u32; 0], "and it is left at that");
    }

    #[test]
    fn a_changed_setting_shows_at_once_and_what_was_under_way_is_dropped() {
        let (sky, pace) = (Sky::default(), Pace::default());
        let mut reel = Reel::default();
        let now = Moment { hour: 10.0, carried: 0.0 };
        let (quick, _) = reel.step(0.0, &Look::of(&sky), now, pace).expect("the first");
        reel.take(painted(&quick, 128, 1e-7));
        let (fine, stop) = reel.step(0.0, &Look::of(&sky), now, pace).expect("and a fine one");
        assert!(fine.width == FULL && reel.shown().is_some());
        // The clouds are changed while it is being painted.
        let changed = Look::of(&Sky { clouds: 0.9, ..sky });
        let (order, _) = reel.step(0.0, &changed, now, pace).expect("a quick one of the change");
        assert!(stop.load(Ordering::Relaxed) && order.quick && order.look == changed);
        reel.take(painted(&order, 128, 1e-7));
        for _ in 0..30 {
            reel.step(1.0 / 60.0, &changed, now, pace);
        }
        let shown = reel.shown().unwrap();
        assert!(shown.to.look == changed && shown.part == 1.0);
        // Another hour is a change as well: the fine one that was under way is of no use then.
        let (_, stop) = reel.asked.clone().or_else(|| reel.step(0.1, &changed, now, pace)).expect("a fine one of the change");
        let evening = Moment { hour: 18.0, ..now };
        let (order, _) = (0..3).find_map(|_| reel.step(0.1, &changed, evening, pace)).expect("a quick one of the evening");
        assert!(stop.load(Ordering::Relaxed) && order.quick && order.moment.hour == 18.0);
        reel.take(painted(&order, 128, 1e-7));
        let (order, _) = (0..30).find_map(|_| reel.step(0.1, &changed, evening, pace)).expect("and a fine one of it");
        reel.take(painted(&order, 128, 1e-7));
        // So it is dragged there and back, however little at a time.
        let now = Moment { hour: 18.05, ..now };
        let (order, _) = (0..30).find_map(|_| reel.step(0.1, &changed, now, pace)).expect("a little later");
        assert_eq!((order.quick, order.moment.hour), (true, 18.05));
        // Another hour is another picture, and midnight is not a day away from it.
        assert!(Moment { hour: 23.9, carried: 0.0 }.hours_to(&Moment { hour: 0.1, carried: 0.0 }) < 0.21);
    }
}
