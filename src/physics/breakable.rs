//! What breaks: walls, crates and glass that shatter into pieces. (To come.)

use crate::app::{App, Plugin};

pub struct BreakablePlugin;

impl Plugin for BreakablePlugin {
    fn build(&self, _app: &mut App) {}
}
