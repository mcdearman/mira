//! Cascaded shadow maps for the sun.
//!
//! The view is cut into slices by distance, and each slice gets its own shadow map covering a
//! sphere around it: detailed shadows near the camera, coarser ones further off. Spheres don't
//! change size as the camera turns, and their centres snap to whole shadow texels, so shadow
//! edges stay still instead of crawling.

use glam::{Mat4, Vec3, Vec4Swizzles};

use super::{gpu::Gpu, lights, DEPTH_FORMAT};

pub const CASCADES: usize = 4;
/// Uniform buffer offsets for dynamic bindings must be 256-byte aligned.
const SLOT: u64 = 256;

#[derive(Clone, Copy, Debug, crate::reflect::Reflect)]
#[reflect(name = "mira.ShadowSettings", default)]
pub struct ShadowSettings {
    pub enabled: bool,
    /// Width and height of each cascade's map.
    pub resolution: u32,
    /// Shadows end (fading out) at this distance from the camera.
    pub max_distance: f32,
    /// Where the first cascade ends; later splits grow geometrically to `max_distance`.
    pub first_split: f32,
    /// How far toward the sun beyond each cascade's sphere casters are still caught.
    pub caster_reach: f32,
    /// The far half of the cascades are drawn again once in this many frames, as long as what
    /// they took in still covers what is seen; 1 draws them every frame. What moves far off
    /// then moves its shadow in steps, and a shadow texel there is a little larger.
    pub far_frames: u32,
}

impl Default for ShadowSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            resolution: 2048,
            max_distance: 300.0,
            first_split: 10.0,
            caster_reach: 400.0,
            far_frames: 1,
        }
    }
}

/// Where each cascade's shadow map sits in the world, for one frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct CascadeData {
    pub matrices: [Mat4; CASCADES],
    pub splits: [f32; 4],
    pub texel_sizes: [f32; 4],
    /// Which of the maps are to be drawn this frame: the others hold what they did.
    pub drawn: [bool; CASCADES],
    /// The middle and radius of what each has to take in, the reach of its map from its own
    /// middle, and what the light and the settings were.
    middles: [Vec3; CASCADES],
    radii: [f32; CASCADES],
    reaches: [f32; CASCADES],
    made_for: (Vec3, [f32; 5]),
}

/// How much further than it must a cascade that is kept reaches.
const SLACK: f32 = 1.16;

impl CascadeData {
    /// `camera` is the camera's world transform; `spread` is the tangent of half the vertical
    /// field of view and half the view's height at the camera (see `Camera::spread`).
    /// `to_sun` is the direction toward the sun.
    pub fn compute(
        settings: &ShadowSettings,
        camera: Mat4,
        (tan_half_fov, half_height): (f32, f32),
        aspect: f32,
        near: f32,
        to_sun: Vec3,
    ) -> Self {
        let to_sun = to_sun.normalize();
        let position = camera.w_axis.xyz();
        let forward = -camera.z_axis.xyz().normalize();
        // Lateral extent per unit of depth, out to the frustum's corners.
        let spread = (tan_half_fov * tan_half_fov * (1.0 + aspect * aspect)).sqrt();
        // And the extent it has at any depth: an orthographic view's half diagonal.
        let base = half_height * (1.0 + aspect * aspect).sqrt();
        let up = if to_sun.y.abs() > 0.99 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let light_view = Mat4::look_at_rh(Vec3::ZERO, -to_sun, up);

        let mut data = Self::default();
        let first_split = if settings.first_split.is_finite() && settings.first_split > 1e-3 { settings.first_split } else { 1e-3 };
        let max_distance = if settings.max_distance.is_finite() { settings.max_distance.max(first_split) } else { first_split };
        let resolution = settings.resolution.max(1) as f32;
        let ratio = (max_distance / first_split).powf(1.0 / (CASCADES - 1) as f32);
        let mut slice_near = near;
        for i in 0..CASCADES {
            let slice_far = first_split * ratio.powi(i as i32);
            // The smallest sphere around the slice depends only on its depth range and the
            // field of view, never on where the camera looks.
            let s2 = spread * spread;
            let center_depth = ((slice_far + slice_near) * 0.5 * (1.0 + s2)).min(slice_far);
            let radius =
                ((slice_far - center_depth).powi(2) + (slice_far * spread + base).powi(2)).sqrt();
            let radius = (radius * 16.0).ceil() / 16.0;
            let center = position + forward * center_depth;

            data.middles[i] = center;
            data.radii[i] = radius;
            let radius = if settings.far_frames > 1 && i * 2 >= CASCADES { radius * SLACK } else { radius };
            data.reaches[i] = radius;
            data.drawn[i] = true;

            let texel = radius * 2.0 / resolution;
            let mut c = light_view.transform_point3(center);
            c.x = (c.x / texel).floor() * texel;
            c.y = (c.y / texel).floor() * texel;
            // Light space looks down -Z: nearer the sun is larger z.
            let projection = Mat4::orthographic_rh(
                c.x - radius,
                c.x + radius,
                c.y - radius,
                c.y + radius,
                -c.z - radius - settings.caster_reach,
                -c.z + radius,
            );
            data.matrices[i] = projection * light_view;
            data.splits[i] = slice_far;
            data.texel_sizes[i] = texel;
            slice_near = slice_far;
        }
        data.made_for = (to_sun, [resolution, max_distance, first_split, settings.caster_reach, settings.far_frames as f32]);
        data
    }

    /// Goes on with the far maps of the frame before where they still take in all they have to,
    /// one of them being drawn again now and then for what moves in it.
    pub(crate) fn keep(&mut self, before: &Self, settings: &ShadowSettings, frame: u32) {
        if settings.far_frames < 2 || before.made_for != self.made_for {
            return;
        }
        for i in CASCADES / 2..CASCADES {
            let due = frame.wrapping_add(i as u32 * (settings.far_frames / 2)).is_multiple_of(settings.far_frames);
            if due || before.middles[i].distance(self.middles[i]) + self.radii[i] > before.reaches[i] {
                continue;
            }
            self.drawn[i] = false;
            self.matrices[i] = before.matrices[i];
            self.middles[i] = before.middles[i];
            self.reaches[i] = before.reaches[i];
            self.texel_sizes[i] = before.texel_sizes[i];
        }
    }
}

pub struct ShadowMaps {
    pub resolution: u32,
    pub layer_views: Vec<wgpu::TextureView>,
    pub array_view: wgpu::TextureView,
    /// The maps of the lights with a place that cast shadows: one layer each, and all of
    /// them as the shaders read them.
    pub light_views: Vec<wgpu::TextureView>,
    pub light_array_view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    buffer: wgpu::Buffer,
    /// Group 0 for shadow pipelines: the cascade's light matrix, with a dynamic offset.
    pub layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
}

impl ShadowMaps {
    pub fn new(gpu: &Gpu, resolution: u32) -> Self {
        let device = &gpu.device;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow maps"),
            size: wgpu::Extent3d {
                width: resolution,
                height: resolution,
                depth_or_array_layers: CASCADES as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let layer_views = (0..CASCADES as u32)
            .map(|layer| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let array_view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let light_maps = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("light shadow maps"),
            size: wgpu::Extent3d { width: lights::SHADOW_MAP, height: lights::SHADOW_MAP, depth_or_array_layers: lights::SHADOWED as u32 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let light_views = (0..lights::SHADOWED as u32)
            .map(|layer| {
                light_maps.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let light_array_view = light_maps.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow cascades"),
            size: SLOT * (CASCADES + lights::SHADOWED) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow view layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(64),
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow view"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(64),
                }),
            }],
        });
        Self {
            resolution,
            layer_views,
            array_view,
            light_views,
            light_array_view,
            sampler,
            buffer,
            layout,
            bind_group,
        }
    }

    pub fn write(&self, gpu: &Gpu, cascades: &CascadeData) {
        for (i, m) in cascades.matrices.iter().enumerate() {
            gpu.queue
                .write_buffer(&self.buffer, SLOT * i as u64, bytemuck::bytes_of(m));
        }
    }

    /// Says what each light's shadow map is drawn with. They come after the cascades: the
    /// first light's is at `offset(CASCADES)`.
    pub(crate) fn write_lights(&self, gpu: &Gpu, maps: &[Mat4]) {
        for (i, m) in maps.iter().take(lights::SHADOWED).enumerate() {
            gpu.queue.write_buffer(&self.buffer, SLOT * (CASCADES + i) as u64, bytemuck::bytes_of(m));
        }
    }

    pub fn offset(cascade: usize) -> u32 {
        (SLOT * cascade as u64) as u32
    }
}

/// Depth-stencil state for a shadow pipeline. The slope-scaled bias keeps grazing surfaces from
/// shadowing themselves.
pub fn shadow_depth_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::LessEqual),
        stencil: Default::default(),
        bias: wgpu::DepthBiasState {
            constant: 1,
            slope_scale: 1.5,
            clamp: 0.0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings that make no sense (no resolution, no first split) make no NaN.
    #[test]
    fn shadow_settings_that_make_no_sense_make_no_nan() {
        let settings = ShadowSettings { resolution: 0, first_split: 0.0, max_distance: f32::NAN, ..Default::default() };
        let data = CascadeData::compute(&settings, Mat4::IDENTITY, (0.5, 0.0), 1.0, 0.1, Vec3::Y);
        assert!(data.matrices.iter().all(|m| m.is_finite()));
        assert!(data.texel_sizes.iter().all(|t| t.is_finite()));
    }

    #[test]
    fn cascades_cover_what_the_camera_sees_and_ignore_where_it_looks() {
        let settings = ShadowSettings::default();
        let sun = Vec3::new(-0.5, 0.7, 0.4);
        let a = CascadeData::compute(&settings, Mat4::IDENTITY, (0.5, 0.0), 1.6, 0.1, sun);
        let turned = Mat4::from_rotation_y(1.0);
        let b = CascadeData::compute(&settings, turned, (0.5, 0.0), 1.6, 0.1, sun);
        for i in 0..CASCADES {
            assert!(
                (a.texel_sizes[i] - b.texel_sizes[i]).abs() < 1e-5,
                "cascade {i} changed size"
            );
        }
        assert!((a.splits[3] - settings.max_distance).abs() < 1e-3);
        // A point in front of the camera, inside the first slice, lands inside cascade 0.
        let p = Vec3::new(0.5, -0.3, -5.0);
        let clip = a.matrices[0] * p.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(
            ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0 && (0.0..=1.0).contains(&ndc.z),
            "{ndc}"
        );
    }

    #[test]
    fn far_maps_are_kept_only_while_they_cover_what_is_seen() {
        let settings = ShadowSettings { far_frames: 4, ..Default::default() };
        let sun = Vec3::new(-0.5, 0.7, 0.4);
        let at = |camera: Mat4| CascadeData::compute(&settings, camera, (0.5, 0.0), 1.6, 0.1, sun);
        let before = at(Mat4::IDENTITY);
        assert_eq!(before.drawn, [true; CASCADES]);
        // Held still, each far map is drawn once in four frames, and not both in the same one.
        let mut still = before;
        let mut times = [0; CASCADES];
        for frame in 0..8 {
            let mut next = at(Mat4::IDENTITY);
            next.keep(&still, &settings, frame);
            assert!(next.drawn[2..].iter().filter(|d| **d).count() < 2, "frame {frame}");
            next.drawn.iter().zip(&mut times).for_each(|(d, t)| *t += *d as i32);
            still = next;
        }
        assert_eq!(times, [8, 8, 2, 2]);
        // A step on, what the camera sees at the far end is still in the map that was kept.
        let camera = Mat4::from_translation(Vec3::new(1.5, 0.0, -2.0));
        let mut on = at(camera);
        on.keep(&before, &settings, 1);
        assert!(!on.drawn[2] && !on.drawn[3]);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            for i in 2..CASCADES {
                let depth = on.splits[i];
                let lit = on.matrices[i].project_point3(camera.transform_point3(Vec3::new(x * 0.8 * depth, y * 0.5 * depth, -depth)));
                assert!(lit.x.abs() <= 1.0 && lit.y.abs() <= 1.0, "{lit}");
            }
        }
        // Turned about, or under another sun, they are drawn at once.
        let mut turned = at(Mat4::from_rotation_y(2.0));
        turned.keep(&before, &settings, 1);
        assert_eq!(turned.drawn, [true; CASCADES]);
        let mut later = CascadeData::compute(&settings, Mat4::IDENTITY, (0.5, 0.0), 1.6, 0.1, Vec3::Y);
        later.keep(&before, &settings, 1);
        assert_eq!(later.drawn, [true; CASCADES]);
    }

    #[test]
    fn an_orthographic_view_is_covered_too() {
        use crate::render::Camera;

        let settings = ShadowSettings::default();
        let sun = Vec3::new(0.3, 0.8, 0.2);
        let camera = Camera::orthographic(80.0);
        let (aspect, eye) = (1.6, Mat4::from_translation(Vec3::new(5.0, 30.0, -2.0)));
        let data = CascadeData::compute(&settings, eye, camera.spread(), aspect, camera.near, sun);
        // The corners of the view at the far end of the first cascade's slice lie inside
        // that cascade's light volume: an orthographic view is as wide there as anywhere.
        let depth = data.splits[0];
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let corner = eye.transform_point3(Vec3::new(x * 40.0 * aspect, y * 40.0, -depth));
            let lit = data.matrices[0].project_point3(corner);
            assert!(
                lit.x.abs() <= 1.0 && lit.y.abs() <= 1.0,
                "corner {corner} falls at {lit}"
            );
        }
    }
}
