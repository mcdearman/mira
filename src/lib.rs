// Lets the derive macros name this crate as `::mira` from inside it too.
extern crate self as mira;

pub mod actions;
pub mod actor;
pub mod app;
pub mod asset_cache;
pub mod audio;
pub mod changes;
pub mod asset_server;
pub mod assets;
/// The entity component system, which is a crate of its own: `mira_ecs`.
pub use mira_ecs as ecs;
pub mod feature;
pub mod gamepad;
pub mod grass;
pub mod ground;
pub mod input;
pub mod land;
pub mod live;
pub mod logging;
pub mod mcp;
pub mod mode;
pub mod mcp_http;
pub mod nav;
pub mod noise;
pub mod package;
pub mod panes;
pub mod private_temp;
pub mod physics;
pub mod plugin;
pub mod prefab;
pub mod reflect;
pub mod relation;
pub mod save;
pub mod remote;
pub mod render;
pub mod signal;
pub mod signal_rules;
pub mod sprite;
pub mod state;
pub mod tasks;
pub mod time;
pub mod touch;
pub mod transform;
pub mod voxel;
pub mod water;
pub mod window;

pub use glam;

pub mod prelude {
    pub use crate::{
        actions::{Actions, Binding},
        app::{App, AppExit, DefaultPlugins, Plugin, Stage},
        asset_server::{AssetServer, Model},
        assets::{Assets, Handle},
        audio::{Audio, AudioListener, AudioSource, Playback, Sound},
        ecs::prelude::*,
        feature::{Feature, Features},
        gamepad::{Gamepads, PadAxis, PadButton},
        grass::{Grass, GrassState, GrassStyle, Growth, Trodden},
        ground::{GroundKind, Grounds},
        input::{ButtonInput, KeyCode, Mouse, MouseButton},
        land::{Land, LandShape, LandState, LandViewer},
        live::{Failure, FrameStats, History, Live},
        mode::GameMode,
        nav::{NavGrid, Navigator, Walker},
        physics::{
            fluid::{Emitter, ParticleFluid, WaterSurface},
            vehicle::{Axle, Footing, PlayerDriver, Vehicle, VehicleControls, VehicleState, VehicleWheel},
            walker::{BodyPart, PlayerWalker, WalkerControls, WalkerPart, WalkerState},
            BodyKind, CharacterController, Collider, Joint, JointKind, PhysicsPlugin, PhysicsWorld,
            RigidBody,
        },
        prefab::{PrefabInstance, PrefabPlugin, Prefabs},
        reflect::{NotSaved, Reflect, Scene, TypeRegistry},
        save::{SaveGames, SaveInfo},
        render::{
            AmbientLight, Animator, Camera, Color, DebugLines, DirectionalLight, Environment, Fog, Gait,
            GltfScene, Image, Leg, Limb, LodLevel, Lods, Material, Mesh, Mesh3d, NotShadowCaster,
            Multisampling, Particle, ParticleEmitter, Particles, Pattern, Playing, PointLight, PostProcess, RayTracingSettings, Reach, ShadowSettings, Sky, SkyNeighbour, SkyState, SpotLight, Surface, ViewMode, ViewTarget,
            VolumetricLight,
        },
        relation::{Related, Relation, WhenTargetGoes},
        signal::{
            signal, signal_became_false, signal_became_true, Compare, Op, Signal, SignalChanged,
            SignalPlugin, Signals,
        },
        sprite::Sprite,
        state::{in_state, NextState, State, States},
        time::{FixedTime, Time},
        touch::{Gesture, Swipe, Touches},
        transform::{
            Children, GlobalTransform, HierarchyCommands, Interpolate, Name, Parent, Transform,
        },
        water::{InWater, Lake, LakeState, Spring},
        voxel::{BlockId, BlockRegistry, ChunkViewer, VoxelPlugin, VoxelSettings, VoxelWorld},
        window::{Lifecycle, Window, WindowFocused, WindowResized, WindowSettings},
    };
    pub use glam::{EulerRot, IVec3, Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
}
