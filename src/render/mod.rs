mod anim_graph;
mod animation;
pub mod bvh;
mod card_clock;
mod cull;
pub mod compose;
mod debug_lines;
mod environment;
pub mod frame_diff;
pub mod gait;
pub mod reach;
pub mod retarget;
mod glass;
mod gltf_scene;
mod gpu;
pub mod graph;
mod image;
mod instances;
mod lighting;
mod lights;
mod mesh;
mod motion;
pub mod motion_recording;
mod particles;
pub mod passage;
mod post;
mod probes;
mod raytrace;
pub(crate) mod soft_bvh;
mod renderer;
mod ripples;
mod room_light;
mod screen_probes;
mod screen_trace;
mod screenshot;
mod shaders;
mod shift;
mod shadow;
mod skin;
pub mod surfaces;
mod sky;
mod taa;
mod texture;
mod view;
mod views;
mod volumetric;
mod water;
mod waves;

use glam::{Mat4, Vec2, Vec3, Vec4};

pub use debug_lines::DebugLines;
pub use environment::{direction_to_uv, uv_to_direction, Environment};
pub use glass::Glass;
pub use gltf_scene::{GltfPart, GltfScene, Imported};
#[cfg(test)]
pub(crate) use gpu::{card, tracing_card};
pub use gpu::{
    samples, can_trace, ray_tracing_limits, RAY_TRACING_FEATURES,
    main_depth_state, main_multisample, Gpu, DEPTH_CLEAR, DEPTH_COMPARE, DEPTH_FORMAT,
    HDR_FORMAT, MOTION_FORMAT, Multisampling, MSAA_SAMPLES,
};
pub use compose::{ComposeError, ShaderLibrary};
use card_clock::CardClock;
pub use graph::{slots, Pass, PassContext, PassInfo, RenderGraph, TargetDesc};
pub use image::{Image, Processed};
pub use lights::{PointLight, SpotLight};
pub use mesh::{Mesh, Mesh3d, Vertex};
pub use particles::{Particle, ParticleEmitter, Particles, MAX_PARTICLES};
pub use passage::{Passage, Porthole, Space, Within};
pub use post::PostProcess;
pub use room_light::{BakeLamp, RoomBake, RoomLight};
pub use screen_probes::ScreenProbeSettings;
pub use screen_trace::ScreenTracing;
pub use shift::{Shifted, SurfaceValues};
pub use shaders::{Install, Rebuild, Shader, ShaderReload};
pub use raytrace::{GeometryId, HitMaterial, RayTracing, RayTracingSettings};
pub use anim_graph::{AnimationGraph, AnimationLayer, AnimationState, AnimationTransition, BlendPoint};
pub use animation::{AnimationClip, Animator, Palette, Playing, SkinWeights, Skeleton, Skinned};
#[cfg(test)]
pub(crate) use animation::{Channel, Property};
#[cfg(test)]
pub(crate) use animation::follow_playing;
pub use gait::{Gait, Leg, Pattern};
pub use reach::{Limb, Reach};
pub use motion_recording::MotionRecording;
pub use probes::ProbeGrid;
pub use lighting::{FrameGovernor, LightingTier};
pub use volumetric::VolumetricLight;
pub use water::Water;
pub use waves::Waves;
pub use ripples::Ripples;
pub use renderer::MeshRenderer;
pub use screenshot::Screenshot;
pub use surfaces::MadeOf;
#[cfg(test)]
pub(crate) use sky::SkyPlugin;
pub use sky::{Clouds, Neighbour, Sky, SkyNeighbour, SkySpec, SkyState};
pub use shadow::{shadow_depth_state, CascadeData, ShadowMaps, ShadowSettings, CASCADES};
pub use texture::TextureArray;
pub use view::{ViewBinding, ViewMode};
pub(crate) use views::draw as draw_extra_views;
pub(crate) use views::take_shots as take_view_shots;
pub use views::{view_texture, EyeIn, ShownOn, ViewTarget};
use probes::ProbeBaker;

use crate::{
    app::{App, Plugin, Stage},
    asset_server::AssetServer,
    assets::{Assets, Handle},
    ecs::{Component, EventReader, Events, Query, Res, ResMut, World},
    reflect::Reflect,
    time::Time,
    transform::{GlobalTransform, Transform},
    window::{Window, WindowResized, WindowSettings},
};
use environment::GpuEnvironment;
use post::PostRenderer;
use renderer::BatchKey;


/// Linear RGBA color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const WHITE: Self = Self::rgb(1.0, 1.0, 1.0);
    pub const BLACK: Self = Self::rgb(0.0, 0.0, 0.0);

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    /// Converts from sRGB, the space color pickers and hex codes use.
    pub fn srgb(r: f32, g: f32, b: f32) -> Self {
        fn linear(c: f32) -> f32 {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        Self::rgb(linear(r), linear(g), linear(b))
    }

    pub fn hex(rgb: u32) -> Self {
        let channel = |shift: u32| ((rgb >> shift) & 0xff) as f32 / 255.0;
        Self::srgb(channel(16), channel(8), channel(0))
    }

    pub fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    pub fn to_vec3(self) -> Vec3 {
        Vec3::new(self.r, self.g, self.b)
    }
}

/// How a surface looks: a metallic-roughness PBR material, as in glTF.
#[derive(Clone, Copy, Debug, Reflect)]
#[reflect(name = "mira.Material", default)]
pub struct Material {
    /// Multiplies the base color texture and the mesh's vertex colors.
    pub color: Color,
    pub roughness: f32,
    pub metallic: f32,
    /// Light the surface gives off itself, linear RGB, in the same units as the sun.
    pub emissive: Color,
    /// How much light passes through, for leaves and grass lit from behind.
    pub translucency: f32,
    pub base_color_texture: Option<Handle<Image>>,
    pub normal_texture: Option<Handle<Image>>,
    pub normal_strength: f32,
    /// Green is roughness and blue metalness, multiplying the factors; red is ambient
    /// occlusion.
    pub metallic_roughness_texture: Option<Handle<Image>>,
    /// Greyscale height (white is high), for parallax: surfaces seem to have real relief.
    pub height_texture: Option<Handle<Image>>,
    /// How far, in metres, white stands above black in the height texture.
    pub height_scale: f32,
    /// Light scattering beneath the surface, 0 to 1: skin, wax, marble.
    pub subsurface: f32,
    /// Soot, rain streaks and splashed mud, worked out from world position, 0 to 1.
    pub weathering: f32,
    /// Pixels with less alpha than this are cut away, as for leaves.
    pub alpha_cutoff: Option<f32>,
    pub double_sided: bool,
    /// A decal: a stain, a crack or a poster laid over another surface. It blends over what is
    /// beneath by its alpha, casts no shadow, and stays out of the traced scene. Lay it a few
    /// millimetres off the surface.
    pub decal: bool,
    /// Puddles on level ground, 0 to 1: water gathers in the low parts of the height map.
    pub puddles: f32,
    /// Moving water, 0 for still: ripples drifting with `flow` (metres a second across level
    /// water; falling water streams down).
    pub waves: f32,
    pub flow: Vec2,
    /// The part of the textures this surface shows, for a sprite sheet: x and y are where the
    /// part begins and z and w how wide and tall it is, as fractions of the texture (0 to 1,
    /// y down from the top). `None` shows all of it. Each instance has its own, so a sheet's
    /// pictures are drawn together however many of them are on screen, and a sprite is
    /// animated by changing its region, which sends only its look to the card.
    pub texture_region: Option<Vec4>,
}

impl Component for Material {}

/// A surface worked out by a shader of the game's own. The mesh is drawn as any other, with
/// the engine's lighting, shadows and haze, and its [`Material`] and textures as the values;
/// the shader has the last word on what is lit. `shader` names a module in the device's
/// library ([`Gpu::shaders`]) that says:
///
/// ````wgsl
/// fn surface(s: Surface, in: VertexOutput) -> Surface {
///     var out = s;
///     out.emissive = vec3<f32>(2.0, 0.4, 0.1) * (0.5 + 0.5 * sin(time() * 3.0));
///     return out;
/// }
/// ````n///
/// Every entity naming the same shader is drawn by the same pipelines. A shader that is not
/// there or will not compile is said in the log, and its entities are drawn the standard way.
/// See `docs/SHADERS.md`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(name = "mira.Surface", default)]
pub struct Surface {
    pub shader: String,
}

impl Component for Surface {}

impl Surface {
    pub fn new(shader: impl Into<String>) -> Self {
        Self { shader: shader.into() }
    }
}

impl Default for Material {
    fn default() -> Self {
        Self {
            color: Color::WHITE,
            roughness: 0.8,
            metallic: 0.0,
            emissive: Color::BLACK,
            translucency: 0.0,
            base_color_texture: None,
            normal_texture: None,
            normal_strength: 1.0,
            metallic_roughness_texture: None,
            alpha_cutoff: None,
            double_sided: false,
            height_texture: None,
            height_scale: 0.0,
            subsurface: 0.0,
            weathering: 0.0,
            decal: false,
            puddles: 0.0,
            waves: 0.0,
            flow: Vec2::ZERO,
            texture_region: None,
        }
    }
}

impl Material {
    pub fn color(color: Color) -> Self {
        Self {
            color,
            ..Default::default()
        }
    }

    /// Something that glows, like a flame, and isn't lit by anything else.
    pub fn emissive(color: Color) -> Self {
        Self {
            color: Color::BLACK,
            emissive: color,
            ..Default::default()
        }
    }
}

/// One level of detail: drawn while the camera is nearer than `max_distance`.
#[derive(Clone, Copy, Debug, Reflect)]
#[reflect(name = "mira.LodLevel")]
pub struct LodLevel {
    pub max_distance: f32,
    pub mesh: Handle<Mesh>,
    pub material: Material,
}

/// Swaps in simpler meshes as the camera moves away, instead of `Mesh3d`. Levels are ordered
/// nearest first; beyond the last one the entity isn't drawn at all.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.Lods")]
pub struct Lods(pub Vec<LodLevel>);

impl Component for Lods {}

impl Lods {
    pub fn pick(&self, distance: f32) -> Option<&LodLevel> {
        self.0.iter().find(|level| distance < level.max_distance)
    }
}

/// Keeps a mesh out of the shadow cascades, for things too thin or diffuse to cast.
#[derive(Clone, Copy, Debug, Default, Reflect)]
#[reflect(name = "mira.NotShadowCaster")]
pub struct NotShadowCaster;

impl Component for NotShadowCaster {}

/// A camera. The first active camera found is used.
///
/// By default it is a perspective camera with no far plane: everything in front of `near` is
/// drawn. Give it an `orthographic_height` and it is an orthographic one instead, as for a
/// strategy game or a map: things don't shrink with distance, and the view is that many
/// metres tall whatever the window's shape.
#[derive(Clone, Copy, Debug, Reflect)]
#[reflect(name = "mira.Camera", default)]
pub struct Camera {
    /// The vertical field of view, in radians, of a perspective camera.
    pub fov_y: f32,
    pub near: f32,
    pub active: bool,
    /// For an orthographic camera, how many metres of the world the view is tall.
    pub orthographic_height: Option<f32>,
    /// How far an orthographic camera sees. A perspective camera sees without limit.
    pub far: f32,
}

impl Component for Camera {}

impl Default for Camera {
    fn default() -> Self {
        Self {
            fov_y: 60f32.to_radians(),
            near: 0.1,
            active: true,
            orthographic_height: None,
            far: 2000.0,
        }
    }
}

impl Camera {
    /// An orthographic camera whose view is `height` metres tall.
    pub fn orthographic(height: f32) -> Self {
        Self {
            orthographic_height: Some(height),
            ..Self::default()
        }
    }

    /// Reversed-Z: depth runs from 1 at `near` to 0 at the horizon (perspective, infinitely
    /// far) or at `far` (orthographic).
    pub fn projection(&self, aspect_ratio: f32) -> Mat4 {
        // Settings that make no picture (no field of view, a near plane at the eye, near and
        // far the same) are made the nearest that do, so nothing downstream is NaN.
        let aspect_ratio = if aspect_ratio.is_finite() && aspect_ratio > 1e-4 { aspect_ratio } else { 1.0 };
        let near = if self.near.is_finite() && self.near > 1e-4 { self.near } else { 1e-4 };
        let far = if self.far.is_finite() && (self.far - near).abs() > 1e-3 { self.far } else { near + 1000.0 };
        let fov_y = if self.fov_y.is_finite() { self.fov_y.clamp(1e-3, std::f32::consts::PI - 1e-3) } else { 1.0 };
        match self.orthographic_height {
            Some(height) => {
                let height = if height.is_finite() && height > 1e-4 { height } else { 1e-4 };
                let (half_height, half_width) = (height * 0.5, height * 0.5 * aspect_ratio);
                // Near and far swapped, which is what reverses the depth.
                Mat4::orthographic_rh(
                    -half_width,
                    half_width,
                    -half_height,
                    half_height,
                    far,
                    near,
                )
            }
            None => Mat4::perspective_infinite_reverse_rh(fov_y, aspect_ratio, near),
        }
    }

    /// How the view widens with depth, and how wide it is to begin with: the tangent of half
    /// the vertical field of view and zero for a perspective camera, zero and half the
    /// view's height for an orthographic one.
    pub fn spread(&self) -> (f32, f32) {
        match self.orthographic_height {
            Some(height) => (0.0, height * 0.5),
            None => ((self.fov_y * 0.5).tan(), 0.0),
        }
    }

    /// The line of sight through a place in the picture, for the camera placed in the world by
    /// `placed`, in a picture `aspect` times as wide as it is tall: where it starts, and the
    /// way it goes (of no particular length). A place is counted from the picture's top-left
    /// corner, across and down, from 0 to 1.
    pub fn sight(&self, placed: Mat4, at: Vec2, aspect: f32) -> (Vec3, Vec3) {
        // From the middle: right and up are positive, the edges are at one.
        let (across, up) = (at.x * 2.0 - 1.0, 1.0 - at.y * 2.0);
        let (widening, half_height) = self.spread();
        // A perspective camera looks out from a point; an orthographic one, straight ahead from
        // wherever in its view the place is.
        let from = Vec3::new(across * half_height * aspect, up * half_height, 0.0);
        let along = Vec3::new(across * widening * aspect, up * widening, -1.0);
        (placed.transform_point3(from), placed.transform_vector3(along))
    }
}

/// The line of sight through the pointer: the mouse over the window, or else the first finger
/// down on the screen, as the active camera sees it. Worked out at the start of each frame; none
/// with no pointer, no window or no camera. A resource.
#[derive(Clone, Copy, Debug, Default)]
pub struct PointerSight(pub Option<(Vec3, Vec3)>);

impl PointerSight {
    /// Where the pointer points on the level plane at `height`, if it points at it at all.
    pub fn on_level(&self, height: f32) -> Option<Vec3> {
        let (from, along) = self.0?;
        if along.y.abs() < 1e-6 {
            return None;
        }
        let ahead = (height - from.y) / along.y;
        (ahead >= 0.0).then(|| from + along * ahead)
    }
}

fn follow_pointer(
    mut sight: ResMut<PointerSight>,
    mouse: Option<Res<crate::input::Mouse>>,
    touches: Option<Res<crate::touch::Touches>>,
    window: Option<Res<Window>>,
    cameras: Query<(&Camera, &GlobalTransform, Option<&ViewTarget>)>,
) {
    sight.0 = None;
    let Some(size) = window.map(|window| window.size().as_vec2()).filter(|size| size.x >= 1.0 && size.y >= 1.0) else {
        return;
    };
    let pointer = mouse.and_then(|mouse| mouse.position).or_else(|| touches.and_then(|touches| touches.iter().next().map(|finger| finger.position)));
    let Some(at) = pointer else {
        return;
    };
    // The camera the frame is seen through: the first active one drawing to the window.
    if let Some((camera, placed, _)) = cameras.iter().find(|(camera, _, target)| camera.active && target.is_none()) {
        sight.0 = Some(camera.sight(placed.0, at / size, size.x / size.y));
    }
}

/// The sun, shining along its entity's forward direction.
#[derive(Clone, Copy, Debug, Reflect)]
#[reflect(name = "mira.DirectionalLight", default)]
pub struct DirectionalLight {
    pub color: Color,
    /// Illuminance on a surface facing the light, in the same units as the sky's radiance.
    pub intensity: f32,
    pub shadows: bool,
}

impl Component for DirectionalLight {}

impl Default for DirectionalLight {
    fn default() -> Self {
        Self {
            color: Color::WHITE,
            intensity: 3.0,
            shadows: true,
        }
    }
}

impl Environment {
    /// A light matching the sun found in the sky image, pointed the way its light travels.
    pub fn sun_light(&self) -> (Transform, DirectionalLight) {
        let illuminance = self.sun_illuminance * self.intensity;
        let intensity = illuminance.max_element().max(1e-6);
        let color = illuminance / intensity;
        (
            Transform::IDENTITY.looking_at(-self.sun_direction, Vec3::Y),
            DirectionalLight {
                color: Color::rgb(color.x, color.y, color.z),
                intensity,
                shadows: true,
            },
        )
    }
}

/// Keeps a built-in sky about its sun: when the scene's light has turned from where the sky
/// has its sun, the sky is made again for where the light now comes from.
fn follow_sun(mut sky: ResMut<Environment>, lights: Query<(&DirectionalLight, &GlobalTransform)>) {
    let (Some(made_for), Some((_, light))) = (sky.follows(), lights.iter().next()) else {
        return;
    };
    let sun = -light.forward();
    // Half a degree: less can't be seen, and a sun that creeps doesn't remake the sky
    // every frame.
    if sun.is_finite() && sun.dot(made_for) < 0.999_96 {
        *sky = Environment::clear_sky(sun);
    }
}

/// Extra flat light from every direction, on top of the sky's.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.AmbientLight", default)]
pub struct AmbientLight {
    pub color: Color,
    pub intensity: f32,
}

impl Default for AmbientLight {
    fn default() -> Self {
        Self {
            color: Color::WHITE,
            intensity: 0.0,
        }
    }
}

/// Haze that thickens with distance and thins with height, lit by the sky. Off by default.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Fog", default)]
pub struct Fog {
    /// Extinction per metre at `base_height`.
    pub density: f32,
    /// How quickly the haze thins with height, per metre.
    pub height_falloff: f32,
    pub base_height: f32,
    /// Metres from the camera before the haze begins. Zero is ordinary atmosphere, thickening
    /// from the eye outward; a large value keeps everything nearby clear and hazes only the
    /// distance, for hiding the edge of a world.
    pub start: f32,
}

impl Default for Fog {
    fn default() -> Self {
        Self {
            density: 0.0,
            height_falloff: 0.01,
            base_height: 0.0,
            start: 0.0,
        }
    }
}

/// The radius of the planet the ground is part of, in metres, for haze that follows its round as far
/// as one sees from high up. Nought, as it is unless set, is flat ground without end.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlanetRadius(pub f32);

/// What the renderer needs from the world for one frame, collected by `extract`.
/// The draw code only ever sees this, never the ECS.
#[derive(Default)]
pub struct RenderFrame {
    /// The camera, nudged by this frame's sub-pixel jitter when TAA is on.
    pub view_proj: Mat4,
    /// The camera without the jitter.
    pub unjittered_view_proj: Mat4,
    /// Counts frames; noisy effects vary their pattern with it.
    pub frame_index: u32,
    /// This frame's jitter, in pixels.
    pub jitter: Vec2,
    /// Whether frames are blended over time (TAA).
    pub temporal: bool,
    pub camera_position: Vec3,
    pub camera_forward: Vec3,
    pub time: f32,
    pub exposure: f32,
    /// Toward the sun.
    pub sun_direction: Vec3,
    pub sun_color: Vec3,
    pub shadows: bool,
    pub ambient_color: Vec3,
    pub sky_rotation: f32,
    pub sky_intensity: f32,
    pub sh: [Vec3; 9],
    /// How large the sun's disk looks: its radius in radians.
    pub sun_radius: f32,
    pub fog: Fog,
    /// See `PlanetRadius`.
    pub planet_radius: f32,
    pub cascades: CascadeData,
    /// Whether the cascades' maps hold what the last frame drew into them.
    pub(crate) maps_hold: bool,
    /// The lamps, fires and torches there are, wherever they are.
    pub(crate) lights: Vec<lights::LocalLight>,
    /// What the shadow map of each light that casts shadows is drawn with.
    pub(crate) light_shadows: Vec<Mat4>,
    /// How far from the camera something may be and still cast a shadow that matters.
    pub(crate) shadow_reach: f32,
    /// The size the scene is drawn at, which is the picture's or less: see
    /// [`PostProcess::render_scale`].
    pub(crate) scene_size: (u32, u32),
    /// Skinned meshes to pose this frame.
    pub(crate) skinned: Vec<skin::SkinJob>,
    pub has_camera: bool,
    /// The doorway into a room bigger than what it stands in, where there is one.
    pub passage: Option<Passage>,
    /// How much to trace against the last frame's picture, and whether this frame may.
    pub(crate) screen: [f32; 4],
    pub(crate) traces_screen: bool,
    pub(crate) traces_now: bool,
    /// Screen probes, as asked for, where this frame can have them; and whether they hold
    /// light this frame (see `screen_probes`).
    pub(crate) screen_probes: Option<ScreenProbeSettings>,
    pub(crate) screen_probes_now: bool,
    /// Panes of glass, the furthest first.
    pub(crate) panes: Vec<glass::Pane>,
    /// Sheets of water, and which of them the view sees, the nearest first.
    pub(crate) waters: Vec<water::Sheet>,
    pub(crate) waters_seen: Vec<u32>,
    /// The camera this frame is seen through, when it is not the active one: a view with a
    /// target of its own (see `views`).
    pub(crate) through: Option<crate::ecs::Entity>,
    /// The camera a frame ago, without the jitter.
    pub(crate) previous_view_proj: Mat4,
    /// Whether everything was moved at once since the last frame, and the game's own numbers
    /// for its shaders (see `shift`).
    pub(crate) shifted: bool,
    pub(crate) shift: Option<Mat4>,
    pub(crate) game: [glam::Vec4; 8],
    /// The meshes in view that are not where they were (see `motion`).
    pub(crate) moved: Vec<motion::Moved>,
    /// The sky that goes with the hour, where there is one.
    pub(crate) heavens: sky::Heavens,
}

/// A function that records draw calls. In the main pass the view is bound at group 0; in the
/// shadow pass group 0 is the cascade's light matrix.
pub type DrawFn = fn(&World, &mut wgpu::RenderPass<'_>);

/// Draws over the finished frame: after tone mapping, straight onto what is shown (or saved
/// in a screenshot), in display colours. This is where a user interface goes. Each is given
/// the world and the frame's view, and submits its own work.
pub type Overlay = fn(&mut World, &wgpu::TextureView);

/// Overlays, drawn in order after everything else. Push one to add a layer on top.
#[derive(Default)]
pub struct Overlays(pub Vec<Overlay>);

/// Opaque draws in the main pass, run in order. Plugins push their own to add a pipeline.
#[derive(Default)]
pub struct DrawFunctions(pub Vec<DrawFn>);

/// Blended draws, after everything opaque and the sky.
#[derive(Default)]
pub struct TransparentDrawFunctions(pub Vec<DrawFn>);

/// Draws into each shadow cascade. Pipelines here use `ShadowMaps::layout` at group 0 and
/// `shadow_depth_state()`.
#[derive(Default)]
pub struct ShadowDrawFunctions(pub Vec<DrawFn>);

/// Draws how far across the picture things have moved since the last frame that are not meshes
/// with a `Transform`: see [`MotionDraw`]. Used by the blend over time.
#[derive(Default)]
pub struct MotionDrawFunctions(pub Vec<MotionDraw>);

/// What a plugin's own pipeline has that moves by itself, as blades of grass do. Its pipeline
/// draws again what it drew in the main pass, against the depth that left (compare with
/// [`DEPTH_COMPARE`], write none), into a target of [`MOTION_FORMAT`]: where each point is now
/// less where it was a frame ago, both without the jitter, across the picture from 0 to 1 and
/// down. Its fragments that are not drawn leave the target as it is. It binds all it needs.
#[derive(Clone, Copy)]
pub struct MotionDraw {
    /// Whether there is any this frame: with none of it anywhere the pass is not run.
    pub wanted: fn(&World) -> bool,
    pub draw: DrawFn,
}

struct SkyRenderer {
    pipeline: wgpu::RenderPipeline,
    gpu_environment: GpuEnvironment,
    /// The sky that goes with the hour, shown in its place while there is one.
    painted: Option<sky::Painted>,
}

impl SkyRenderer {
    fn shown(&self) -> &GpuEnvironment {
        self.painted.as_ref().map_or(&self.gpu_environment, |painted| &painted.shown)
    }
}

fn init_gpu(world: &mut World) {
    // As this device's lighting tier traces them: a phone's probes are coarser, and kept to the
    // frame target.
    let rt_settings = world.get_resource::<RayTracingSettings>().copied().unwrap_or_default().as_traced();
    // Whether the scene is multisampled is settled before anything is made to draw it.
    let multisampled = match std::env::var("MIRA_MSAA").as_deref() {
        Ok("0") => false,
        Ok(_) => true,
        Err(_) => world.get_resource::<Multisampling>().copied().unwrap_or_default().0,
    };
    gpu::set_multisampling(multisampled);
    scene_targets(world.resource_mut::<RenderGraph>());
    let hosted = world.contains_resource::<Host>();
    let mut gpu = match world.remove_resource::<Host>() {
        // A host's device, and no window: frames go to a texture the host shows.
        Some(host) => Gpu::hosted(host.device, host.queue, host.format, host.width, host.height),
        None => {
            let window = world.resource::<Window>().handle().clone();
            let vsync = world
                .get_resource::<WindowSettings>()
                .is_none_or(|s| s.vsync);
            // `MIRA_SOFT_TRACE=force` opens the card without ray queries, to see the software
            // tracing a card without them gets.
            let queries = rt_settings.enabled && !matches!(std::env::var("MIRA_SOFT_TRACE").as_deref(), Ok("force" | "none"));
            pollster::block_on(Gpu::new(window, vsync, queries))
                .expect("failed to initialize the GPU")
        }
    };
    // A host's device may trace rays the game didn't ask for.
    gpu.ray_tracing &= rt_settings.enabled;
    // Without ray queries, light probes asked for trace rays in software, where allowed.
    // `MIRA_SOFT_TRACE=0` turns that off, `=1` on (on a phone, say), `=force` on and the
    // card's ray queries off, `=none` both off, as on a card without them before.
    let soft_allowed = match std::env::var("MIRA_SOFT_TRACE").as_deref() {
        Ok("0" | "none") => false,
        Ok("1" | "force") => true,
        _ => rt_settings.software,
    };
    gpu.soft_tracing = !gpu.ray_tracing && rt_settings.enabled && soft_allowed && rt_settings.probes.is_some();
    // A phone's shaders read the light probes without their visibility, which costs too much
    // there. Settled before any shader is built.
    gpu.phone_lighting = rt_settings.tier == LightingTier::Phone;
    let active = ActiveRender::resolve(&rt_settings, gpu.ray_tracing, gpu.soft_tracing, hosted);
    if let Some(why) = &active.fallback {
        log::info!("lit without ray tracing: {why}");
    }
    if gpu.soft_tracing {
        log::info!("light probes trace rays in software");
    }
    if let (true, Some(grid)) = (active.probes, rt_settings.probes.filter(|_| rt_settings.tier == LightingTier::Phone)) {
        let budget = match rt_settings.tier.governor(rt_settings.frame_target_ms, &grid) {
            Some(g) => {
                let timed = if card_clock::can_stamp(&gpu.device) { "the card's time of a frame" } else { "frames (the card has no clock)" };
                format!("{} rays a frame to start, kept to {timed} under {:.1} ms", g.budget().unwrap_or(0), g.target_ms())
            }
            None => format!("{} rays a frame, with no governor", grid.rays_per_frame),
        };
        log::info!("lighting tier phone: probes {} m apart, {} rays each, {budget}", grid.spacing, grid.rays);
    }
    world.insert_resource(active);
    let rt = (gpu.ray_tracing || gpu.soft_tracing).then(|| {
        let white = Image::solid([255, 255, 255, 255], true).upload(&gpu.device, &gpu.queue);
        if gpu.ray_tracing {
            RayTracing::new(&gpu, rt_settings, white)
        } else {
            RayTracing::software(&gpu, rt_settings, white)
        }
    });
    // Pictures loaded by name are compressed for the card, where it can hold them so.
    // `MIRA_COMPRESS=0` leaves them as plain pixels.
    let compress = Processed::supported(&gpu.device) && std::env::var("MIRA_COMPRESS").map_or(true, |v| v != "0");
    if let Some(server) = world.get_resource_mut::<AssetServer>() {
        server.compress = compress;
    }
    if !world.contains_resource::<Environment>() {
        world.insert_resource(Environment::gradient(Vec3::new(-0.5, 0.6, 0.4)));
    }
    let resolution = world.resource::<ShadowSettings>().resolution;
    let shadows = ShadowMaps::new(&gpu, resolution);
    let gpu_environment = GpuEnvironment::new(&gpu.device, &gpu.queue, world.resource::<Environment>());
    let view = ViewBinding::new(&gpu, &shadows, &gpu_environment, rt.as_ref());
    let renderer = MeshRenderer::new(&gpu, &view, &shadows);
    if rt.is_some() {
        world.insert_resource(ProbeBaker::new(&gpu, &view.layout));
        world.insert_resource(screen_probes::ScreenProbes::new(&gpu, &view.layout));
    }
    let sky = SkyRenderer {
        pipeline: sky_pipeline(&gpu, &view),
        gpu_environment,
        painted: None,
    };
    world.resource_mut::<ShaderReload>().0.push(rebuild_pipelines);
    world.insert_resource(PostRenderer::new(&gpu));
    world.insert_resource(taa::Taa::new(&gpu));
    world.insert_resource(screen_trace::ScreenTracer::new(&gpu, &view));
    world.insert_resource(glass::GlassRenderer::new(&gpu, &view));
    world.insert_resource(water::WaterRenderer::new(&gpu, &view));
    world.insert_resource(skin::Skinner::new(&gpu));
    world.insert_resource(volumetric::Shafts::new(&gpu, &view.layout));
    world.insert_resource(sky);
    world.insert_resource(gpu);
    world.insert_resource(shadows);
    world.insert_resource(view);
    world.insert_resource(renderer);
    if let Some(rt) = rt {
        world.insert_resource(rt);
    }
}

/// Rebuilds everything the engine's own renderers make from shaders.
fn rebuild_pipelines(world: &World) -> Option<shaders::Install> {
    let gpu = world.resource::<Gpu>();
    let view = world.resource::<ViewBinding>();
    let meshes = MeshRenderer::new(gpu, view, world.resource::<ShadowMaps>());
    let sky = sky_pipeline(gpu, view);
    let post = PostRenderer::new(gpu);
    let taa = taa::Taa::new(gpu);
    let panes = glass::GlassRenderer::new(gpu, view);
    let mut waters = water::WaterRenderer::new(gpu, view);
    let tracer = screen_trace::ScreenTracer::new(gpu, view);
    let skinner = skin::Skinner::new(gpu);
    let shafts = volumetric::Shafts::new(gpu, &view.layout);
    Some(Box::new(move |world: &mut World| {
        world.resource_mut::<MeshRenderer>().adopt_pipelines(meshes);
        world.resource_mut::<SkyRenderer>().pipeline = sky;
        world.resource_mut::<skin::Skinner>().adopt_pipeline(skinner);
        // These keep nothing that can't be made again; the frame history just starts over.
        world.insert_resource(post);
        world.insert_resource(taa);
        world.insert_resource(tracer);
        world.insert_resource(panes);
        if let Some(last) = world.remove_resource::<water::WaterRenderer>() {
            waters.go_on_from(last);
        }
        world.insert_resource(waters);
        world.insert_resource(shafts);
    }))
}

fn sky_pipeline(gpu: &Gpu, view: &ViewBinding) -> wgpu::RenderPipeline {
    let device = &gpu.device;
    let shader = gpu.shader(crate::shader!("sky.wgsl"));
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("sky layout"),
        bind_group_layouts: &[Some(&view.layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("sky pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: Some(main_depth_state(false)),
        multisample: main_multisample(false),
        multiview_mask: None,
        cache: None,
    })
}

fn resize(mut gpu: ResMut<Gpu>, mut events: EventReader<WindowResized>) {
    if let Some(size) = events.read().last() {
        gpu.resize(size.width, size.height);
    }
}

/// What the renderer was asked to light a scene with, and what it lights it with on this
/// device, so that an editor, a player and a test can say why two pictures of one scene differ.
/// Made when the renderer starts; `screen_tracing` is kept up to date every frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActiveRender {
    /// The game asked for rays to be traced (`RayTracingSettings::enabled`).
    pub ray_tracing_requested: bool,
    /// Rays are traced for shadows, reflections and light probes.
    pub ray_tracing: bool,
    /// Light probes are baked: asked for, and rays are traced.
    pub probes: bool,
    /// The light probes trace their rays in software, the card having no ray queries.
    pub soft_probes: bool,
    /// This frame is traced against the last one on screen instead (`ScreenTracing`).
    pub screen_tracing: bool,
    /// Light is gathered at the screen as well as through the light probes
    /// (`ScreenProbeSettings`). Kept up to date every frame.
    pub screen_probes: bool,
    /// Why rays the game asked for aren't traced, if they aren't.
    pub fallback: Option<String>,
    /// How much live lighting the device is given (`RayTracingSettings::tier`, or
    /// `MIRA_LIGHTING_TIER`).
    pub lighting_tier: LightingTier,
}

impl ActiveRender {
    fn resolve(asked: &RayTracingSettings, traced: bool, soft: bool, hosted: bool) -> Self {
        let fallback = match (asked.enabled, traced) {
            (true, false) if hosted => Some("the program showing the game opened its graphics device without ray queries".to_string()),
            (true, false) => Some("this graphics card or its driver has no ray queries (Mira traces rays on Vulkan only)".to_string()),
            _ => None,
        };
        Self {
            ray_tracing_requested: asked.enabled,
            ray_tracing: traced,
            probes: (traced || soft) && asked.probes.is_some(),
            soft_probes: soft && !traced && asked.probes.is_some(),
            screen_tracing: false,
            screen_probes: false,
            fallback,
            lighting_tier: asked.tier,
        }
    }
}

/// The doorway into another space, and whether the frame is traced against the last one.
#[allow(clippy::too_many_arguments)]
fn extract_beside(
    mut frame: ResMut<RenderFrame>,
    gpu: Res<Gpu>,
    post: Res<PostProcess>,
    passage: Option<Res<Passage>>,
    tracing: Option<Res<ScreenTracing>>,
    gathering: Option<Res<ScreenProbeSettings>>,
    cameras: Query<(&Camera, Option<&ViewTarget>)>,
    mut active: Option<ResMut<ActiveRender>>,
) {
    frame.passage = passage.as_deref().copied();
    let tracing = tracing.as_deref().copied().unwrap_or_default();
    frame.screen = tracing.uniform();
    // Only the window's own view keeps its last frame, and only a perspective camera's.
    let seen_through = cameras.iter().find(|(camera, target)| camera.active && target.is_none());
    let perspective = seen_through.is_some_and(|(camera, _)| camera.orthographic_height.is_none());
    frame.traces_screen = tracing.is_on() && post.taa && !gpu.ray_tracing && frame.through.is_none() && perspective;
    // A phone's lighting has no screen probes: they cost too much there.
    let phone = active.as_deref().is_some_and(|active| active.lighting_tier == LightingTier::Phone);
    frame.screen_probes = screen_probes::wanted(gathering.as_deref(), gpu.ray_tracing || gpu.soft_tracing, &frame).filter(|_| !phone);
    if let Some(active) = active.as_deref_mut().filter(|_| frame.through.is_none()) {
        active.screen_tracing = frame.traces_screen;
        active.screen_probes = frame.screen_probes.is_some();
    }
}

/// Puts on the card what the lighting reads beside the scene: the room's own light when it
/// is another one, and the last frame, where this one is traced against it.
fn prepare_beside(gpu: Res<Gpu>, mut frame: ResMut<RenderFrame>, mut view: ResMut<ViewBinding>, room: Option<Res<RoomLight>>, tracer: Res<screen_trace::ScreenTracer>, taa: Res<taa::Taa>) {
    if let Some(room) = room.as_deref().filter(|room| room.generation != view.room_generation) {
        (view.beside.probes, view.beside.room_picture) = room.upload(&gpu);
        view.room_generation = room.generation;
        view.room = Some(room.uniform());
        view.stale = true;
    } else if room.is_none() && view.room.is_some() {
        // Taken away: nothing is lit from it any more.
        (view.room, view.room_generation, view.stale) = (None, 0, true);
    }
    let last = tracer.last().zip(taa.last()).filter(|_| frame.traces_screen);
    frame.traces_now = last.is_some();
    view.look_back(last.map(|(depth, color)| (depth.clone(), color.clone())));
}

#[allow(clippy::too_many_arguments)]
fn extract(
    mut frame: ResMut<RenderFrame>,
    gpu: Res<Gpu>,
    time: Res<Time>,
    ambient: Res<AmbientLight>,
    (fog, planet): (Res<Fog>, Res<PlanetRadius>),
    (environment, show): (Res<Environment>, Res<sky::SkyShow>),
    shadow_settings: Res<ShadowSettings>,
    post: Res<PostProcess>,
    cameras: Query<(&Camera, &GlobalTransform, Option<&ViewTarget>)>,
    lights: Query<(&DirectionalLight, &GlobalTransform)>,
    lamps: Query<(&PointLight, &GlobalTransform, Option<&Within>)>,
    spots: Query<(&SpotLight, &GlobalTransform, Option<&Within>)>,
) {
    let frame = &mut *frame;
    frame.time = time.elapsed_secs();
    frame.exposure = post.exposure;
    frame.fog = *fog;
    frame.planet_radius = planet.0;
    frame.ambient_color = ambient.color.to_vec3() * ambient.intensity;
    frame.sh = environment.sh;
    frame.sun_radius = environment.sun_radius.max(1e-4);
    frame.sky_rotation = environment.rotation;
    frame.sky_intensity = environment.intensity;

    match lights.iter().next() {
        Some((light, transform)) => {
            frame.sun_direction = -transform.forward();
            frame.sun_color = light.color.to_vec3() * light.intensity;
            frame.shadows = light.shadows && shadow_settings.enabled;
        }
        None => {
            frame.sun_direction = Vec3::Y;
            frame.sun_color = Vec3::ZERO;
            frame.shadows = false;
        }
    }

    // A sky that goes with the hour has a sun and a moon of its own, which light the scene
    // while it is there; the scene's light and its sky are as they were when it goes.
    frame.heavens = sky::Heavens::default();
    if let Some(lit) = &show.now {
        (frame.sun_direction, frame.sun_color, frame.sh, frame.heavens) = (lit.toward, lit.light, lit.sh, lit.heavens);
        (frame.sky_rotation, frame.sky_intensity) = (0.0, 1.0);
        frame.shadows = shadow_settings.enabled && lit.light != Vec3::ZERO;
        frame.exposure *= lit.exposure;
        if fog.density == 0.0 {
            frame.fog = lit.haze;
        }
    }

    // A view of its own is seen through its camera; the frame, through the active camera
    // that has no such view.
    let camera = match frame.through {
        Some(camera) => cameras.get(camera),
        None => cameras.iter().find(|(camera, _, target)| camera.active && target.is_none()),
    };
    frame.has_camera = camera.is_some();
    if let Some((camera, transform, _)) = camera {
        let view = transform.0.inverse();
        let projection = camera.projection(gpu.aspect_ratio());
        frame.previous_view_proj = frame.unjittered_view_proj;
        frame.unjittered_view_proj = projection * view;
        frame.temporal = post.taa;
        frame.frame_index = frame.frame_index.wrapping_add(1);
        frame.jitter = if post.taa { taa::jitter(frame.frame_index) } else { Vec2::ZERO };
        // A shift of the whole image by the jitter, in clip space.
        frame.scene_size = post.scene_size(gpu.config.width, gpu.config.height);
        let size = Vec2::new(frame.scene_size.0 as f32, frame.scene_size.1 as f32);
        let shift = frame.jitter * 2.0 / size;
        frame.view_proj = Mat4::from_translation(Vec3::new(shift.x, -shift.y, 0.0)) * projection * view;
        frame.camera_position = transform.translation();
        frame.camera_forward = transform.forward();
        let before = frame.cascades;
        frame.cascades = CascadeData::compute(
            &shadow_settings,
            transform.0,
            camera.spread(),
            gpu.aspect_ratio(),
            camera.near,
            frame.sun_direction,
        );
        // Only maps that were drawn hold anything, and another view draws them for itself.
        if std::mem::take(&mut frame.maps_hold) && frame.shadows && frame.through.is_none() {
            let index = frame.frame_index;
            frame.cascades.keep(&before, &shadow_settings, index);
        }
    }

    frame.lights.clear();
    frame.lights.extend(lamps.iter().map(|(lamp, at, within)| lights::LocalLight { in_room: within == Some(&Within::Room), ..lights::LocalLight::point(at.translation(), lamp) }));
    frame.lights.extend(spots.iter().map(|(spot, at, within)| lights::LocalLight { in_room: within == Some(&Within::Room), ..lights::LocalLight::spot(at.translation(), at.forward(), spot) }));
    // A room behind a shut door lights nothing that is seen, and its maps need not be drawn.
    if frame.passage.is_some_and(|passage| passage.hidden()) {
        frame.lights.retain(|light| !light.in_room);
    }
    frame.moved.clear();
    // Casters beyond this can't shadow anything the cascades cover.
    frame.shadow_reach = shadow_settings.max_distance * 1.2 + 40.0;
}

/// What is read of an entity to work out what it draws.
type Drawable = (
    Option<&'static Mesh3d>,
    Option<&'static Lods>,
    &'static GlobalTransform,
    Option<&'static Material>,
    Option<&'static NotShadowCaster>,
    Option<&'static Surface>,
    Option<&'static Within>,
);

/// Entities from which something that bears on what they draw has been taken away, or which
/// are gone altogether, since instances were last brought up to date. Hooks fill it.
#[derive(Default)]
pub(crate) struct Undrawn(Vec<crate::ecs::Entity>);

fn undrawn(world: &mut World, entity: crate::ecs::Entity) {
    if let Some(undrawn) = world.get_resource_mut::<Undrawn>() {
        undrawn.0.push(entity);
    }
}

/// Brings the instances on the card up to date with the entities: only those whose transform,
/// mesh, material, levels of detail or surface have been written since this last ran, and
/// those that have lost one of them. Nothing is done for the rest.
#[allow(clippy::too_many_arguments)]
fn sync_instances(
    time: Res<Time>,
    mut renderer: ResMut<MeshRenderer>,
    mut undrawn: ResMut<Undrawn>,
    moved: Query<(crate::ecs::Entity, &GlobalTransform), crate::ecs::Changed<GlobalTransform>>,
    painted: Query<crate::ecs::Entity, crate::ecs::Changed<Material>>,
    meshed: Query<crate::ecs::Entity, crate::ecs::Changed<Mesh3d>>,
    levelled: Query<crate::ecs::Entity, crate::ecs::Changed<Lods>>,
    surfaced: Query<crate::ecs::Entity, crate::ecs::Changed<Surface>>,
    unshadowed: Query<crate::ecs::Entity, crate::ecs::Added<NotShadowCaster>>,
    placed: Query<crate::ecs::Entity, crate::ecs::Changed<Within>>,
    drawables: Query<Drawable>,
) {
    renderer.scene.begin(time.frame_count());
    // In order, and each once: an entity's parts lie near its neighbours' in the card's
    // copy, which is then written through from end to end.
    let mut touched: Vec<crate::ecs::Entity> = std::mem::take(&mut undrawn.0);
    touched.extend(painted.iter().chain(meshed.iter()).chain(levelled.iter()).chain(surfaced.iter()).chain(unshadowed.iter()).chain(placed.iter()));
    touched.sort_unstable();
    // Most of what changes in a frame has only moved, and of that only where it is is
    // brought up to date. What has changed otherwise, or draws nothing yet, is gone through
    // whole.
    let otherwise = touched.len();
    for (entity, transform) in &moved {
        if touched[..otherwise].binary_search(&entity).is_ok() || !renderer.scene.moved(entity, transform.0) {
            touched.push(entity);
        }
    }
    touched.sort_unstable();
    touched.dedup();
    let mut parts: Vec<instances::Part> = Vec::new();
    for entity in touched {
        // Gone, or with nothing left to draw it by.
        let Some((mesh, lods, transform, material, no_shadow, surface, within)) = drawables.get(entity) else {
            renderer.scene.forget(entity);
            continue;
        };
        let surface = surface.map_or(0, |surface| renderer.surface(&surface.shader));
        let part = |mesh: Handle<Mesh>, material: Material, seen: (f32, f32)| instances::Part {
            key: BatchKey::new(mesh.id(), &material, surface),
            model: transform.0,
            material,
            seen,
            casts_shadow: no_shadow.is_none() && !material.decal,
            within: within.copied().unwrap_or_default(),
        };
        parts.clear();
        match (lods, mesh) {
            // A level is seen from where the one before it ends to where it ends itself.
            (Some(lods), _) => {
                let mut from = 0.0;
                for level in &lods.0 {
                    parts.push(part(level.mesh, level.material, (from, level.max_distance)));
                    from = level.max_distance.max(from);
                }
            }
            (None, Some(mesh)) => parts.push(part(mesh.0, material.copied().unwrap_or_default(), (0.0, f32::INFINITY))),
            (None, None) => {}
        }
        renderer.scene.set(entity, &parts);
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare(    gpu: Res<Gpu>,
    mut view: ResMut<ViewBinding>,
    mut sky: ResMut<SkyRenderer>,
    (environment, mut show): (Res<Environment>, ResMut<sky::SkyShow>),
    shadows: Res<ShadowMaps>,
    mut renderer: ResMut<MeshRenderer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut frame: ResMut<RenderFrame>,
    rt: Option<ResMut<RayTracing>>,
    mut skinner: ResMut<skin::Skinner>,
    mode: Res<ViewMode>,
) {
    let mut rt = rt;
    if sky.gpu_environment.generation != environment.generation {
        sky.gpu_environment = GpuEnvironment::new(&gpu.device, &gpu.queue, &environment);
        view.stale = true;
    }
    view.stale |= sky::Painted::keep_up(&mut sky.painted, &gpu, &mut show);
    if std::mem::take(&mut view.stale) {
        view.rebind(&gpu, &shadows, sky.shown(), rt.as_deref());
    }
    // The lights with a place, sorted into the cells of this view.
    let lookout = lights::Lookout { view_proj: frame.view_proj, camera: frame.camera_position, forward: frame.camera_forward };
    // Those that cast shadows are given their maps first, so that each is told which is its
    // own. What a light's map takes in is decided on the card, so only where it can.
    let camera = frame.camera_position;
    frame.light_shadows = if renderer.decides_on_card() { lights::shadowed(&mut frame.lights, camera) } else { Vec::new() };
    shadows.write_lights(&gpu, &frame.light_shadows);
    if view.write_lights(&gpu, &lights::LightGrid::build(&frame.lights, &lookout)) {
        view.rebind(&gpu, &shadows, sky.shown(), rt.as_deref());
    }
    if let Some(rt) = rt.as_deref_mut() {
        rt.probes.follow(frame.camera_position);
    }
    let probes = match (rt.as_deref(), view.room) {
        (Some(rt), _) => {
            let [first, counts] = rt.probes.uniform();
            [first, counts, [0.0; 4], [1.0; 4]]
        }
        (None, Some(room)) => room,
        (None, None) => [[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 0.0], [0.0; 4], [1.0; 4]],
    };
    view.write(&gpu, &frame, *mode, sky.shown().mip_count, &shadows, probes);
    renderer.wireframe = *mode == ViewMode::Wireframe;
    shadows.write(&gpu, &frame.cascades);
    renderer.sync_meshes(&gpu, &mut meshes);
    renderer.sync_images(&gpu, &mut images);
    let from = instances::Viewpoint {
        view_proj: frame.view_proj,
        camera: frame.camera_position,
        cascades: if frame.shadows { frame.cascades.matrices.to_vec() } else { vec![] },
        shadow_reach: frame.shadow_reach,
        blended: frame.temporal && !frame.shifted,
        lights: frame.light_shadows.clone(),
        rooms: lights::rooms(&frame.lights),
        spaces: frame.passage.map_or(3, |passage| passage.seen(&instances::unit_planes(frame.view_proj))),
    };
    skinner.bound(&mut renderer, &meshes, &frame.skinned);
    renderer.prepare_draws(&gpu, &mut frame, &from);
    if from.blended {
        // A figure a skeleton bends moves though its entity stands still.
        let still: Vec<motion::Moved> = frame
            .skinned
            .iter()
            .filter(|job| !frame.moved.iter().any(|moved| moved.mesh == job.mesh))
            .map(|job| motion::Moved { mesh: job.mesh, model: job.model, was: job.model, within: job.within })
            .collect();
        frame.moved.extend(still);
    }
    skinner.prepare(&gpu, &renderer, &meshes, &frame.skinned);

    // Everything opaque near enough to matter is in the traced scene, seen or not: what's
    // behind the camera still casts shadows and shows in reflections. It keeps what it has:
    // only the instances that changed are looked at, and those the camera's moving has
    // brought within the rays' reach, taken out of it, or changed the level of detail of.
    if let Some(rt) = rt.as_deref_mut() {
        let (camera, reach) = (frame.camera_position, rt.settings.max_distance);
        let mut touched = renderer.scene.take_traced_changes();
        touched.append(&mut rt.again);
        touched.extend(renderer.scene.within(camera, reach).filter(|(number, within)| *within != rt.known(*number)).map(|(number, _)| number));
        touched.sort_unstable();
        touched.dedup();
        for number in touched {
            let Some(object) = renderer.scene.traced(number).filter(|_| renderer.scene.is_within(number, camera, reach)) else {
                rt.leave_out(number, false);
                continue;
            };
            // Cut-out and decal surfaces are not for rays. Moving water stays out too: its
            // traced copy would be frozen flat while the surface ripples through it.
            if object.material.alpha_cutoff.is_some() || object.material.decal || object.material.waves > 0.0 {
                rt.leave_out(number, true);
                continue;
            }
            let id = object.mesh;
            let skinned = frame.skinned.iter().any(|job| job.mesh == id);
            // A scene traced in software can't follow vertices the card poses: figures stay
            // out of it, as small as they are beside the walls the light bounces from.
            if skinned && rt.is_soft() {
                rt.leave_out(number, true);
                continue;
            }
            let geometry = if skinned {
                match (meshes.get_by_id(id), renderer.vertex_buffer(id), renderer.index_buffer(id)) {
                    (Some(mesh), Some(vertices), Some(indices)) => Some(rt.skinned_geometry(&gpu, id, mesh, vertices, indices)),
                    _ => None,
                }
            } else {
                rt.mesh_geometry(&gpu, &meshes, id)
            };
            let Some(geometry) = geometry else {
                rt.leave_out(number, true);
                // A mesh that is not there yet may come: looked for again next frame. One
                // with no triangles never will.
                if meshes.get_by_id(id).is_none_or(|mesh| !mesh.indices.is_empty()) {
                    rt.again.push(number);
                }
                continue;
            };
            let m = object.material;
            // Traced in software, a surface is its colour times its texture's mean colour.
            if rt.is_soft() {
                let mean = m.base_color_texture.map_or([1.0; 3], |t| raytrace::mean_color(&images, t.id()));
                let color = [m.color.r * mean[0], m.color.g * mean[1], m.color.b * mean[2], m.color.a];
                let material = raytrace::HitMaterial {
                    color,
                    emissive: [m.emissive.r, m.emissive.g, m.emissive.b, 0.0],
                    texture: 0,
                    roughness: m.roughness,
                    metallic: m.metallic,
                    ..raytrace::HitMaterial::plain(m.color)
                };
                rt.place(number, geometry, object.model, material);
                continue;
            }
            let texture = m.base_color_texture.map_or(0, |t| rt.texture_slot(t.id(), renderer.image_view(t.id())));
            // Shown plain until its texture is on the card, and looked at again then.
            if m.base_color_texture.is_some_and(|t| renderer.image_view(t.id()).is_none()) {
                rt.again.push(number);
            }
            let material = raytrace::HitMaterial {
                color: m.color.to_array(),
                emissive: [m.emissive.r, m.emissive.g, m.emissive.b, 0.0],
                texture,
                roughness: m.roughness,
                metallic: m.metallic,
                ..raytrace::HitMaterial::plain(m.color)
            };
            rt.place(number, geometry, object.model, material);
        }
        rt.upload(&gpu);
        view.say_traced(&gpu, rt.any_moving());
        if rt.generation != view.rt_generation {
            view.rt_generation = rt.generation;
            view.rebind(&gpu, &shadows, sky.shown(), Some(rt));
        }
    }
}

/// Collects the skinned meshes to pose this frame.
fn extract_skins(mut frame: ResMut<RenderFrame>, skinned: Query<(&Mesh3d, &Skinned, Option<&GlobalTransform>, Option<&Within>)>) {
    frame.skinned.clear();
    for (mesh, skin, at, within) in &skinned {
        let palette = skin.palette.lock().unwrap_or_else(|e| e.into_inner()).clone();
        frame.skinned.push(skin::SkinJob {
            mesh: mesh.0.id(),
            source: skin.source.id(),
            weights: skin.weights.clone(),
            palette,
            model: at.map_or(Mat4::IDENTITY, |at| at.0),
            within: within.copied().unwrap_or_default(),
        });
    }
}

/// Advances every animator and recomputes its palette.
fn animate(time: Res<Time>, mut animators: Query<&mut Animator, crate::ecs::Without<AnimationGraph>>) {
    let dt = time.delta_secs();
    for mut animator in &mut animators {
        animator.update(dt);
    }
}

fn draw_meshes(world: &World, pass: &mut wgpu::RenderPass<'_>) {
    world.resource::<MeshRenderer>().draw(pass);
}

fn draw_mesh_shadows(world: &World, pass: &mut wgpu::RenderPass<'_>) {
    world.resource::<MeshRenderer>().draw_shadows(pass);
}

fn draw_sky(world: &World, pass: &mut wgpu::RenderPass<'_>) {
    pass.set_pipeline(&world.resource::<SkyRenderer>().pipeline);
    pass.draw(0..3, 0..1);
}

/// Records the shadow cascades, the main HDR pass and post-processing, then presents.
fn render(world: &mut World) {
    let has_camera = world.resource::<RenderFrame>().has_camera;
    // The order the frame's passes run in, and the targets the graph makes for them.
    let (passes, mut views) = world.resource_scope(|world, graph: &mut RenderGraph| {
        let gpu = world.resource::<Gpu>();
        let scene = world.resource::<RenderFrame>().scene_size;
        (graph.ordered(), graph.views(&gpu.device, (gpu.config.width, gpu.config.height), scene))
    });
    let mut passes = match passes {
        Ok(passes) => passes,
        Err(circle) => {
            log::error!("{circle}; nothing is drawn until one of them is taken out");
            return;
        }
    };
    // With no camera there is no scene to draw, but a game still loading has something to say,
    // and what was written to the card this frame must be sent: unsent it is kept, frame upon
    // frame. Showing the frame also keeps the game to the pace of the display.
    if !has_camera {
        passes.retain(|(name, _)| *name == "overlays");
    }
    let gpu = world.resource::<Gpu>();
    // Without a frame to draw in (the window hidden, or the screen locked), draw off screen
    // instead, so the world still renders and screenshots can still be taken.
    use wgpu::CurrentSurfaceTexture as Frame;
    let output = match gpu.surface.as_ref().map(|surface| surface.get_current_texture()) {
        // No window at all: a host shows what is drawn off screen.
        None => None,
        Some(Frame::Success(output) | Frame::Suboptimal(output)) => Some(output),
        Some(Frame::Lost | Frame::Outdated) => {
            world.resource_mut::<Gpu>().reconfigure();
            return;
        }
        Some(Frame::Timeout) => return,
        Some(why @ (Frame::Occluded | Frame::Validation)) => {
            if !world.contains_resource::<Offscreen>() {
                log::warn!("no frame from the window ({why:?}); drawing off screen");
            }
            None
        }
    };
    if output.is_none() {
        let (w, h) = (gpu.config.width, gpu.config.height);
        let stale = world.get_resource::<Offscreen>().is_none_or(|o| o.0.width() != w || o.0.height() != h);
        if stale {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("offscreen frame"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: gpu.config.format,
                // Read back for screenshots, and sampled by a host that shows the frame.
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                // So a host can also read the frame as the bytes that were stored: see
                // `frame_texture`.
                view_formats: &[gpu.config.format.remove_srgb_suffix()],
            });
            world.insert_resource(Offscreen(texture));
        }
    }
    // What the passes take is timed twice over: here, recording their work, and on the card,
    // which says a few frames later how long it took to do it.
    let mut clock = world.remove_resource::<CardClock>().unwrap_or_else(|| CardClock::new(world.resource::<Gpu>()));
    let on_card = clock.answer();
    // A governor of the light probes' rays, where it times the card, is given the card's time
    // of a frame of the window's own, with the budget that frame was traced at.
    if let Some((times, Some(generation))) = &on_card {
        if let Some(governed) = world.get_resource_mut::<RayTracing>().and_then(|rt| rt.governor.as_mut()) {
            let took: std::time::Duration = times.iter().map(|(_, took)| *took).sum();
            governed.card(took.as_secs_f32() * 1000.0, *generation);
        }
    }
    let gpu = world.resource::<Gpu>();
    let frame_texture = match &output {
        Some(output) => output.texture.clone(),
        None => world.resource::<Offscreen>().0.clone(),
    };
    // The frame is its passes, each given the targets by name: the graph has made them all
    // but the picture that is shown.
    views.insert(slots::FRAME, frame_texture.create_view(&wgpu::TextureViewDescriptor::default()));
    let mut context = PassContext::new(&gpu.device, &gpu.queue, views);
    clock.begin(&mut context.encoder);
    if !has_camera {
        let view = context.view(slots::FRAME).clone();
        context.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("no camera"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
    }
    let mut took = Vec::with_capacity(passes.len());
    for (name, pass) in passes {
        let began = std::time::Instant::now();
        pass(world, &mut context);
        took.push((name, began.elapsed()));
        clock.passed(&mut context.encoder, name);
    }
    context.finish();
    let graph = world.resource_mut::<RenderGraph>();
    graph.timed(took);
    if let Some((on_card, _)) = on_card {
        graph.timed_on_card(on_card);
    }
    // The window's own frame is marked with the budget its probes were traced at; a view
    // beside it, or a frame with nothing to see, isn't one the governor times.
    let own = has_camera && world.resource::<RenderFrame>().through.is_none();
    clock.mark(world.get_resource::<RayTracing>().and_then(|rt| rt.governor.as_ref()).filter(|_| own).map(|g| g.generation()));

    // The frame is done, with what is drawn over it; a screenshot is of the two together.
    let gpu = world.resource::<Gpu>();
    // One asked for while a game is loading waits for the scene.
    let path = world.resource::<Screenshot>().path.clone().filter(|_| has_camera);
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("screenshot"),
        });
    let readback = path
        .as_ref()
        .and_then(|_| screenshot::copy_to_buffer(gpu, &mut encoder, &frame_texture));
    clock.read_back(&mut encoder);
    let sent = gpu.queue.submit([encoder.finish()]);
    // A window that takes the frames keeps the game from running ahead of the card. One that
    // is hidden or covered doesn't, so there the frame before must be done first. A host
    // paces its own frames.
    if output.is_none() && gpu.surface.is_some() {
        let before = world.resource::<Sent>().0.replace(Some(sent));
        if let Some(before) = before {
            let _ = gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(before), timeout: None });
        }
    }
    clock.sent();
    if let (Some(path), Some(readback)) = (&path, readback) {
        match screenshot::save(gpu, readback, path) {
            Ok(()) => log::info!("saved screenshot to {}", path.display()),
            Err(err) => log::error!("failed to save screenshot: {err:#}"),
        }
    }
    if let Some(output) = output {
        gpu.queue.present(output);
    }
    if path.is_some() {
        world.resource_mut::<Screenshot>().path = None;
    }
    world.insert_resource(clock);
}

/// Has the graph make what the scene is drawn into: at the scene's own size, which the blend
/// over time makes into a picture of the frame's size after, and with as many samples a
/// pixel as the scene is drawn with. Where it is one, the scene is drawn straight into `HDR`
/// and there is nothing to resolve.
fn scene_targets(graph: &mut RenderGraph) {
    use slots::*;
    let samples = gpu::samples();
    // Water is drawn over a copy of it, where there is one sample a pixel to copy.
    let mut depth = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    if samples == 1 {
        depth |= wgpu::TextureUsages::COPY_SRC;
    }
    graph
        .target(DEPTH, TargetDesc::new(DEPTH_FORMAT).samples(samples).usage(depth).of_scene())
        .target(HDR, TargetDesc::new(HDR_FORMAT).usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC).of_scene())
        .target(MOTION, TargetDesc::new(gpu::MOTION_FORMAT).samples(samples).of_scene());
    if samples > 1 {
        graph.target(HDR_MSAA, TargetDesc::new(HDR_FORMAT).samples(samples).usage(wgpu::TextureUsages::RENDER_ATTACHMENT).of_scene());
    }
}

/// The engine's own passes, as the frame starts out. A plugin adds to them, or replaces one
/// by adding a pass of its name.
fn frame_graph() -> RenderGraph {
    use slots::*;
    let mut graph = RenderGraph::default();
    graph
        // Depth is read after the main pass, by the light shafts and the blend over time.
        // The targets the scene is drawn into are made once the renderer starts, when it is
        // known how many samples a pixel of them has: see `scene_targets`.
        .add(Pass::new("skinning", pose_skins).writes(&[SKINNED]))
        .add(Pass::new("ray tracing", build_traced_scene).reads(&[SKINNED]).writes(&[TRACED_SCENE]))
        // Light gathered at what the last frame showed, read as this one is drawn.
        .add(Pass::new("screen probes", screen_probes::gather).reads(&[TRACED_SCENE]).writes(&[SCREEN_PROBES]))
        .add(Pass::new("culling", cull_scene).writes(&[SEEN]))
        .add(Pass::new("shadows", draw_shadows).reads(&[SKINNED, SEEN]).writes(&[SHADOW_MAPS]))
        .add(Pass::new("main", draw_scene).reads(&[SKINNED, SEEN, SHADOW_MAPS, TRACED_SCENE, SCREEN_PROBES]).writes(&[HDR_MSAA, HDR, DEPTH]))
        // Glass reflects what the last frame kept, so this frame's distances are kept after it.
        // Over the scene and before the glass, which shows it.
        .add(Pass::new("water", water::draw_water).reads(&[HDR, DEPTH, SHADOW_MAPS]).writes(&[HDR_MSAA, HDR, DEPTH, BENEATH]))
        .add(Pass::new("glass", glass::draw_glass).reads(&[HDR, DEPTH]).writes(&[HDR]))
        .add(Pass::new("keep depth", screen_trace::keep_depth).reads(&[DEPTH, BENEATH]).writes(&[LAST_DEPTH]))
        .add(Pass::new("light shafts", draw_shafts).reads(&[HDR, DEPTH, SHADOW_MAPS]).writes(&[HDR]))
        .add(Pass::new("motion", draw_motion).reads(&[DEPTH]).writes(&[MOTION]))
        .add(Pass::new("blend over time", blend_over_time).reads(&[HDR, DEPTH, MOTION]).writes(&[SCENE]))
        .add(Pass::new("post", finish_picture).reads(&[SCENE]).writes(&[FRAME]))
        .add(Pass::new("debug lines", debug_lines::draw).reads(&[DEPTH, FRAME]).writes(&[FRAME]))
        .add(Pass::new("overlays", draw_overlays).reads(&[FRAME]).writes(&[FRAME]));
    graph
}

/// Skinned meshes are posed for the frame, on the GPU.
fn pose_skins(world: &mut World, cx: &mut PassContext) {
    world.resource::<skin::Skinner>().dispatch(&mut cx.encoder);
}

/// Where rays are traced: the scene they are traced against is brought up to date, and the
/// light probes are baked when it has changed.
fn build_traced_scene(world: &mut World, cx: &mut PassContext) {
    if !world.contains_resource::<RayTracing>() {
        return;
    }
    world.resource_scope(|world, rt: &mut RayTracing| {
        rt.build(&mut cx.encoder);
        let scene = rt.scene_key();
        // They keep the light they are baked by, so a sky that is not there yet is waited for.
        let frame = world.resource::<RenderFrame>();
        let light = probes::LightKey {
            sun_direction: frame.sun_direction,
            sun_color: frame.sun_color,
            sky: frame.sh,
            sky_turn: frame.sky_rotation,
            sky_strength: frame.sky_intensity,
            ambient: frame.ambient_color,
        };
        let moving = rt.any_moving();
        // A governor measures the window's own frames (a view beside it is part of one), and
        // says what the probes may trace.
        if frame.through.is_none() {
            if let Some(governed) = rt.governor.as_mut() {
                let budget = governed.tick();
                rt.probes.govern(budget);
            }
        }
        if rt.ready() && !world.resource::<sky::SkyShow>().is_awaited() && rt.probes.wants_bake(scene, light, moving) {
            let view = &world.resource::<ViewBinding>().bind_group;
            world
                .resource::<ProbeBaker>()
                .bake(world.resource::<Gpu>(), &mut cx.encoder, view, &mut rt.probes);
        }
    });
}

/// Where the card decides what each view sees, it does so here, before anything is drawn.
fn cull_scene(world: &mut World, cx: &mut PassContext) {
    world.resource::<MeshRenderer>().cull(&mut cx.encoder);
}

/// The sun's shadow cascades.
fn draw_shadows(world: &mut World, cx: &mut PassContext) {
    let frame = world.resource::<RenderFrame>();
    let shadows = world.resource::<ShadowMaps>();
    // The sun's cascades where it casts shadows, and then a map for each light with a place
    // that does. A light's map is spoken of as a cascade after the sun's.
    let cascades = if frame.shadows { shadows.layer_views.len() } else { 0 };
    let maps = shadows.layer_views.iter().take(cascades).enumerate().filter(|(cascade, _)| frame.cascades.drawn[*cascade]);
    let lights = shadows.light_views.iter().take(frame.light_shadows.len()).enumerate().map(|(light, layer)| (shadow::CASCADES + light, layer));
    for (cascade, layer) in maps.chain(lights) {
        let mut pass = cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("shadow pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: layer,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &shadows.bind_group, &[ShadowMaps::offset(cascade)]);
        // Each cascade draws only what casts into it.
        world.resource::<MeshRenderer>().begin_cascade(cascade);
        for draw in &world.resource::<ShadowDrawFunctions>().0 {
            draw(world, &mut pass);
        }
    }
    // A frame that is never drawn leaves this unset, and the next draws every map.
    let frame = world.resource_mut::<RenderFrame>();
    frame.maps_hold = frame.shadows && frame.through.is_none();
}

/// The scene itself: everything opaque, the sky, then what is blended over them.
fn draw_scene(world: &mut World, cx: &mut PassContext) {
    // With several samples a pixel the scene is drawn into a target of its own and resolved
    // into `HDR`; with one, straight into `HDR`.
    let multisampled = gpu::samples() > 1;
    let (resolved, depth) = (cx.view(slots::HDR).clone(), cx.view(slots::DEPTH).clone());
    let colour = if multisampled { cx.view(slots::HDR_MSAA).clone() } else { resolved.clone() };
    let mut pass = cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("main pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &colour,
            resolve_target: multisampled.then_some(&resolved),
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: if multisampled { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(DEPTH_CLEAR),
                // Kept for the light shafts and TAA, which read it afterwards.
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_bind_group(0, &world.resource::<ViewBinding>().bind_group, &[]);
    for draw in &world.resource::<DrawFunctions>().0 {
        draw(world, &mut pass);
    }
    // With water in view these come after it: see `draw_water`.
    let after = if world.resource::<RenderFrame>().waters_seen.is_empty() { &world.resource::<TransparentDrawFunctions>().0[..] } else { &[] };
    for draw in after {
        draw(world, &mut pass);
    }
}

/// Sunlight scattered in the air, with the shadows' shafts through it.
fn draw_shafts(world: &mut World, cx: &mut PassContext) {
    let air = *world.resource::<VolumetricLight>();
    if air.enabled && world.resource::<RenderFrame>().shadows {
        let (hdr, depth) = (cx.view(slots::HDR).clone(), cx.view(slots::DEPTH).clone());
        world.resource_scope(|world, shafts: &mut volumetric::Shafts| {
            shafts.render(world.resource::<Gpu>(), &mut cx.encoder, &world.resource::<ViewBinding>().bind_group, &air, &hdr, &depth);
        });
    }
}

/// What moved writes how far, so the blend over time can look for it where it was.
fn draw_motion(world: &mut World, cx: &mut PassContext) {
    if !world.resource::<PostProcess>().taa {
        return;
    }
    if !world.contains_resource::<motion::MotionRenderer>() {
        let renderer = motion::MotionRenderer::new(world.resource::<Gpu>());
        world.insert_resource(renderer);
    }
    let (target, depth) = (cx.view(slots::MOTION).clone(), cx.view(slots::DEPTH).clone());
    let moving = world.resource_scope(|world, motion: &mut motion::MotionRenderer| {
        let frame = world.resource::<RenderFrame>();
        let others: Vec<DrawFn> = world.get_resource::<MotionDrawFunctions>().map_or(Vec::new(), |all| all.0.iter().filter(|other| (other.wanted)(world)).map(|other| other.draw).collect());
        let draw = |pass: &mut wgpu::RenderPass<'_>| others.iter().for_each(|draw| draw(world, pass));
        motion.render(world.resource::<Gpu>(), &mut cx.encoder, &target, &depth, world.resource::<MeshRenderer>(), world.get_resource::<skin::Skinner>(), frame, if others.is_empty() { None } else { Some(&draw) })
    });
    if moving {
        cx.note(MOVING);
    }
}

/// Left by the motion pass when something moved, and so the motion target holds something.
const MOVING: &str = "moving";

/// Temporal anti-aliasing: each frame blended with those before it. Without it, the scene
/// goes on as it was drawn.
fn blend_over_time(world: &mut World, cx: &mut PassContext) {
    let blended = world.resource::<PostProcess>().taa;
    let unjittered = world.resource::<RenderFrame>().unjittered_view_proj;
    let nudge = world.resource::<RenderFrame>().jitter;
    let (hdr, depth) = (cx.view(slots::HDR).clone(), cx.view(slots::DEPTH).clone());
    let (motion, moving) = (cx.view(slots::MOTION).clone(), cx.noted(MOVING));
    let scene = world.resource_scope(|world, taa: &mut taa::Taa| {
        let gpu = world.resource::<Gpu>();
        if blended {
            taa.resolve(gpu, &mut cx.encoder, (unjittered, nudge), taa::Drawn { hdr: &hdr, depth: &depth, motion: &motion, moving }).clone()
        } else {
            taa.reset();
            hdr.clone()
        }
    });
    cx.set_view(slots::SCENE, scene);
}

/// Bloom, tone mapping, grading and grain: the scene made into the picture that is shown.
fn finish_picture(world: &mut World, cx: &mut PassContext) {
    let exposure = world.resource::<RenderFrame>().exposure;
    let settings = PostProcess { exposure, ..*world.resource::<PostProcess>() };
    let time = world.resource::<RenderFrame>().time;
    let (scene, target) = (cx.view(slots::SCENE).clone(), cx.view(slots::FRAME).clone());
    world.resource_scope(|world, post: &mut PostRenderer| {
        let plain = world.resource::<ViewMode>().is_plain();
        post.render(world.resource::<Gpu>(), &mut cx.encoder, &scene, &target, &settings, time, plain);
    });
}

/// What is drawn over the finished picture: an interface, and whatever else has been pushed
/// onto [`Overlays`]. Each submits work of its own, so what the frame has recorded so far is
/// sent ahead of them.
fn draw_overlays(world: &mut World, cx: &mut PassContext) {
    let overlays = world.resource::<Overlays>().0.clone();
    if overlays.is_empty() {
        return;
    }
    cx.flush();
    let target = cx.view(slots::FRAME).clone();
    for overlay in overlays {
        overlay(world, &target);
    }
}

/// Where frames are drawn while the window can't give us one, or there is no window.
struct Offscreen(wgpu::Texture);

/// The last frame sent to the card with no window to show it.
#[derive(Default)]
struct Sent(std::cell::RefCell<Option<wgpu::SubmissionIndex>>);

/// A device opened by a program that hosts the game inside its own interface, and the size
/// and format of the frames it wants. See [`App::host`].
struct Host {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
}

/// The texture the last frame was drawn into, when frames are drawn off screen: under a
/// host ([`App::host`]) always, and otherwise while the window is hidden. It is tone-mapped
/// and opaque, in the format the host asked for, and can be sampled. It is replaced by a new
/// texture when the size changes, so ask again each frame.
///
/// Drawn in an sRGB format, its default view gives a sampler linear colour. A host whose
/// own canvas holds sRGB-encoded bytes (as Armature's does) wants the bytes as stored
/// instead: make the view with `format: Some(texture.format().remove_srgb_suffix())`, which
/// this texture allows.
pub fn frame_texture(world: &World) -> Option<wgpu::Texture> {
    world
        .get_resource::<Offscreen>()
        .map(|offscreen| offscreen.0.clone())
}

impl App {
    /// Starts the game inside another program, with no window or event loop of its own.
    ///
    /// The host opens the graphics device and owns the loop. It calls this once, then
    /// [`App::update`] for every frame, [`App::host_resized`] when the space it gives the
    /// game changes, and shows [`frame_texture`]. Input is the host's to pass on, through
    /// the input resources or [`InjectedInput`](crate::input::InjectedInput).
    pub fn host(
        &mut self,
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) {
        self.world.insert_resource(Host {
            device,
            queue,
            format,
            width,
            height,
        });
        self.startup();
    }

    /// Tells a hosted game the size, in pixels, of the space it is now drawn in.
    pub fn host_resized(&mut self, width: u32, height: u32) {
        if let Some(events) = self.world.get_resource_mut::<Events<WindowResized>>() {
            events.send(WindowResized { width, height });
        }
    }
}

pub struct RenderPlugin;

impl Plugin for RenderPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Camera>()
            .register_type::<DirectionalLight>()
            .register_type::<PointLight>()
            .register_type::<SpotLight>()
            .register_type::<Mesh3d>()
            .register_type::<crate::asset_server::Model>()
            .register_type::<Playing>()
            .register_type::<AnimationGraph>()
            .register_type::<particles::ParticleEmitter>()
            .register_type::<reach::Reach>()
            .register_type::<gait::Gait>()
            .register_type::<motion_recording::MotionRecording>()
            .register_unsaved_type::<Animator>()
            .register_type::<Material>()
            .register_type::<Surface>()
            .register_type::<Lods>()
            .register_type::<NotShadowCaster>()
            .register_type::<Within>()
            .register_type::<Glass>()
            .register_type::<Water>()
            .register_resource_type::<Passage>()
            .init_resource::<Waves>()
            .register_resource_type::<Waves>()
            .init_resource::<Ripples>()
            .register_resource_type::<Ripples>()
            .register_resource_type::<ScreenTracing>()
            .register_resource_type::<ScreenProbeSettings>()
            .register_resource_type::<AmbientLight>()
            .register_resource_type::<Fog>()
            .register_resource_type::<PostProcess>()
            .register_resource_type::<ShadowSettings>()
            .register_resource_type::<VolumetricLight>()
            .init_resource::<ViewMode>()
            .register_resource_type::<ViewMode>();
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<Image>>()
            .init_resource::<AmbientLight>()
            .init_resource::<Fog>()
            .init_resource::<PlanetRadius>()
            .init_resource::<ShadowSettings>()
            .init_resource::<PostProcess>()
            .init_resource::<Screenshot>()
            .init_resource::<ShaderReload>()
            .init_resource::<AssetServer>()
            .add_systems(
                Stage::First,
                (
                    shaders::reload_changed,
                    crate::asset_server::update_asset_server,
                    crate::asset_server::show_models,
                ),
            )
            .init_resource::<RenderFrame>()
            .init_resource::<VolumetricLight>()
            .add_systems(Stage::PreStartup, init_gpu)
            .init_resource::<PointerSight>()
            .add_systems(Stage::PreUpdate, (resize, follow_pointer))
            .add_systems(Stage::PostUpdate, (animation::follow_playing, animate, anim_graph::run_animation_graphs, crate::physics::walker::pose_rigs, gait::walk, reach::reach))
            .init_resource::<Particles>()
            .add_systems(Stage::Last, (ripples::throw_spray, particles::simulate))
            .add_systems(Stage::Last, follow_sun)
            .add_systems(Stage::Last, motion_recording::record_motion)
            .add_systems(Stage::Extract, (sync_instances, extract_beside, shift::extract_shift, extract, extract_skins, glass::extract_glass, water::extract_water))
            .add_systems(Stage::Prepare, (prepare_beside, screen_probes::prepare, prepare, particles::prepare, water::find_water))
            .add_systems(Stage::Render, render);
        app.add_plugins(surfaces::SurfacesPlugin);
        app.world.insert_resource(frame_graph());
        app.add_plugins(sky::SkyPlugin);
        // What an entity draws is kept on the card, so the card is told when it stops.
        app.world.init_resource::<Undrawn>();
        app.world.on_remove::<Mesh3d>(undrawn);
        app.world.on_remove::<Lods>(undrawn);
        app.world.on_remove::<GlobalTransform>(undrawn);
        app.world.on_remove::<Material>(undrawn);
        app.world.on_remove::<Surface>(undrawn);
        app.world.on_remove::<NotShadowCaster>(undrawn);
        app.world.on_remove::<Within>(undrawn);
        // A marker with no bytes, so plugins may put it on what they draw: words and panels
        // hung before the camera, say, which should not shadow the world below.
        app.world.export_component::<NotShadowCaster>("mira.NotShadowCaster");
        app.world.init_resource::<Overlays>();
        app.world.init_resource::<Sent>();
        app.world.init_resource::<views::ExtraViews>();
        app.world.init_resource::<DebugLines>();
        app.world.init_resource::<DrawFunctions>();
        app.world.init_resource::<TransparentDrawFunctions>();
        app.world.resource_mut::<TransparentDrawFunctions>().0.push(particles::draw);
        app.world.init_resource::<ShadowDrawFunctions>();
        app.world
            .resource_mut::<DrawFunctions>()
            .0
            .extend([draw_meshes as DrawFn, draw_sky]);
        app.world
            .resource_mut::<ShadowDrawFunctions>()
            .0
            .push(draw_mesh_shadows);
    }
}

#[cfg(test)]
mod sight_tests {
    use glam::{Mat4, Quat, Vec2, Vec3};

    use super::{Camera, PointerSight};

    fn near(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn an_orthographic_camera_looking_down_sees_the_floor_under_the_pointer() {
        // 10 m tall and twice as wide, 20 m up, looking straight down with up the screen
        // toward -z: as RetroDunk's camera is.
        let camera = Camera::orthographic(10.0);
        let placed = Mat4::from_rotation_translation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2), Vec3::new(0.0, 20.0, 0.0));
        let floor = |at: Vec2| PointerSight(Some(camera.sight(placed, at, 2.0))).on_level(0.0).unwrap();
        assert!(near(floor(Vec2::new(0.5, 0.5)), Vec3::ZERO));
        assert!(near(floor(Vec2::new(1.0, 0.5)), Vec3::new(10.0, 0.0, 0.0)));
        assert!(near(floor(Vec2::new(0.5, 0.0)), Vec3::new(0.0, 0.0, -5.0)));
        assert!(near(floor(Vec2::new(0.25, 1.0)), Vec3::new(-5.0, 0.0, 5.0)));
    }

    #[test]
    fn a_perspective_camera_sees_further_off_toward_the_edges() {
        let camera = Camera::default();
        let placed = Mat4::from_rotation_translation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2), Vec3::new(0.0, 10.0, 0.0));
        let floor = |at: Vec2| PointerSight(Some(camera.sight(placed, at, 1.0))).on_level(0.0).unwrap();
        assert!(near(floor(Vec2::new(0.5, 0.5)), Vec3::ZERO));
        let edge = 10.0 * (camera.fov_y * 0.5).tan();
        assert!(near(floor(Vec2::new(0.5, 0.0)), Vec3::new(0.0, 0.0, -edge)));
        // A line of sight along the level, or away from it, meets it nowhere.
        let level = PointerSight(Some((Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, -1.0))));
        assert_eq!(level.on_level(0.0), None);
        let upward = PointerSight(Some((Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, -1.0))));
        assert_eq!(upward.on_level(0.0), None);
        assert_eq!(PointerSight(None).on_level(0.0), None);
    }
}

#[cfg(test)]
mod camera_tests {
    use super::*;

    /// A camera whose settings make no picture still projects: nothing downstream is NaN.
    #[test]
    fn a_camera_that_makes_no_sense_still_projects() {
        for camera in [
            Camera { fov_y: 0.0, ..Default::default() },
            Camera { fov_y: f32::NAN, ..Default::default() },
            Camera { near: 0.0, ..Default::default() },
            Camera { orthographic_height: Some(0.0), ..Default::default() },
            Camera { orthographic_height: Some(10.0), near: 5.0, far: 5.0, ..Default::default() },
        ] {
            for aspect in [16.0 / 9.0, 0.0, f32::NAN] {
                let projection = camera.projection(aspect);
                assert!(projection.is_finite() && projection.determinant() != 0.0, "{aspect}: {projection:?}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Drawn(u32);

    /// A game with no camera yet, one still making its world, say, shows what is drawn over the
    /// frame, and sends the card what it writes there. Left unsent it piles up for as long as
    /// there is no camera. Needs a graphics card, so a machine without one has nothing to say.
    #[test]
    fn a_game_with_no_camera_still_shows_what_is_drawn_over_it() {
        let Some((device, queue)) = card() else { return };
        let mut app = App::new();
        app.add_plugins(crate::prelude::DefaultPlugins);
        app.host(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb, 64, 64);
        app.world.init_resource::<Drawn>();
        app.update();
        app.world.resource_mut::<Overlays>().0.push(|world, _| world.resource_mut::<Drawn>().0 += 1);
        app.update();
        app.update();
        assert_eq!(app.world.resource::<Drawn>().0, 2);
        assert!(frame_texture(&app.world).is_some());
    }

    /// A box with a red wall in the sun, lit through light probes: baked, or live.
    fn probe_box(device: wgpu::Device, queue: wgpu::Queue, live: bool) -> App {
        let (min, max) = (Vec3::new(-2.5, 0.5, -2.5), Vec3::new(2.5, 2.5, 2.5));
        let grid = if live { probes::ProbeGrid::new(min, max, 1.0) } else { probes::ProbeGrid::baked(min, max, 1.0) };
        probe_box_with(device, queue, grid)
    }

    fn probe_box_with(device: wgpu::Device, queue: wgpu::Queue, grid: probes::ProbeGrid) -> App {
        probe_box_lit(device, queue, RayTracingSettings { probes: Some(grid), ..Default::default() })
    }

    fn probe_box_lit(device: wgpu::Device, queue: wgpu::Queue, settings: RayTracingSettings) -> App {
        let mut app = App::new();
        app.insert_resource(settings);
        app.add_plugins(crate::prelude::DefaultPlugins);
        app.host(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb, 64, 64);
        let cube = app.world.resource_scope(|world, meshes: &mut Assets<Mesh>| world.resource_mut::<crate::asset_server::AssetServer>().cube(meshes, 1.0));
        let white = Material { color: Color::rgb(0.9, 0.9, 0.9), roughness: 0.8, ..Default::default() };
        let red = Material { color: Color::rgb(0.9, 0.05, 0.05), roughness: 0.8, ..Default::default() };
        let slab = |at: Vec3, size: Vec3, material: Material| (Transform::from_translation(at).with_scale(size), Mesh3d(cube), material);
        app.world.spawn(slab(Vec3::new(0.0, -0.1, 0.0), Vec3::new(8.0, 0.2, 8.0), white));
        app.world.spawn(slab(Vec3::new(0.0, 3.1, 0.0), Vec3::new(8.0, 0.2, 8.0), white));
        app.world.spawn(slab(Vec3::new(-3.1, 1.5, 0.0), Vec3::new(0.2, 3.0, 8.0), red));
        app.world.spawn(slab(Vec3::new(0.0, 1.5, -3.1), Vec3::new(8.0, 3.0, 0.2), white));
        app.world.spawn((Transform::from_xyz(2.0, 1.5, 2.0).looking_at(Vec3::new(-1.0, 1.0, -1.0), Vec3::Y), Camera::default()));
        // Low in the sky, so that it comes in under the roof and lights the red wall.
        app.world.spawn((Transform::IDENTITY.looking_at(Vec3::new(-1.0, -0.35, -0.6), Vec3::Y), DirectionalLight::default()));
        app
    }

    fn bake(app: &mut App) -> Vec<[f32; 4]> {
        for _ in 0..400 {
            app.update();
            if app.world.resource::<RayTracing>().probes.settled() {
                let rt = app.world.resource::<RayTracing>();
                return rt.probes.means(app.world.resource::<Gpu>());
            }
        }
        panic!("the probes never finished baking");
    }

    /// A first bake, on a card that has never baked these probes, sees the light bounce twice,
    /// as a bake that starts from the light of the last one does: its second bounce reads its
    /// first, not the sky. Needs a card that traces rays (software Vulkan does).
    #[test]
    fn a_first_probe_bake_bounces_light_as_often_as_a_second() {
        let Some((device, queue)) = tracing_card() else { return };
        let mut app = probe_box(device, queue, false);
        assert!(app.world.resource::<ActiveRender>().probes, "{:?}", app.world.resource::<ActiveRender>());
        let cold = bake(&mut app);
        app.world.resource_mut::<RayTracing>().probes.bake_again();
        app.update();
        let warm = bake(&mut app);
        let total = |means: &[[f32; 4]]| means.iter().filter(|m| m[3] > 0.5).map(|m| m[0] + m[1] + m[2]).sum::<f32>();
        let (cold_light, warm_light) = (total(&cold), total(&warm));
        assert!(warm_light > 0.0);
        let apart = (cold_light - warm_light).abs() / warm_light;
        assert!(apart < 0.02, "a first bake gathers {cold_light}, a second {warm_light}: {:.1}% apart", apart * 100.0);
        // And the red wall's glow is in the probes beside it.
        let reddest = warm.iter().filter(|m| m[3] > 0.5).map(|m| m[0] - m[1]).fold(f32::MIN, f32::max);
        assert!(reddest > 0.0, "no probe sees the red wall");
    }

    /// Turns the box's sun to come from the other side, over the back wall, so that it no
    /// longer lights the red wall.
    fn turn_sun(app: &mut App) {
        for (_, mut transform) in app.world.query::<(&DirectionalLight, &mut Transform)>().iter_mut() {
            *transform = Transform::IDENTITY.looking_at(Vec3::new(0.6, -0.35, 1.0), Vec3::Y);
        }
    }

    /// Runs frames until live probes have been traced over `passes` more times.
    fn trace_passes(app: &mut App, passes: u32) -> Vec<[f32; 4]> {
        let start = app.world.resource::<RayTracing>().probes.passes();
        for _ in 0..400 {
            app.update();
            let probes = &app.world.resource::<RayTracing>().probes;
            if probes.passes() >= start + passes {
                return probes.means(app.world.resource::<Gpu>());
            }
        }
        panic!("the live probes stopped being traced");
    }

    fn total_light(means: &[[f32; 4]]) -> f32 {
        means.iter().filter(|m| m[3] > 0.5).map(|m| m[0] + m[1] + m[2]).sum()
    }

    fn red_glow(means: &[[f32; 4]]) -> f32 {
        means.iter().filter(|m| m[3] > 0.5).map(|m| (m[0] - m[1]).max(0.0)).sum()
    }

    /// Live probes keep up with the sun: once it turns away from the red wall, within a few
    /// passes over the grid they hold about the light that probes lit by the new sun from the
    /// start settle on, and the wall's red glow fades. (Not a bake's: live probes keep
    /// bouncing light, a bake stops at two bounces.) Needs a card that traces rays (software
    /// Vulkan does).
    #[test]
    fn live_probes_follow_the_sun_without_a_bake() {
        let Some((device, queue)) = tracing_card() else { return };
        let mut app = probe_box(device.clone(), queue.clone(), true);
        let before = trace_passes(&mut app, 24);
        assert!(red_glow(&before) > 0.0, "no probe sees the red wall in the sun");
        turn_sun(&mut app);
        let after = trace_passes(&mut app, 8);

        let mut fresh = probe_box(device, queue, true);
        turn_sun(&mut fresh);
        let settled = trace_passes(&mut fresh, 24);

        let (live, want) = (total_light(&after), total_light(&settled));
        let apart = (live - want).abs() / want;
        // A closed white box bounces light more than most places, so settles more slowly.
        assert!(apart < 0.15, "live probes hold {live} after the sun turned, ones lit by it from the start {want}: {:.1}% apart", apart * 100.0);
        assert!(
            red_glow(&after) < red_glow(&before) * 0.5,
            "the red wall's glow stayed: {} before, {} after",
            red_glow(&before),
            red_glow(&after)
        );
    }

    /// Live probes keep up with a wall that is moved: once the red wall slides out of the
    /// box, its red glow fades from the probes within a few passes. Needs a card that traces
    /// rays (software Vulkan does).
    #[test]
    fn live_probes_follow_a_wall_that_moves() {
        let Some((device, queue)) = tracing_card() else { return };
        let mut app = probe_box(device, queue, true);
        let before = trace_passes(&mut app, 16);
        assert!(red_glow(&before) > 0.0, "no probe sees the red wall in the sun");
        // The red wall is the only one that stands at x = -3.1.
        for (mut transform, _) in app.world.query::<(&mut Transform, &Mesh3d)>().iter_mut() {
            if (transform.translation.x + 3.1).abs() < 0.01 {
                transform.translation.x -= 20.0;
            }
        }
        let after = trace_passes(&mut app, 8);
        assert!(
            red_glow(&after) < red_glow(&before) * 0.3,
            "the moved wall's glow stayed: {} before, {} after",
            red_glow(&before),
            red_glow(&after)
        );
    }

    /// On a card without ray queries, live probes trace their rays in software and gather
    /// about the light that probes traced by the card's own rays do, and follow the sun as
    /// they do. Needs a card (software Vulkan, opened without ray queries, will do) and, for
    /// the comparison, one that traces rays.
    #[test]
    fn probes_traced_in_software_see_what_the_cards_rays_see() {
        let Some((device, queue)) = card() else { return };
        let mut app = probe_box(device, queue, true);
        let active = app.world.resource::<ActiveRender>().clone();
        assert!(active.soft_probes && active.probes && !active.ray_tracing, "{active:?}");
        assert!(app.world.resource::<RayTracing>().is_soft());
        let soft = trace_passes(&mut app, 24);
        assert!(red_glow(&soft) > 0.0, "no probe traced in software sees the red wall in the sun");
        turn_sun(&mut app);
        let soft_turned = trace_passes(&mut app, 24);
        assert!(red_glow(&soft_turned) < red_glow(&soft) * 0.5, "the glow stayed when the sun turned");

        let Some((device, queue)) = tracing_card() else { return };
        let mut hardware = probe_box(device, queue, true);
        let traced = trace_passes(&mut hardware, 24);
        let (a, b) = (total_light(&soft), total_light(&traced));
        let apart = (a - b).abs() / b;
        assert!(apart < 0.05, "probes traced in software gather {a}, by the card's rays {b}: {:.1}% apart", apart * 100.0);
    }

    /// The probe box's live probes on a phone's tier: on a card without ray queries, so
    /// traced in software, with no governor unless a target is given.
    fn phone_box(device: wgpu::Device, queue: wgpu::Queue, rays_per_frame: u32, target: f32) -> App {
        let grid = probes::ProbeGrid { rays_per_frame, ..probes::ProbeGrid::new(Vec3::new(-2.5, 0.5, -2.5), Vec3::new(2.5, 2.5, 2.5), 1.0) };
        probe_box_lit(device, queue, RayTracingSettings { probes: Some(grid), tier: LightingTier::Phone, frame_target_ms: Some(target), ..Default::default() })
    }

    /// The mean brightness of a frame, and how much redder than green it is.
    fn frame_light(frame: &[[u8; 4]]) -> (f32, f32) {
        let red = frame.iter().map(|p| (p[0] as f32 - p[1] as f32).max(0.0)).sum::<f32>() / frame.len() as f32;
        (brightness(frame), red)
    }

    /// On a card without ray queries, a phone's lighting tier lights the probe box with live
    /// probes, traced in software on its coarser grid a few rows a frame, about as a computer's
    /// finer grid does: the frame as bright within a tenth, the red wall's glow in it. Needs a
    /// card (software Vulkan, opened without ray queries, will do).
    #[test]
    fn a_phones_lighting_tier_lights_the_probe_box_as_a_computers_does() {
        let Some((device, queue)) = card() else { return };
        // 64 rays a frame: half a row of the phone's 4 by 2 by 4 probes of 32 rays, so a
        // row a frame, and a pass over the grid every eight.
        let mut phone = phone_box(device, queue, 64, 0.0);
        let active = phone.world.resource::<ActiveRender>().clone();
        assert!(active.soft_probes && active.lighting_tier == LightingTier::Phone, "{active:?}");
        // Drawn with a phone's shaders: the probes read without their visibility.
        assert!(phone.world.resource::<Gpu>().shader_defines().contains(&compose::PHONE_LIGHTING));
        let rt = phone.world.resource::<RayTracing>();
        assert!(rt.governor().is_none());
        assert_eq!((rt.settings.probes.unwrap().spacing, rt.settings.probes.unwrap().rays), (2.0, lighting::PHONE_RAYS_PER_PROBE));
        trace_passes(&mut phone, 1);
        let started = phone.world.resource::<RayTracing>().probes.passes();
        let frames = (0..64).map(|_| phone.update()).count() as u32;
        let passes = phone.world.resource::<RayTracing>().probes.passes() - started;
        assert!(passes >= frames / 8 - 1 && passes <= frames / 8 + 1, "{passes} passes in {frames} frames, not one every eight");
        let phone_probes = trace_passes(&mut phone, 16);
        assert!(red_glow(&phone_probes) > 0.0, "no probe on the phone's tier sees the red wall in the sun");
        let on_phone = frame_light(&read_frame(&phone));

        let Some((device, queue)) = card() else { return };
        let mut computer = probe_box(device, queue, true);
        assert_eq!(computer.world.resource::<ActiveRender>().lighting_tier, LightingTier::Desktop);
        assert!(!computer.world.resource::<Gpu>().shader_defines().contains(&compose::PHONE_LIGHTING));
        trace_passes(&mut computer, 24);
        let on_computer = frame_light(&read_frame(&computer));
        // And the box with no probes, to see that the two are nearer each other than to it.
        let Some((device, queue)) = card() else { return };
        let mut unlit = probe_box_lit(device, queue, RayTracingSettings::default());
        for _ in 0..8 {
            unlit.update();
        }
        let without = frame_light(&read_frame(&unlit));
        eprintln!("probe box: phone {on_phone:?}, computer {on_computer:?}, without probes {without:?}");
        let apart = (on_phone.0 - on_computer.0).abs() / on_computer.0;
        assert!(apart < 0.1, "the phone's tier lights the box {:.1} bright, a computer's {:.1}: {:.1}% apart", on_phone.0, on_computer.0, apart * 100.0);
        assert!((on_phone.0 - on_computer.0).abs() < (without.0 - on_computer.0).abs(), "the phone's tier lights the box no nearer a computer than no probes do");
        assert!(on_phone.1 > on_computer.1 * 0.5, "the red glow on the phone's tier is {:.2}, a computer's {:.2}", on_phone.1, on_computer.1);
    }

    /// A phone's governor stops live probes when frames run over its target even at the least
    /// budget, and they keep the light they held; with a target far off, they go on being
    /// traced. Needs a card (software Vulkan, opened without ray queries, will do).
    #[test]
    fn a_governor_stops_live_probes_when_frames_run_over() {
        let Some((device, queue)) = card() else { return };
        // A thousandth of a millisecond: every frame runs over.
        let mut slow = phone_box(device, queue, lighting::PHONE_START_RAYS, 0.001);
        let mut frames = 0;
        while slow.world.resource::<RayTracing>().governor().unwrap().budget().is_some() {
            slow.update();
            frames += 1;
            assert!(frames < 200, "the governor never stopped the probes");
        }
        let held = slow.world.resource::<RayTracing>().probes.means(slow.world.resource::<Gpu>());
        assert!(total_light(&held) > 0.0, "the probes were stopped before they held any light");
        // A card fast enough that stopping saves it nothing (a Mac's, in this small box) has the
        // governor take the stop back after a window, so only the frames it stays stopped for
        // are held to tracing nothing, and the light is checked while it has stayed stopped.
        let (mut stopped, mut restarted) = (0, false);
        for _ in 0..20 {
            let before = slow.world.resource::<RayTracing>().governor().unwrap().budget();
            let passes = slow.world.resource::<RayTracing>().probes.passes();
            slow.update();
            let rt = slow.world.resource::<RayTracing>();
            if before.is_none() && rt.governor().unwrap().budget().is_none() {
                assert_eq!(rt.probes.passes(), passes, "the probes were traced after the governor stopped them");
                stopped += 1;
            } else {
                restarted = true;
            }
        }
        assert!(stopped > 0, "the governor took its stop back at once");
        if !restarted {
            assert_eq!(slow.world.resource::<RayTracing>().probes.means(slow.world.resource::<Gpu>()), held, "the stopped probes lost their light");
        }

        let Some((device, queue)) = card() else { return };
        // A minute a frame: every frame has room, and the budget rises.
        let mut fast = phone_box(device, queue, lighting::PHONE_START_RAYS, 60_000.0);
        let passes = fast.world.resource::<RayTracing>().probes.passes();
        for _ in 0..40 {
            fast.update();
        }
        let rt = fast.world.resource::<RayTracing>();
        assert!(rt.probes.passes() > passes + 20, "{} passes in 40 frames", rt.probes.passes() - passes);
        assert!(rt.governor().unwrap().budget().is_some_and(|b| b > lighting::PHONE_START_RAYS), "{:?}", rt.governor().unwrap().budget());
    }

    /// On a card whose clock stamps the passes, a phone's governor times the card's own work
    /// rather than the whole frame, and is given the card's times of the frames traced at the
    /// budget as it stands: with a target far off, it raises the rays on them. Needs a card
    /// that stamps the time between passes (software Vulkan does).
    #[test]
    fn a_phones_governor_times_the_card_where_it_can() {
        let Some((device, queue)) = gpu::stamping_card() else { return };
        let mut app = phone_box(device, queue, lighting::PHONE_START_RAYS, 60_000.0);
        assert_eq!(app.world.resource::<RayTracing>().governor.as_ref().unwrap().measure, lighting::Measure::Card);
        for _ in 0..80 {
            app.update();
        }
        if app.world.resource::<RayTracing>().governor.as_ref().unwrap().governor.decisions < 2 {
            // Some cards offer the stamps and give back nothing but zeros (Windows' software
            // card does): the governor then goes over to timing whole frames, which is the
            // fallback this checks there. Give it the frames it waits for before that.
            for _ in 0..160 {
                app.update();
            }
            let governed = app.world.resource::<RayTracing>().governor.as_ref().unwrap();
            if governed.measure == lighting::Measure::Frame {
                eprintln!("this card's clock gave no times; the governor times whole frames");
                assert!(governed.governor.decisions >= 2, "{} decisions after falling back", governed.governor.decisions);
                return;
            }
        }
        let governed = app.world.resource::<RayTracing>().governor.as_ref().unwrap();
        assert_eq!(governed.measure, lighting::Measure::Card, "the card's clock gave no times");
        let g = &governed.governor;
        eprintln!("card-timed governor: {} decisions, card at {:?} ms, {:?} rays", g.decisions, g.frame_ms(), g.budget());
        assert!(g.decisions >= 2, "{} decisions in 80 frames", g.decisions);
        // Times of the card, not of frames held up by anything else: less than the frame.
        assert!(g.frame_ms().is_some_and(|ms| ms > 0.0), "{:?}", g.frame_ms());
        assert!(g.budget().is_some_and(|b| b > lighting::PHONE_START_RAYS), "{:?}", g.budget());
    }

    /// A phone's live probes cost the processor little each frame: one pass of one dispatch,
    /// with the bind group of the textures it writes made once, not every frame. Needs a card
    /// (software Vulkan, opened without ray queries, will do).
    #[test]
    fn a_phones_probes_make_their_bind_group_once() {
        let Some((device, queue)) = card() else { return };
        let mut app = phone_box(device, queue, 64, 0.0);
        let passes = app.world.resource::<RayTracing>().probes.passes();
        for _ in 0..40 {
            app.update();
        }
        assert!(app.world.resource::<RayTracing>().probes.passes() > passes + 2, "the probes weren't traced");
        assert_eq!(app.world.resource::<ProbeBaker>().groups_made(), 1);
    }

    /// The last frame drawn, as RGBA8 pixels.
    fn read_frame(app: &App) -> Vec<[u8; 4]> {
        let texture = frame_texture(&app.world).expect("a frame");
        let gpu = app.world.resource::<Gpu>();
        let size = texture.size();
        let row = (size.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame read back"),
            size: (row * size.height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { depth_or_array_layers: 1, ..size },
        );
        gpu.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buffer.slice(..).get_mapped_range().expect("the frame read back");
        (0..size.height)
            .flat_map(|y| (0..size.width).map(move |x| (y, x)))
            .map(|(y, x)| {
                let at = (y * row + x * 4) as usize;
                [data[at], data[at + 1], data[at + 2], data[at + 3]]
            })
            .collect()
    }

    /// Probes that follow the camera light the scene as a fixed grid of probes in the same
    /// places does: they are kept wrapped round their textures, and are read back from where
    /// they are kept. Needs a card that traces rays (software Vulkan does).
    #[test]
    fn probes_that_follow_the_camera_light_as_a_fixed_grid_in_their_place_does() {
        let Some((device, queue)) = tracing_card() else { return };
        let follow = probes::ProbeGrid::around_camera(1.0, [12, 4, 12]);
        let mut following = probe_box_with(device.clone(), queue.clone(), follow);
        let _ = trace_passes(&mut following, 20);
        // The camera stands at (2, 1.5, 2): the grid's first probe is three spacings back
        // from it on x and z and one down, wrapped round the textures by (9, 0, 9).
        let origin = Vec3::new(-3.0, 0.0, -3.0);
        assert_eq!(following.world.resource::<RayTracing>().probes.uniform()[0], [origin.x, origin.y, origin.z, 1.0]);
        let fixed = probes::ProbeGrid::new(origin, origin + Vec3::new(11.0, 3.0, 11.0), 1.0);
        let mut still = probe_box_with(device, queue, fixed);
        let _ = trace_passes(&mut still, 20);
        let (a, b) = (read_frame(&following), read_frame(&still));
        let brightness = |pixels: &[[u8; 4]]| pixels.iter().map(|p| p[0] as f32 + p[1] as f32 + p[2] as f32).sum::<f32>() / pixels.len() as f32;
        let apart = (brightness(&a) - brightness(&b)).abs() / brightness(&b);
        let mean_difference = a.iter().zip(&b).map(|(p, q)| (0..3).map(|k| (p[k] as f32 - q[k] as f32).abs()).sum::<f32>()).sum::<f32>() / a.len() as f32;
        assert!(apart < 0.03 && mean_difference < 12.0, "brightness {:.1}% apart, pixels {mean_difference:.1} apart", apart * 100.0);
    }

    /// A closed box split down the middle by a thin wall, 10 cm thick where the probes stand a
    /// metre apart. The half on -x has no roof and lies in the sun; the half on +x is roofed
    /// over and shut, so no light reaches it but what leaks through the wall. Seen from `eye`
    /// toward `at`, without the blend over time, so each frame stands alone.
    fn divided_box(device: wgpu::Device, queue: wgpu::Queue, eye: Vec3, at: Vec3, exposure: f32) -> App {
        let grid = probes::ProbeGrid::new(Vec3::new(-2.5, 0.5, -2.5), Vec3::new(2.5, 2.5, 2.5), 1.0);
        let mut app = App::new();
        app.insert_resource(RayTracingSettings { probes: Some(grid), ..Default::default() });
        app.insert_resource(PostProcess { taa: false, exposure, ..Default::default() });
        app.add_plugins(crate::prelude::DefaultPlugins);
        app.host(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb, 64, 64);
        let cube = app.world.resource_scope(|world, meshes: &mut Assets<Mesh>| world.resource_mut::<crate::asset_server::AssetServer>().cube(meshes, 1.0));
        // Grey, not white: in a closed white box light bounces round for so long that the
        // first pass's guess at the light (the sky's, everywhere) takes many passes to fade.
        let grey = Material { color: Color::rgb(0.5, 0.5, 0.5), roughness: 0.8, ..Default::default() };
        let slab = |at: Vec3, size: Vec3| (Transform::from_translation(at).with_scale(size), Mesh3d(cube), grey);
        app.world.spawn(slab(Vec3::new(0.0, -0.1, 0.0), Vec3::new(8.0, 0.2, 8.0)));
        for x in [-3.1, 3.1] {
            app.world.spawn(slab(Vec3::new(x, 1.5, 0.0), Vec3::new(0.2, 3.0, 8.0)));
        }
        for z in [-3.1, 3.1] {
            app.world.spawn(slab(Vec3::new(0.0, 1.5, z), Vec3::new(8.0, 3.0, 0.2)));
        }
        // The dividing wall, halfway between two planes of probes, and the dark half's roof.
        app.world.spawn(slab(Vec3::new(0.0, 1.5, 0.0), Vec3::new(0.1, 3.0, 6.2)));
        app.world.spawn(slab(Vec3::new(1.6, 3.1, 0.0), Vec3::new(3.3, 0.2, 8.0)));
        app.world.spawn((Transform::from_translation(eye).looking_at(at, Vec3::Y), Camera::default()));
        // High, in over the open top onto the dividing wall and the floor at its foot.
        app.world.spawn((Transform::IDENTITY.looking_at(Vec3::new(0.35, -1.0, -0.25), Vec3::Y), DirectionalLight::default()));
        app
    }

    /// Where the divided box is seen from: in its dark half, toward the foot of the dividing
    /// wall, eight times as exposed so that any light there shows; and in its sunlit half,
    /// toward the same.
    const DARK_VIEW: (Vec3, Vec3, f32) = (Vec3::new(2.7, 2.2, 2.7), Vec3::new(0.0, 0.2, -0.8), 8.0);
    const LIT_VIEW: (Vec3, Vec3, f32) = (Vec3::new(-2.7, 2.2, 2.7), Vec3::new(0.0, 0.2, -0.8), 1.0);

    /// What the divided box shows once its live probes have settled: the mean brightness of
    /// its dark half and its lit half as seen from each, and the mean light of the probes in
    /// each half.
    #[derive(Clone, Copy)]
    struct Divided {
        dark: f32,
        lit: f32,
        dark_probes: f32,
        lit_probes: f32,
    }

    fn divided_box_light(card: impl Fn() -> Card) -> Option<Divided> {
        let mut seen = Vec::new();
        let mut probes = (0.0, 0.0);
        for (eye, at, exposure) in [DARK_VIEW, LIT_VIEW] {
            let (device, queue) = card()?;
            let mut app = divided_box(device, queue, eye, at, exposure);
            // Long enough for the first pass's guess at the light to have faded.
            let means = trace_passes(&mut app, 48);
            // Six probes along x, from -2.5: the first three in the lit half.
            let half = |lit: bool| {
                let light: Vec<f32> = means.iter().enumerate().filter(|(n, _)| (n % 6 < 3) == lit).map(|(_, m)| m[0] + m[1] + m[2]).collect();
                light.iter().sum::<f32>() / light.len() as f32
            };
            probes = (half(false), half(true));
            app.update();
            seen.push(brightness(&read_frame(&app)));
        }
        Some(Divided { dark: seen[0], lit: seen[1], dark_probes: probes.0, lit_probes: probes.1 })
    }

    /// Light doesn't leak through a wall thinner than the probes are apart: the shut half of
    /// the divided box, which no light reaches, stays dark beside the wall, though the probes
    /// just across it are sunlit. Each probe keeps how far its rays went each way, and
    /// surfaces give next to no weight to a probe whose rays toward them stopped short of
    /// them. Needs a card that traces rays (software Vulkan does).
    #[test]
    fn light_does_not_leak_through_a_thin_wall() {
        let Some(seen) = divided_box_light(tracing_card) else { return };
        assert_dark_beside_the_wall(&seen, "traced");
    }

    /// As `light_does_not_leak_through_a_thin_wall`, with the probes traced in software.
    /// Needs a card (software Vulkan, opened without ray queries, will do).
    #[test]
    fn light_does_not_leak_through_a_thin_wall_traced_in_software() {
        let Some(seen) = divided_box_light(card) else { return };
        assert_dark_beside_the_wall(&seen, "software");
    }

    fn assert_dark_beside_the_wall(seen: &Divided, how: &str) {
        let Divided { dark, lit, dark_probes, lit_probes } = *seen;
        eprintln!("divided box, {how}: dark half {dark:.2} (8× exposed), lit half {lit:.2}; probes {dark_probes:.4} dark, {lit_probes:.4} lit");
        assert!(lit > 100.0, "the sunlit half is dim: {lit}");
        assert!(dark < 40.0, "light leaks through the wall: the dark half shows {dark:.2}");
        assert!(dark_probes < lit_probes * 0.01, "light leaks through the wall: probes in the dark half hold {dark_probes:.4}, in the lit half {lit_probes:.4}");
    }

    /// A probe that stands inside something moves out of it, a little way, and is then in the
    /// open and lights what is round it: here a column of three probes inside a pillar half a
    /// metre thick, in the probe box. Probes nowhere near a wall stay where they are. Needs a
    /// card that traces rays (software Vulkan does).
    #[test]
    fn probes_inside_a_pillar_move_out_of_it() {
        let Some((device, queue)) = tracing_card() else { return };
        let mut app = probe_box(device, queue, true);
        let cube = app.world.resource_scope(|world, meshes: &mut Assets<Mesh>| world.resource_mut::<crate::asset_server::AssetServer>().cube(meshes, 1.0));
        let pillar = Vec3::new(-1.5, 1.5, -0.5);
        app.world.spawn((Transform::from_translation(pillar).with_scale(Vec3::new(0.5, 3.0, 0.5)), Mesh3d(cube), Material::default()));
        let means = trace_passes(&mut app, 8);
        let probes = &app.world.resource::<RayTracing>().probes;
        let offsets = probes.offsets(app.world.resource::<Gpu>());
        // Six probes along x and z and three up, from (-2.5, 0.5, -2.5), a metre apart.
        let place = |n: usize| Vec3::new(-2.5 + (n % 6) as f32, 0.5 + (n / 6 % 3) as f32, -2.5 + (n / 18) as f32);
        let mut inside = 0;
        for (n, (mean, offset)) in means.iter().zip(&offsets).enumerate() {
            let at = place(n);
            if (at.x - pillar.x).abs() < 0.01 && (at.z - pillar.z).abs() < 0.01 {
                inside += 1;
                let now = at + *offset;
                let out = (now.x - pillar.x).abs().max((now.z - pillar.z).abs());
                assert!(out > 0.25, "the probe at {at} stands at {now}, still inside the pillar");
                assert!(offset.abs().max_element() < 0.45, "the probe at {at} moved out of its cell, by {offset}");
                assert!(mean[3] > 0.5, "the probe at {at}, moved to {now}, is still marked invalid: {}", mean[3]);
                assert!(mean[0] + mean[1] + mean[2] > 0.0, "the probe at {at}, moved to {now}, holds no light");
            } else if (at.x - pillar.x).abs() > 1.5 && (at.z - pillar.z).abs() > 1.5 {
                // Half a metre from the box's walls, floor and roof, as far as a probe can be.
                assert!(offset.length() < 1e-3, "the probe at {at}, well clear of the pillar, moved by {offset}");
            }
        }
        assert_eq!(inside, 3);
    }

    fn brightness(pixels: &[[u8; 4]]) -> f32 {
        pixels.iter().map(|p| p[0] as f32 + p[1] as f32 + p[2] as f32).sum::<f32>() / pixels.len() as f32
    }

    /// The most any channel of any pixel differs by between two frames.
    fn most_apart(a: &[[u8; 4]], b: &[[u8; 4]]) -> u8 {
        a.iter().zip(b).flat_map(|(p, q)| (0..3).map(move |k| p[k].abs_diff(q[k]))).max().unwrap_or(0)
    }

    /// The probe box, lit through the world probes alone and with screen probes too, once
    /// both have settled: the frames each draws.
    type Card = Option<(wgpu::Device, wgpu::Queue)>;
    type Frames = Option<(Vec<[u8; 4]>, Vec<[u8; 4]>)>;

    fn with_and_without_screen_probes(card: impl Fn() -> Card) -> Frames {
        let (device, queue) = card()?;
        let mut gathering = probe_box(device, queue, true);
        gathering.insert_resource(ScreenProbeSettings::on());
        let _ = trace_passes(&mut gathering, 16);
        // Enough frames for each screen probe to have blended its fill.
        for _ in 0..16 {
            gathering.update();
        }
        let active = gathering.world.resource::<ActiveRender>().clone();
        assert!(active.screen_probes, "{active:?}");
        assert!(gathering.world.resource::<RenderFrame>().screen_probes_now, "the screen probes hold no light");
        let (device, queue) = card()?;
        let mut plain = probe_box(device, queue, true);
        let _ = trace_passes(&mut plain, 16);
        for _ in 0..16 {
            plain.update();
        }
        Some((read_frame(&gathering), read_frame(&plain)))
    }

    /// Screen probes add detail to the light in the probe box, where its corners and the
    /// red wall's glow are finer than the world probes a metre apart can hold, without
    /// changing how much light there is overall by much. Needs a card that traces rays
    /// (software Vulkan does).
    #[test]
    fn screen_probes_add_detail_without_changing_the_light() {
        let Some((with, without)) = with_and_without_screen_probes(tracing_card) else { return };
        let apart = (brightness(&with) - brightness(&without)).abs() / brightness(&without);
        let most = most_apart(&with, &without);
        assert!(apart < 0.05, "screen probes change the brightness by {:.1}%", apart * 100.0);
        assert!(most >= 4, "screen probes change no pixel by more than {most}");
    }

    /// On a card without ray queries, screen probes trace their rays in software, as the
    /// world probes do there. Needs a card (software Vulkan, opened without ray queries,
    /// will do).
    #[test]
    fn screen_probes_trace_in_software_too() {
        let Some((with, without)) = with_and_without_screen_probes(card) else { return };
        let apart = (brightness(&with) - brightness(&without)).abs() / brightness(&without);
        let most = most_apart(&with, &without);
        assert!(apart < 0.05, "screen probes traced in software change the brightness by {:.1}%", apart * 100.0);
        assert!(most >= 4, "screen probes traced in software change no pixel by more than {most}");
    }

    /// Screen probes that are off draw just what no screen probes draw; and once turned off,
    /// the next frame is again what it would have been without them. Without the blend over
    /// time, so that no frame carries what the one before it showed. Needs a card that traces
    /// rays (software Vulkan does).
    #[test]
    fn screen_probes_turned_off_change_nothing() {
        let Some((device, queue)) = tracing_card() else { return };
        let still = PostProcess { taa: false, ..Default::default() };
        let run = |app: &mut App, frames: u32| (0..frames).for_each(|_| app.update());
        let mut never = probe_box(device, queue, true);
        never.insert_resource(still);
        let Some((device, queue)) = tracing_card() else { return };
        let mut off = probe_box(device, queue, true);
        off.insert_resource(still);
        off.insert_resource(ScreenProbeSettings::default());
        let Some((device, queue)) = tracing_card() else { return };
        let mut was_on = probe_box(device, queue, true);
        was_on.insert_resource(still);
        was_on.insert_resource(ScreenProbeSettings::on());
        for app in [&mut never, &mut off, &mut was_on] {
            run(app, 24);
        }
        assert!(was_on.world.resource::<RenderFrame>().screen_probes_now);
        assert!(most_apart(&read_frame(&was_on), &read_frame(&never)) > 0, "screen probes on changed nothing");
        assert_eq!(most_apart(&read_frame(&off), &read_frame(&never)), 0, "screen probes that are off changed the frame");
        was_on.world.resource_mut::<ScreenProbeSettings>().enabled = false;
        for app in [&mut never, &mut off, &mut was_on] {
            run(app, 1);
        }
        assert!(!was_on.world.resource::<RenderFrame>().screen_probes_now);
        assert_eq!(most_apart(&read_frame(&was_on), &read_frame(&never)), 0, "screen probes turned off still change the frame");
    }

    /// The root mean square of how far a frame's pixels are from another's.
    fn rms_apart(a: &[[u8; 4]], b: &[[u8; 4]]) -> f32 {
        let sum: f32 = a.iter().zip(b).flat_map(|(p, q)| (0..3).map(move |k| (p[k] as f32 - q[k] as f32).powi(2))).sum();
        (sum / (3 * a.len()) as f32).sqrt()
    }

    /// A frame's screen probe light, tile by tile, and the frame drawn.
    type ProbeFrame = (Vec<[f32; 4]>, Vec<[u8; 4]>);

    /// The probe box with screen probes as set, without the blend over time, once the world
    /// probes have settled: over the next 30 frames, with the camera still, each frame's
    /// screen probe light (as shading reads it) and the frame drawn.
    fn screen_probe_run(settings: ScreenProbeSettings) -> Option<Vec<ProbeFrame>> {
        screen_probe_run_in(settings, |_| {})
    }

    fn screen_probe_run_in(settings: ScreenProbeSettings, scene: impl FnOnce(&mut App)) -> Option<Vec<ProbeFrame>> {
        let (device, queue) = tracing_card()?;
        let mut app = probe_box(device, queue, true);
        scene(&mut app);
        app.insert_resource(PostProcess { taa: false, ..Default::default() });
        app.insert_resource(settings);
        let _ = trace_passes(&mut app, 16);
        let frames = (0..30)
            .map(|_| {
                app.update();
                let light = app.world.resource::<screen_probes::ScreenProbes>().read_light(app.world.resource::<Gpu>(), 0);
                (light, read_frame(&app))
            })
            .collect();
        assert!(app.world.resource::<RenderFrame>().screen_probes_now);
        Some(frames)
    }

    /// How far screen probes' light is from what they settle on with many rays, over the
    /// last 20 of 30 frames: the root mean square of the brightness apart at each tile that
    /// sees a surface, over the mean brightness. And the same of the frames drawn, in levels
    /// of 255.
    fn screen_probe_noise(few: &[ProbeFrame], many: &[ProbeFrame]) -> (f32, f32) {
        let lum = |t: &[f32; 4]| 0.2126 * t[0] + 0.7152 * t[1] + 0.0722 * t[2];
        let (mut apart, mut sum, mut n) = (0.0f32, 0.0f32, 0);
        for ((a, _), (b, _)) in few[10..].iter().zip(&many[10..]) {
            for (a, b) in a.iter().zip(b).filter(|(a, b)| a[3] > 0.0 && b[3] > 0.0) {
                apart += (lum(a) - lum(b)).powi(2);
                sum += lum(b);
                n += 1;
            }
        }
        let pixels = few[10..].iter().zip(&many[10..]).map(|((_, a), (_, b))| rms_apart(a, b).powi(2)).sum::<f32>() / (few.len() - 10) as f32;
        ((apart / n as f32).sqrt() / (sum / n as f32), pixels.sqrt())
    }

    /// Screen probes' light smoothed over the tiles beside each on the same surface is much
    /// nearer what they settle on with many rays than their light unsmoothed is, at a few rays
    /// a frame: the blotches a tile or so wide that the rays of neighbouring tiles leave are
    /// mostly gone, in the probes and in the picture. And the light overall stays as it was.
    /// Needs a card that traces rays (software Vulkan does).
    #[test]
    fn smoothing_screen_probes_takes_out_most_of_their_noise() {
        let few = ScreenProbeSettings { tile: 4, rays: 4, ..ScreenProbeSettings::on() };
        let rough = ScreenProbeSettings { smooth: 0, ..few };
        let Some(rough_settled) = screen_probe_run(ScreenProbeSettings { rays: 256, ..rough }) else { return };
        let rough_run = screen_probe_run(rough).expect("a card");
        let smooth_settled = screen_probe_run(ScreenProbeSettings { rays: 256, ..few }).expect("a card");
        let smooth_run = screen_probe_run(few).expect("a card");
        let (rough_tiles, rough_pixels) = screen_probe_noise(&rough_run, &rough_settled);
        let (smooth_tiles, smooth_pixels) = screen_probe_noise(&smooth_run, &smooth_settled);
        assert!(smooth_tiles < rough_tiles * 0.7, "smoothed, the probes are {smooth_tiles:.4} off what they settle on, unsmoothed {rough_tiles:.4}");
        assert!(smooth_pixels < rough_pixels * 0.8, "smoothed, the frames are {smooth_pixels:.3} off, unsmoothed {rough_pixels:.3}");
        let (a, b) = (brightness(&smooth_run[29].1), brightness(&rough_run[29].1));
        assert!((a - b).abs() / b < 0.02, "smoothing changes the brightness from {b} to {a}");
    }

    /// A small, very bright lamp in the probe box, out of the camera's sight: a screen probe
    /// whose ray happens on it sees a hundred times the light around it.
    fn lamp(app: &mut App) {
        let cube = app.world.resource_scope(|world, meshes: &mut Assets<Mesh>| world.resource_mut::<crate::asset_server::AssetServer>().cube(meshes, 1.0));
        let glow = Material { color: Color::rgb(1.0, 1.0, 1.0), emissive: Color::rgb(60.0, 50.0, 40.0), ..Default::default() };
        app.world.spawn((Transform::from_xyz(2.2, 0.3, 2.2).with_scale(Vec3::splat(0.25)), Mesh3d(cube), glow));
    }

    /// Where a few rays sometimes hit a small, very bright thing, screen probes that keep each
    /// ray to a few times the light they steadily see sparkle far less than ones that don't,
    /// and the picture is hardly darker for it. Needs a card that traces rays (software Vulkan
    /// does).
    #[test]
    fn screen_probes_keep_single_bright_rays_from_sparkling() {
        let few = ScreenProbeSettings { tile: 8, rays: 4, smooth: 0, ..ScreenProbeSettings::on() };
        let Some(settled) = screen_probe_run_in(ScreenProbeSettings { rays: 256, firefly: 0.0, ..few }, lamp) else { return };
        let unkept = screen_probe_run_in(ScreenProbeSettings { firefly: 0.0, ..few }, lamp).expect("a card");
        let kept = screen_probe_run_in(few, lamp).expect("a card");
        let (unkept_tiles, unkept_pixels) = screen_probe_noise(&unkept, &settled);
        let (kept_tiles, kept_pixels) = screen_probe_noise(&kept, &settled);
        assert!(kept_tiles < unkept_tiles * 0.5, "kept down, the probes are {kept_tiles:.4} off what many rays settle on, not kept down {unkept_tiles:.4}");
        assert!(kept_pixels < unkept_pixels * 0.7, "kept down, the frames are {kept_pixels:.3} off, not kept down {unkept_pixels:.3}");
        // What the lamp gives is mostly in the few rays that are kept down, so some of its
        // light is lost; the rest of the light is not.
        let lum = |t: &[f32; 4]| 0.2126 * t[0] + 0.7152 * t[1] + 0.0722 * t[2];
        let light = |run: &[ProbeFrame]| {
            let seen: Vec<f32> = run[10..].iter().flat_map(|(tiles, _)| tiles.iter().filter(|t| t[3] > 0.0).map(lum)).collect();
            seen.iter().sum::<f32>() / seen.len() as f32
        };
        let frames = |run: &[ProbeFrame]| run[10..].iter().map(|(_, frame)| brightness(frame)).sum::<f32>() / (run.len() - 10) as f32;
        let (a, b) = (light(&kept), light(&unkept));
        assert!((a - b).abs() / b < 0.06, "keeping bright rays down changes the probes' light from {b} to {a}");
        let (a, b) = (frames(&kept), frames(&unkept));
        assert!((a - b).abs() / b < 0.02, "keeping bright rays down changes the brightness from {b} to {a}");
    }

    /// When rays a game asked for aren't traced, it can be told why, hosted or not.
    #[test]
    fn the_renderer_says_why_it_lights_without_rays() {
        let asked = RayTracingSettings { probes: Some(probes::ProbeGrid::new(Vec3::ZERO, Vec3::ONE, 1.0)), ..Default::default() };
        let traced = ActiveRender::resolve(&asked, true, false, true);
        assert!(traced.ray_tracing && traced.probes && traced.fallback.is_none());
        let hosted = ActiveRender::resolve(&asked, false, false, true);
        assert!(!hosted.probes && hosted.fallback.as_deref().is_some_and(|why| why.contains("opened its graphics device")));
        let alone = ActiveRender::resolve(&asked, false, false, false);
        assert!(alone.fallback.as_deref().is_some_and(|why| why.contains("no ray queries")));
        // Without ray queries the probes can still trace in software.
        let soft = ActiveRender::resolve(&asked, false, true, false);
        assert!(soft.probes && soft.soft_probes && !soft.ray_tracing);
        // A game that turned rays off isn't falling back from anything.
        let off = ActiveRender::resolve(&RayTracingSettings { enabled: false, ..asked }, false, false, false);
        assert!(!off.ray_tracing_requested && off.fallback.is_none());
    }


    /// What the motion pass wrote in the last frame, read back by a pass of the test's own.
    #[derive(Default)]
    struct MotionSeen(std::sync::Mutex<Option<wgpu::Buffer>>);

    fn read_motion(world: &mut World, cx: &mut PassContext) {
        if !cx.noted(MOVING) {
            *world.resource::<MotionSeen>().0.lock().unwrap() = None;
            return;
        }
        // The scene is multisampled, as it is by default: resolve it to one sample a pixel to
        // read it. Nothing is drawn; ending the pass resolves what is there.
        let motion = cx.view(slots::MOTION).clone();
        let size = motion.texture().size();
        let texture = world.resource::<Gpu>().device.create_texture(&wgpu::TextureDescriptor {
            label: Some("motion resolved"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: gpu::MOTION_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let resolved = texture.create_view(&Default::default());
        assert!(motion.texture().sample_count() > 1, "the test means to read a multisampled scene");
        cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("resolve motion"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &motion,
                resolve_target: Some(&resolved),
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let row = (size.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = world.resource::<Gpu>().device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("motion read back"),
            size: (row * size.height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        cx.encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { depth_or_array_layers: 1, ..size },
        );
        *world.resource::<MotionSeen>().0.lock().unwrap() = Some(buffer);
    }

    fn half(bits: u16) -> f32 {
        let (exponent, fraction) = (((bits >> 10) & 0x1f) as i32, (bits & 0x3ff) as f32);
        let magnitude = match exponent {
            0 => fraction * 2f32.powi(-24),
            31 => f32::INFINITY,
            e => (1.0 + fraction / 1024.0) * 2f32.powi(e - 15),
        };
        if bits & 0x8000 != 0 { -magnitude } else { magnitude }
    }

    /// A figure that stands still and waves: the arm moves across the picture, the body does
    /// not, and the blend over time is told so. Needs a graphics card (software will do).
    #[test]
    fn a_waving_arm_moves_though_the_figure_stands_still() {
        let Some((device, queue)) = card() else { return };
        let mut app = App::new();
        app.insert_resource(RayTracingSettings { enabled: false, ..Default::default() });
        app.add_plugins(crate::prelude::DefaultPlugins);
        app.host(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb, 64, 64);
        app.world.init_resource::<MotionSeen>();
        app.world
            .resource_mut::<RenderGraph>()
            .add(Pass::new("test: read motion", read_motion).reads(&[slots::MOTION]).before("blend over time"));
        // Two boxes in one mesh: the lower the body, on joint 0; the upper the arm, on joint 1.
        let mut figure = Mesh::cube(0.9);
        for corner in &mut figure.vertices {
            corner.position[1] -= 0.5;
        }
        let mut arm = Mesh::cube(0.9);
        let first = figure.vertices.len() as u32;
        for corner in &mut arm.vertices {
            corner.position[1] += 0.5;
        }
        figure.vertices.extend(arm.vertices);
        figure.indices.extend(arm.indices.iter().map(|i| i + first));
        let joints = figure.vertices.iter().map(|v| if v.position[1] > 0.0 { [1, 0, 0, 0] } else { [0, 0, 0, 0] }).collect();
        let weights = std::sync::Arc::new(SkinWeights { joints, weights: vec![[1.0, 0.0, 0.0, 0.0]; figure.vertices.len()] });
        let palette: Palette = std::sync::Arc::new(std::sync::Mutex::new(vec![Mat4::IDENTITY; 2]));
        let (source, own) = {
            let meshes = app.world.resource_mut::<Assets<Mesh>>();
            (meshes.add(figure.clone()), meshes.add(figure))
        };
        app.world.spawn((Transform::IDENTITY, Mesh3d(own), Material::default(), Skinned { source, weights, palette: palette.clone() }));
        app.world.spawn((Transform::from_xyz(0.0, 0.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y), Camera::default()));
        app.world.spawn((Transform::IDENTITY.looking_at(Vec3::new(0.3, -1.0, -0.4), Vec3::Y), DirectionalLight::default()));
        let mut seen = None;
        for frame in 0..8 {
            // The arm swings about the shoulder, a little more each frame; the body holds still.
            palette.lock().unwrap()[1] = Mat4::from_rotation_z(frame as f32 * 0.15);
            app.update();
            seen = app.world.resource::<MotionSeen>().0.lock().unwrap().take();
        }
        let buffer = seen.expect("the standing figure was drawn into the motion pass");
        let gpu = app.world.resource::<Gpu>();
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = buffer.slice(..).get_mapped_range().expect("mapped");
        let (width, height) = (gpu.config.width as usize, gpu.config.height as usize);
        let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
        let moved = |x: usize, y: usize| {
            let at = y * row + x * 4;
            let (dx, dy) = (half(u16::from_le_bytes([bytes[at], bytes[at + 1]])), half(u16::from_le_bytes([bytes[at + 2], bytes[at + 3]])));
            (dx * dx + dy * dy).sqrt()
        };
        // Drawn and moving, or drawn and still; what wasn't drawn holds the clear value, 4.
        let (mut arm, mut body) = (0, 0);
        for y in 0..height {
            for x in 0..width {
                let m = moved(x, y);
                if m < 2.0 {
                    if y < height / 2 && m > 1e-3 {
                        arm += 1;
                    }
                    if y > height / 2 + 2 && m < 1e-4 {
                        body += 1;
                    }
                }
            }
        }
        assert!(arm > 20, "only {arm} pixels of the arm moved");
        assert!(body > 20, "only {body} pixels of the body held still");
    }

}
