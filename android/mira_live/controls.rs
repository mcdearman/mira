//! The strip over the game: play or pause, step a frame, go back two seconds, the frame the
//! game is on, and whether the relay is reached (so that an agent can be).

use mira::{
    live::{History, Live},
    mcp_http::{LinkState, Linked},
    prelude::*,
};
use mira_ui::{
    armature::{App as Interface, Element, Scheme, Style},
    kit::{anchored, button, caption, panel, row, Anchor, Theme},
    UiHost, UiPlugin,
};

/// How far Back goes: two seconds of frames, at sixty a second.
pub const BACK_FRAMES: u64 = 120;

#[derive(Default)]
pub struct Controls {
    pub paused: bool,
    pub frame: u64,
    pub link: String,
    /// What was pressed, for [`carry_out`] to do to the game.
    pub asked: Vec<Ask>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Pause(bool),
    Step,
    Back,
}

impl Interface for Controls {
    type Message = Ask;

    fn update(&mut self, ask: Ask) {
        self.asked.push(ask);
    }

    fn style(&self, _: Scheme) -> Style {
        Theme::default().style()
    }

    fn view(&self) -> Element<Ask> {
        let (play, label) = if self.paused { (Ask::Pause(false), "Play") } else { (Ask::Pause(true), "Pause") };
        anchored(
            Anchor::Top,
            panel(
                row()
                    .spacing(10.0)
                    .push(button(label, play))
                    .push(button("Step", Ask::Step))
                    .push(button("Back", Ask::Back))
                    .push(caption(format!("Frame {}", self.frame)))
                    .push(caption(self.link.clone())),
            ),
        )
    }
}

/// What the link says, in a few words.
pub fn said(state: &LinkState) -> String {
    match state {
        LinkState::Off => "Not linked".to_owned(),
        LinkState::Connecting => "Reaching the relay".to_owned(),
        LinkState::Connected => "Linked".to_owned(),
        LinkState::Failed(_) => "Relay not reached".to_owned(),
    }
}

/// The game into the strip.
fn show(world: &World, controls: &mut Controls) {
    controls.paused = world.resource::<Live>().is_paused();
    controls.frame = world.resource::<Time>().frame_count();
    controls.link = said(&world.get_resource::<Linked>().map(Linked::state).unwrap_or(LinkState::Off));
}

/// What was pressed, done to the game.
pub fn carry_out(world: &mut World) {
    let Some(host) = world.get_resource_mut::<UiHost<Controls>>() else {
        return;
    };
    let asked = std::mem::take(&mut host.app().asked);
    for ask in asked {
        match ask {
            Ask::Pause(true) => world.resource_mut::<Live>().pause(),
            Ask::Pause(false) => world.resource_mut::<Live>().resume(),
            Ask::Step => {
                world.resource_mut::<Live>().pause();
                world.resource_mut::<Live>().step_frames(1);
            }
            Ask::Back => {
                if History::rewind(world, BACK_FRAMES).is_none() {
                    log::info!("nothing kept to go back to yet");
                }
            }
        }
    }
}

/// Keeps moments to go back to, and puts the strip over the game.
pub fn plugin() -> impl Fn(&mut App) {
    |app: &mut App| {
        // Back needs moments kept: one every thirty frames, as the engine keeps them when asked.
        app.world.resource_mut::<History>().recording = true;
        app.add_plugins(UiPlugin::new(Controls::default).sync(show))
            .add_systems(Stage::First, carry_out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_asks_for_what_was_pressed_and_says_where_the_link_stands() {
        let mut controls = Controls::default();
        controls.update(Ask::Pause(true));
        controls.update(Ask::Back);
        assert_eq!(controls.asked, [Ask::Pause(true), Ask::Back]);
        assert_eq!(said(&LinkState::Connected), "Linked");
        assert_eq!(said(&LinkState::Failed("refused".into())), "Relay not reached");
    }
}
