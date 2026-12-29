//! Fingers in place of keys and a mouse, as on a phone: a thumb on the left of the screen walks,
//! one on the right looks about, and what else can be done just now is on round buttons.

use mira::{
    prelude::*,
    touch::{Gesture, Side},
};

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Up,
    Down,
    Act,
    Back,
    Call,
    Eyes,
    /// At the desk: early or late, and the ground or the space over it.
    Late,
    Over,
}

/// A button: what it does, what it says, where its middle is and how far out it reaches, in the
/// lengths the words on the screen are measured in.
#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub does: Does,
    pub says: &'static str,
    pub at: Vec2,
    pub wide: f32,
    pub down: bool,
}

/// How far the thumb goes from where it was put down to walk at full pace, and how far to run.
pub const REACH: f32 = 52.0;
const PAST: f32 = 74.0;
/// How far the view turns for so far on the screen.
const TURNS: f32 = 0.0052;

/// What a finger that is down is for, from where it went down until it is lifted.
#[derive(Clone, Copy, Debug, PartialEq)]
enum For {
    Walking,
    Looking,
    Button(Does),
}

/// What the fingers are at. There is one of these where the game is played with them.
#[derive(Default)]
pub struct Fingers {
    down: Vec<(u64, For)>,
    pub buttons: Vec<Button>,
    /// Where the walking thumb was put down, and where it is.
    pub stick: Option<(Vec2, Vec2)>,
    pub go: Vec2,
    pub run: bool,
    pub turn: Vec2,
    pressed: Vec<Does>,
    /// Where the screen was tapped, off the buttons.
    pub tapped: Option<Vec2>,
}

impl Fingers {
    /// Whether a button was pressed this frame, and whether it is held.
    pub fn pressed(&self, does: Does) -> bool {
        self.pressed.contains(&does)
    }

    pub fn held(&self, does: Does) -> bool {
        self.pressed(does) || self.down.iter().any(|(_, what)| *what == For::Button(does))
    }

    /// Hears what the fingers did this frame, over these buttons. `scale` is how many pixels there
    /// are to one of the lengths the buttons are measured in; `walks` is whether there is walking to do.
    pub fn hear(&mut self, touches: &Touches, scale: f32, buttons: Vec<Button>, walks: bool) {
        let at = |p: Vec2| p / scale;
        // A thumb is wide, and need not land quite on it.
        let over = |p: Vec2| buttons.iter().filter(|b| b.at.distance(p) < b.wide + 10.0).min_by(|a, b| a.at.distance(p).total_cmp(&b.at.distance(p))).map(|b| b.does);
        self.pressed.clear();
        self.tapped = None;
        let mut down = vec![];
        for touch in touches.iter() {
            let known = self.down.iter().find(|(id, _)| *id == touch.id).map(|(_, what)| *what);
            let what = known.unwrap_or_else(|| match over(at(touch.start)) {
                Some(does) => {
                    self.pressed.push(does);
                    For::Button(does)
                }
                None if walks && touches.side_of(touch.start) == Side::Left => For::Walking,
                None => For::Looking,
            });
            down.push((touch.id, what));
        }
        // Put down and lifted between two frames, a finger is only ever told of as a tap.
        let mut lifted: Vec<For> = self.down.iter().filter(|(id, _)| down.iter().all(|(other, _)| other != id)).map(|(_, what)| *what).collect();
        for tap in touches.gestures() {
            let Gesture::Tap(p) = tap else { continue };
            match over(at(*p)) {
                Some(does) => match lifted.iter().position(|what| *what == For::Button(does)) {
                    Some(i) => {
                        lifted.swap_remove(i);
                    }
                    None => self.pressed.push(does),
                },
                None => self.tapped = Some(at(*p)),
            }
        }
        self.down = down;
        self.turn = Vec2::ZERO;
        self.stick = None;
        for touch in touches.iter() {
            match self.down.iter().find(|(id, _)| *id == touch.id).map(|(_, what)| *what) {
                Some(For::Looking) => self.turn += at(touch.position - touch.was) * TURNS,
                Some(For::Walking) if walks => self.stick = Some((at(touch.start), at(touch.position))),
                _ => {}
            }
        }
        let gone = self.stick.map_or(Vec2::ZERO, |(from, to)| to - from);
        self.run = gone.length() > PAST;
        let far = ((gone.length() - 6.0) / (REACH - 6.0)).clamp(0.0, 1.0);
        // Down the screen is more y.
        self.go = Vec2::new(gone.x, -gone.y).normalize_or_zero() * far;
        self.buttons = buttons;
        let held: Vec<Does> = self.buttons.iter().map(|b| b.does).filter(|does| self.held(*does)).collect();
        for button in &mut self.buttons {
            button.down = held.contains(&button.does);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::field_reassign_with_default)]
    fn touches() -> Touches {
        let mut touches = Touches::default();
        touches.screen_width = 2000.0;
        touches
    }

    fn up() -> Vec<Button> {
        vec![Button { does: Does::Up, says: "UP", at: Vec2::new(900.0, 340.0), wide: 38.0, down: false }]
    }

    #[test]
    fn one_thumb_walks_while_the_other_looks_and_a_third_finger_presses() {
        let (mut touches, mut fingers) = (touches(), Fingers::default());
        touches.began(1, Vec2::new(200.0, 600.0));
        touches.began(2, Vec2::new(1300.0, 300.0));
        touches.began(3, Vec2::new(1810.0, 690.0));
        fingers.hear(&touches, 2.0, up(), true);
        assert!(fingers.pressed(Does::Up) && fingers.held(Does::Up));
        assert_eq!((fingers.go, fingers.turn), (Vec2::ZERO, Vec2::ZERO));
        touches.clear();
        touches.moved(1, Vec2::new(200.0, 400.0));
        touches.moved(2, Vec2::new(1340.0, 300.0));
        fingers.hear(&touches, 2.0, up(), true);
        assert!(!fingers.pressed(Does::Up) && fingers.held(Does::Up), "held, and pressed only once");
        assert!((fingers.go - Vec2::Y).length() < 1e-5 && fingers.run, "up the screen is ahead: {}", fingers.go);
        assert!(fingers.turn.x > 0.05 && fingers.turn.y == 0.0);
        touches.ended(1, Vec2::new(200.0, 400.0));
        touches.ended(3, Vec2::new(1810.0, 690.0));
        fingers.hear(&touches, 2.0, up(), true);
        assert!(fingers.go == Vec2::ZERO && !fingers.run && !fingers.held(Does::Up));
    }

    /// A slow phone draws few frames, and a tap can fall between two.
    #[test]
    fn a_tap_between_two_frames_is_one_press() {
        let (mut touches, mut fingers) = (touches(), Fingers::default());
        let at = Vec2::new(1800.0, 680.0);
        touches.began(1, at);
        touches.ended(1, at);
        fingers.hear(&touches, 2.0, up(), true);
        assert!(fingers.pressed(Does::Up));
        touches.clear();
        fingers.hear(&touches, 2.0, up(), true);
        assert!(!fingers.held(Does::Up));
        // Seen going down, it is not pressed again as it is lifted.
        touches.began(2, at);
        fingers.hear(&touches, 2.0, up(), true);
        assert!(fingers.pressed(Does::Up));
        touches.clear();
        touches.ended(2, at);
        fingers.hear(&touches, 2.0, up(), true);
        assert!(!fingers.pressed(Does::Up));
    }
}
