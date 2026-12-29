//! Where a frame's time goes, on the card and on the processor, for the corner of the screen: a phone
//! far from any computer is asked for no more than a picture of it.

use std::time::Duration;

use mira::{live::FrameStats, prelude::*, render::RenderGraph};

/// Means over the last frames, in milliseconds. The dearest are shown first.
#[derive(Default)]
pub struct Cost {
    card: Vec<(&'static str, f32)>,
    /// What the game and the engine do, by the stage, and sending it all, and the views beside
    /// the window's own.
    work: Vec<(String, f32)>,
    /// Writing down for the card what to draw, by the pass.
    recording: Vec<(&'static str, f32)>,
    /// How long the processor waits for the card or the screen.
    waited: f32,
    /// The whole of a frame, that waiting among it.
    whole: f32,
}

/// How much of a mean the last frame is.
const PART: f32 = 0.05;

fn mean<K: PartialEq>(all: &mut Vec<(K, f32)>, key: K, took: f32) {
    match all.iter_mut().find(|(known, _)| *known == key) {
        Some((_, mean)) => *mean += (took - *mean) * PART,
        None => all.push((key, took)),
    }
}

/// Notes what the last frame took.
pub fn note(world: &mut World) {
    if !world.contains_resource::<RenderGraph>() {
        return;
    }
    let ms = |took: std::time::Duration| took.as_secs_f32() * 1e3;
    let passes = world.resource_mut::<RenderGraph>().describe().unwrap_or_default();
    let (waited, sent) = world.resource::<RenderGraph>().handing();
    let stats = world.resource::<FrameStats>();
    let (stages, views) = stats.before();
    // The drawing's stage is told of by its parts: the waiting is no work.
    let parts = passes.iter().filter_map(|pass| pass.took).sum::<Duration>() + waited + sent;
    let mut work: Vec<(String, f32)> = stages.iter().filter(|(stage, _)| !matches!(stage, Stage::PreStartup | Stage::Startup)).map(|(stage, took)| (format!("{stage:?}").to_lowercase(), ms(if *stage == Stage::Render { took.saturating_sub(parts) } else { *took }))).collect();
    work.extend([("sending".into(), ms(sent)), ("other views".into(), ms(views))]);
    let whole = stats.frames().last().map_or(0.0, ms);
    let cost = world.resource_mut::<Cost>();
    for pass in passes {
        if let Some(took) = pass.took {
            mean(&mut cost.recording, pass.name, ms(took));
        }
        if let Some(took) = pass.on_card {
            mean(&mut cost.card, pass.name, ms(took));
        }
    }
    for (what, took) in work {
        mean(&mut cost.work, what, took);
    }
    cost.waited += (ms(waited) - cost.waited) * PART;
    cost.whole += (whole - cost.whole) * PART;
}

/// How long the processor worked at the last frame, in seconds.
pub fn work(world: &World) -> f32 {
    let (Some(graph), Some(stats)) = (world.get_resource::<RenderGraph>(), world.get_resource::<FrameStats>()) else { return 0.0 };
    stats.frames().last().map_or(0.0, |whole| whole.saturating_sub(graph.handing().0).as_secs_f32())
}

impl Cost {
    /// Three lines of it: the card, the processor, and what of that goes on writing down what to draw.
    pub fn lines(&self) -> [String; 3] {
        let dearest = |all: &mut Vec<(String, f32)>, most: usize| {
            all.sort_by(|a, b| b.1.total_cmp(&a.1));
            all.iter().take(most).filter(|(_, ms)| *ms > 0.05).map(|(name, ms)| format!("{name} {ms:.1}")).collect::<Vec<_>>().join(", ")
        };
        let mut card: Vec<_> = self.card.iter().map(|(name, ms)| (name.to_string(), *ms)).collect();
        let all: f32 = card.iter().map(|(_, ms)| ms).sum();
        let card = if card.is_empty() { "card: it does not say".into() } else { format!("card {all:.1} ms: {}", dearest(&mut card, 7)) };
        let mut recording: Vec<_> = self.recording.iter().map(|(name, ms)| (name.to_string(), *ms)).collect();
        let written: f32 = recording.iter().map(|(_, ms)| ms).sum();
        let mut work: Vec<_> = self.work.iter().cloned().chain([("recording".into(), written)]).collect();
        let busy: f32 = work.iter().map(|(_, ms)| ms).sum();
        [card, format!("processor {busy:.1} of {:.1} ms, waiting {:.1}: {}", self.whole, self.waited, dearest(&mut work, 6)), format!("recording {written:.1} ms: {}", dearest(&mut recording, 7))]
    }

    /// How long the card takes over a frame, where it says, in seconds.
    pub fn card(&self) -> Option<f32> {
        (!self.card.is_empty()).then(|| self.card.iter().map(|(_, ms)| ms).sum::<f32>() * 1e-3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dearest_come_first_and_what_is_nothing_is_left_out() {
        let mut cost = Cost { whole: 40.0, waited: 18.0, ..Default::default() };
        for _ in 0..200 {
            mean(&mut cost.card, "main", 20.0);
            mean(&mut cost.card, "shadows", 5.0);
            mean(&mut cost.card, "glass", 0.0);
            mean(&mut cost.work, "update".into(), 4.0);
            mean(&mut cost.work, "other views".into(), 9.0);
            mean(&mut cost.recording, "main", 2.0);
            mean(&mut cost.recording, "overlays", 5.0);
        }
        assert_eq!(cost.lines(), ["card 25.0 ms: main 20.0, shadows 5.0", "processor 20.0 of 40.0 ms, waiting 18.0: other views 9.0, recording 7.0, update 4.0", "recording 7.0 ms: overlays 5.0, main 2.0"]);
        assert!((cost.card().unwrap() - 0.025).abs() < 1e-5);
        assert_eq!((Cost::default().lines()[0].as_str(), Cost::default().card()), ("card: it does not say", None));
    }
}
