//! What the two ends of a low body wear: a grille between the lamps and an intake under it, and
//! behind, a plate. Flat strips laid on the body, following the slope of its nose, and all in
//! the one mesh of trim.

use super::{Color, Faces, Shell, Vec3, DARK};

/// How the middle of one end goes: from its lowest place up, the height, and how far along the
/// body that is.
struct End {
    outline: Vec<(f32, f32)>,
    out: f32,
}

impl End {
    fn of(shell: &Shell, rear: bool) -> Self {
        let long = shell.set.size.z;
        let last = if rear { long } else { 0.0 };
        let level = |p: Vec3| (p.y, p.z);
        let mut outline = vec![level(shell.round(last)[0])];
        let mut tops: Vec<(f32, f32)> = shell.places.iter().filter(|at| (*at - last).abs() < long * 0.13).map(|at| level(shell.round(*at)[7])).collect();
        if rear {
            tops.reverse();
        }
        // As far as it goes on rising.
        for top in tops {
            if top.0 > outline[outline.len() - 1].0 + 1e-3 {
                outline.push(top);
            } else {
                break;
            }
        }
        Self { outline, out: if rear { 1.0 } else { -1.0 } }
    }

    fn along(&self, height: f32) -> f32 {
        super::along(&self.outline, height)
    }

    /// Lays a strip on it, from `y` as high as `tall`, its lower edge `half` to each side of the
    /// middle and its upper one wider by `taper`; `off` is how far it stands out. None where
    /// the body does not go so far down or up.
    fn lay(&self, trim: &mut Faces, [y, tall, half, taper, off]: [f32; 5], color: Color) {
        let (lowest, highest) = (self.outline[0].0, self.outline[self.outline.len() - 1].0);
        if y < lowest + 0.01 || y + tall > highest {
            return;
        }
        let bends = self.outline.iter().map(|(up, _)| *up).filter(|up| (y + 1e-3..y + tall - 1e-3).contains(up));
        let heights: Vec<f32> = std::iter::once(y).chain(bends).chain([y + tall]).collect();
        for pair in heights.windows(2) {
            // Counter-clockwise from ahead, for the front.
            let at = |side: f32, up: f32| Vec3::new(side * (half + taper * (up - y) / tall), up, self.along(up) + self.out * off);
            let mut corners = [at(1.0, pair[0]), at(-1.0, pair[0]), at(-1.0, pair[1]), at(1.0, pair[1])];
            if self.out > 0.0 {
                corners.reverse();
            }
            trim.quad(corners, color);
        }
    }
}

/// How far back the nose is at a height above the ground.
pub(super) fn nose(shell: &Shell, height: f32) -> f32 {
    End::of(shell, false).along(height - shell.set.weight_height) - shell.front
}

pub(super) fn fascia(trim: &mut Faces, shell: &Shell) {
    let set = shell.set;
    let (wide, high) = (set.size.x, set.size.y);
    let (alloy, shadow, plate) = (Color::rgb(0.42, 0.45, 0.48), Color::rgb(0.006, 0.008, 0.011), Color::rgb(0.68, 0.65, 0.55));
    let (front, rear) = (End::of(shell, false), End::of(shell, true));
    // Parts of its height and width, and metres out.
    let mut strip = |end: &End, [y, tall, half, taper, off]: [f32; 5], color| end.lay(trim, [y * high - set.weight_height, tall * high, half * wide, taper * wide, off], color);

    strip(&front, [0.251, 0.094, 0.33, -0.041, 0.004], DARK);
    strip(&front, [0.256, 0.066, 0.31, -0.035, 0.006], shadow);
    strip(&front, [0.25, 0.008, 0.36, -0.01, 0.01], alloy);
    strip(&front, [0.347, 0.112, 0.175, 0.052, 0.003], alloy);
    strip(&front, [0.354, 0.098, 0.171, 0.045, 0.005], shadow);
    for bar in 0..4 {
        let (y, half) = (0.361 + bar as f32 * 0.023, 0.17 + bar as f32 * 0.01);
        strip(&front, [y, 0.013, half, 0.005, 0.008], DARK);
        strip(&front, [y + 0.011, 0.003, half, 0.004, 0.01], alloy);
    }

    strip(&rear, [0.256, 0.064, 0.38, -0.028, 0.006], DARK);
    strip(&rear, [0.354, 0.111, 0.14, 0.012, 0.004], DARK);
    strip(&rear, [0.365, 0.087, 0.116, 0.0, 0.006], plate);
    strip(&rear, [0.47, 0.009, 0.245, 0.0, 0.008], alloy);
}
