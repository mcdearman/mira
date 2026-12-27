//! For worlds larger than single-precision numbers can measure: a game keeps the scene near
//! nought by moving all of it at once, and tells the renderer here, so that nothing smears.

use glam::{Mat4, Vec4};

use crate::ecs::{Res, ResMut};

use super::{taa::Taa, RenderFrame};

/// A resource: set it in the frame in which everything that is drawn, the camera with it, has
/// been moved by one matrix, and what was drawn before is found again where it now is. The
/// renderer takes it back once it has heard. The scene looks the same after as before.
#[derive(Default)]
pub struct Shifted(pub Option<Mat4>);

/// A resource: numbers of the game's own for its surface shaders to read, as `view.game[0]` to
/// `view.game[7]`. All nought unless set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfaceValues(pub [Vec4; 8]);

/// Before the camera of the frame is taken in: what is kept of the last frame is put where
/// the last frame's things are now.
pub(super) fn extract_shift(mut frame: ResMut<RenderFrame>, mut taa: ResMut<Taa>, shifted: Option<ResMut<Shifted>>, values: Option<Res<SurfaceValues>>) {
    frame.game = values.map_or_else(Default::default, |values| values.0);
    let by = shifted.and_then(|mut shifted| shifted.0.take());
    frame.shifted = by.is_some();
    if by.is_some() {
        frame.shift = by;
    }
    if let Some(by) = by {
        let back = by.inverse();
        frame.unjittered_view_proj *= back;
        taa.shift(back);
        // The shadow maps are of where things were.
        frame.maps_hold = false;
    }
}
