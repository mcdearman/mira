//! Where a frame's time goes, on the card and on the processor, for the corner of the screen: a phone
//! far from any computer is asked for no more than a picture of it.

use mira::{live::FrameStats, prelude::*, render::RenderGraph};

/// Means over the last frames, in milliseconds. The dearest are shown first.
#[derive(Default)]
pub struct Cost {
    card: Vec<(&'static str, f32)>,
    /// What the game and the engine do before a frame is handed over, by the stage.
    stages: Vec<(Stage, f32)>,
    /// Writing down for the card what to draw.
    recording: f32,
    /// The whole of what the processor is at in a frame, waiting for the screen or the card among it.
    whole: f32,
}

/// How much of a mean the last frame is.
const PART: f32 = 0.05;

fn mean<K: PartialEq + Copy>(all: &mut Vec<(K, f32)>, key: K, took: f32) {
    match all.iter_mut().find(|(known, _)| *known == key) {
        Some((_, mean)) => *mean += (took - *mean) * PART,
        None => all.push((key, took)),
    }
}

/// Runs once the stages before the drawing have been: what these took is known, and of the drawing
/// what the last frame's did.
pub fn note(world: &mut World) {
    if !world.contains_resource::<RenderGraph>() {
        return;
    }
    let ms = |took: std::time::Duration| took.as_secs_f32() * 1e3;
    let passes = world.resource_mut::<RenderGraph>().describe().unwrap_or_default();
    let stats = world.resource::<FrameStats>();
    let stages: Vec<(Stage, f32)> = stats.stages().iter().map(|(stage, took)| (*stage, ms(*took))).collect();
    let whole = stats.frames().last().map_or(0.0, ms);
    let cost = world.resource_mut::<Cost>();
    let mut recording = 0.0;
    for pass in passes {
        recording += pass.took.map_or(0.0, ms);
        if let Some(took) = pass.on_card {
            mean(&mut cost.card, pass.name, ms(took));
        }
    }
    for (stage, took) in stages {
        mean(&mut cost.stages, stage, took);
    }
    cost.recording += (recording - cost.recording) * PART;
    cost.whole += (whole - cost.whole) * PART;
}

impl Cost {
    /// Two lines of it.
    pub fn lines(&self) -> [String; 2] {
        let dearest = |all: &mut Vec<(String, f32)>, most: usize| {
            all.sort_by(|a, b| b.1.total_cmp(&a.1));
            all.iter().take(most).filter(|(_, ms)| *ms > 0.05).map(|(name, ms)| format!("{name} {ms:.1}")).collect::<Vec<_>>().join(", ")
        };
        let mut card: Vec<_> = self.card.iter().map(|(name, ms)| (name.to_string(), *ms)).collect();
        let all: f32 = card.iter().map(|(_, ms)| ms).sum();
        let card = if card.is_empty() { "card: it does not say".into() } else { format!("card {all:.1} ms: {}", dearest(&mut card, 7)) };
        let mut work: Vec<_> = self.stages.iter().map(|(stage, ms)| (format!("{stage:?}").to_lowercase(), *ms)).chain([("recording".into(), self.recording)]).collect();
        let busy: f32 = work.iter().map(|(_, ms)| ms).sum();
        [card, format!("processor {busy:.1} of {:.1} ms: {}", self.whole, dearest(&mut work, 6))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dearest_come_first_and_what_is_nothing_is_left_out() {
        let mut cost = Cost { whole: 40.0, recording: 3.0, ..Default::default() };
        for _ in 0..200 {
            mean(&mut cost.card, "main", 20.0);
            mean(&mut cost.card, "shadows", 5.0);
            mean(&mut cost.card, "glass", 0.0);
            mean(&mut cost.stages, Stage::Update, 4.0);
        }
        assert_eq!(cost.lines(), ["card 25.0 ms: main 20.0, shadows 5.0", "processor 7.0 of 40.0 ms: update 4.0, recording 3.0"]);
        assert_eq!(Cost::default().lines()[0], "card: it does not say");
    }
}
