//! Soft bodies: jelly, cushions, balls that squash. (To come.)

#[cfg(test)]
mod tests;

use crate::app::{App, Plugin};

pub struct JellyPlugin;

impl Plugin for JellyPlugin {
    fn build(&self, _app: &mut App) {}
}
