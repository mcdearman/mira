//! Where the ship goes: four worlds, each at two times. A world's hills come from its seed
//! and nothing else, so the same place stands there at both of them, older.

use mira::{
    glam::{Vec2, Vec3},
    prelude::*,
    render::{
        surfaces::{self, Maps},
        Clouds, LodLevel, Lods, Mesh, Neighbour, SkySpec, Water, Waves,
    },
};

use crate::{
    country::{Country, Paint, Stock},
    globe::Frame,
    grass::Meadow,
    land::{Land, HOME},
    noise::{lerp, Dice},
    pieces::period,
    shapes::{stone, turned, vertex, TAU},
    strew,
};

/// Which world, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    /// 0 the Downs, 1 Kharis, 2 Ansa, 3 one that is on no chart.
    pub world: usize,
    pub late: bool,
    /// For the uncharted ones.
    pub seed: u32,
}

pub const WORLDS: usize = 4;

impl Choice {
    /// Whether one would step out at the same place and time. A seed is only for the uncharted.
    pub fn same(&self, other: Self) -> bool {
        *self == Self { seed: if self.world == 3 { other.seed } else { self.seed }, ..other }
    }

    pub fn place(&self) -> String {
        match self.world {
            0 => "The Downs, Earth".into(),
            1 => "Kharis".into(),
            2 => "Ansa, moon of Orrin".into(),
            _ => format!("Uncharted {:04}", self.seed % 10_000),
        }
    }

    pub fn time(&self) -> &'static str {
        match (self.world, self.late) {
            (0, false) => "2400 BC, a morning in June",
            (0, true) => "Five billion years on",
            (1, false) => "The age of water",
            (1, true) => "The age of dust",
            (2, false) => "First winter",
            (2, true) => "The thaw",
            (_, false) => "Early",
            (_, true) => "Late",
        }
    }

    /// Which globe stands over the desk for it: see `globe.wgsl`.
    pub fn globe(&self) -> u32 {
        if self.world == 3 { 0 } else { self.world as u32 * 2 + 1 + self.late as u32 }
    }

    /// The seed of its land.
    pub fn ground(&self) -> u32 {
        [101, 211, 307, self.seed.wrapping_mul(7919).wrapping_add(13)][self.world]
    }
}

/// What is in the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Air {
    Clear,
    /// Pollen and gnats in the light.
    Motes,
    Snow,
    Dust,
    /// Steam from the ground.
    Steam,
}

/// How a place sounds: see `sound.rs`.
#[derive(Clone, Copy, Debug)]
pub struct Voice {
    pub wind: f32,
    pub howl: f32,
    pub water: f32,
    pub birds: f32,
}

/// What it is like underfoot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Underfoot {
    Grass,
    Stone,
    Sand,
    Snow,
    Deck,
}

/// Everything about how a place looks but its land.
pub struct Look {
    pub sky: SkySpec,
    pub fog: Fog,
    pub shafts: VolumetricLight,
    pub post: PostProcess,
    pub air: Air,
    pub voice: Voice,
    pub underfoot: Underfoot,
}

/// A world made and not yet stood in: it can be made on any thread.
pub struct Made {
    pub choice: Choice,
    pub look: Look,
    pub environment: Environment,
    stock: Stock,
    ground_images: [Image; 4],
    ground_material: Material,
    water: fn(Handle<Mesh>) -> Water,
    waves: Waves,
    rock_images: Vec<[Image; 3]>,
    shapes: Vec<Shape>,
    pub meadow: Option<Meadow>,
}

/// A kind of thing that lies about: its shape at each distance.
struct Shape {
    lods: Vec<(Mesh, f32)>,
    picture: usize,
    material: Material,
}

/// The ball round everything that the sky of space is seen on.
pub struct Heavens;
impl Component for Heavens {}

/// Which entities belong to the world outside and go when it does.
pub struct Scenery;
impl Component for Scenery {}

/// The pictures of the world outside, to be let go with it.
#[derive(Default)]
pub struct Borrowed {
    images: Vec<Handle<Image>>,
    meshes: Vec<Handle<Mesh>>,
}

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

impl Look {
    pub fn of(choice: Choice) -> Self {
        let sun = |level: f32, up: f32| v(level.to_radians().sin(), up.to_radians().tan(), level.to_radians().cos()).normalize();
        let blue = v(0.046, 0.108, 0.265);
        let post = |exposure: f32, contrast: f32, saturation: f32| PostProcess { exposure, contrast, saturation, bloom: 0.05, vignette: 0.32, grain: 0.1, sharpen: 0.3, taa: true, ..Default::default() };
        let shafts = |density: f32, falloff: f32| VolumetricLight { enabled: true, density, anisotropy: 0.72, height_falloff: falloff, base_height: 0.0, max_distance: 140.0 };
        match (choice.world, choice.late) {
            (0, false) => Self {
                sky: SkySpec { sun: sun(21.0, 11.0), sunlight: v(5.4, 5.3, 5.3), sun_radius: 0.0052, air: blue * 0.8, dust: 0.022, dust_color: v(1.0, 0.95, 0.9), clouds: Some(Clouds { cover: 0.36, size: 1900.0, depth: 0.55, drawn: 0.35, seed: 12 }), veil: 0.55, stars: 0.0, neighbour: None, land: v(0.09, 0.12, 0.05) },
                fog: Fog { density: 0.0016, height_falloff: 0.035, base_height: -4.0, start: 0.0 },
                shafts: shafts(0.006, 0.12),
                post: PostProcess { highlight_tint: Color::rgb(1.04, 1.0, 0.94), shadow_tint: Color::rgb(0.96, 0.99, 1.05), ..post(1.35, 1.28, 1.08) },
                air: Air::Motes,
                voice: Voice { wind: 0.35, howl: 0.0, water: 0.0, birds: 1.0 },
                underfoot: Underfoot::Grass,
            },
            (0, true) => Self {
                sky: SkySpec { sun: sun(12.0, 17.0), sunlight: v(5.0, 2.3, 0.95), sun_radius: 0.27, air: v(0.02, 0.03, 0.05), dust: 0.009, dust_color: v(1.0, 0.62, 0.42), clouds: None, veil: 0.0, stars: 0.2, neighbour: None, land: v(0.4, 0.3, 0.24) },
                fog: Fog { density: 0.0011, height_falloff: 0.01, base_height: 0.0, start: 0.0 },
                shafts: shafts(0.004, 0.03),
                post: PostProcess { highlight_tint: Color::rgb(1.03, 0.99, 0.95), ..post(1.15, 1.3, 1.0) },
                air: Air::Dust,
                voice: Voice { wind: 0.5, howl: 0.7, water: 0.0, birds: 0.0 },
                underfoot: Underfoot::Sand,
            },
            (1, false) => Self {
                sky: SkySpec { sun: sun(62.0, 34.0), sunlight: v(5.0, 4.9, 4.7), sun_radius: 0.0062, air: v(0.05, 0.1, 0.19), dust: 0.03, dust_color: v(1.0, 0.94, 0.85), clouds: Some(Clouds { cover: 0.42, size: 2300.0, depth: 0.7, drawn: 0.0, seed: 77 }), veil: 0.25, stars: 0.0, neighbour: Some(Neighbour { toward: v(-0.55, 0.42, 1.0), radius: 0.045, pale: v(0.8, 0.76, 0.7), dark: v(0.4, 0.37, 0.34), bands: 0.0, rings: None }), land: v(0.35, 0.18, 0.1) },
                fog: Fog { density: 0.0007, height_falloff: 0.006, base_height: 0.0, start: 0.0 },
                shafts: shafts(0.003, 0.05),
                post: post(0.92, 1.3, 1.08),
                air: Air::Steam,
                voice: Voice { wind: 0.2, howl: 0.0, water: 1.0, birds: 0.0 },
                underfoot: Underfoot::Stone,
            },
            (1, true) => Self {
                sky: SkySpec { sun: sun(-52.0, 11.0), sunlight: v(5.2, 4.8, 4.2), sun_radius: 0.0062, air: v(0.02, 0.034, 0.05), dust: 0.055, dust_color: v(1.0, 0.74, 0.5), clouds: None, veil: 0.2, stars: 0.0, neighbour: Some(Neighbour { toward: v(0.55, 0.62, 1.0), radius: 0.045, pale: v(0.8, 0.7, 0.6), dark: v(0.4, 0.34, 0.3), bands: 0.0, rings: None }), land: v(0.42, 0.23, 0.12) },
                fog: Fog { density: 0.0013, height_falloff: 0.012, base_height: 0.0, start: 0.0 },
                shafts: shafts(0.002, 0.05),
                post: PostProcess { highlight_tint: Color::rgb(1.04, 1.0, 0.94), shadow_tint: Color::rgb(0.97, 0.98, 1.04), ..post(1.2, 1.3, 1.02) },
                air: Air::Dust,
                voice: Voice { wind: 0.8, howl: 0.5, water: 0.0, birds: 0.0 },
                underfoot: Underfoot::Sand,
            },
            (2, late) => {
                let neighbour = Some(Neighbour { toward: v(-0.42, 0.50, 1.0), radius: 0.27, pale: v(0.78, 0.66, 0.5), dark: v(0.42, 0.27, 0.17), bands: 17.0, rings: Some((1.28, 2.35, v(0.42, 1.0, -0.22))) });
                if late {
                    Self {
                        sky: SkySpec { sun: sun(58.0, 22.0), sunlight: v(4.6, 4.6, 4.6), sun_radius: 0.004, air: v(0.04, 0.085, 0.17), dust: 0.03, dust_color: v(0.95, 0.95, 0.98), clouds: Some(Clouds { cover: 0.5, size: 2600.0, depth: 0.75, drawn: 0.15, seed: 31 }), veil: 0.35, stars: 0.0, neighbour, land: v(0.06, 0.06, 0.065) },
                        fog: Fog { density: 0.0012, height_falloff: 0.008, base_height: 0.0, start: 0.0 },
                        shafts: shafts(0.004, 0.06),
                        post: post(1.35, 1.25, 1.02),
                        air: Air::Steam,
                        voice: Voice { wind: 0.4, howl: 0.1, water: 0.8, birds: 0.0 },
                        underfoot: Underfoot::Stone,
                    }
                } else {
                    Self {
                        sky: SkySpec { sun: sun(-68.0, 13.0), sunlight: v(4.4, 4.5, 4.8), sun_radius: 0.004, air: v(0.012, 0.03, 0.075), dust: 0.007, dust_color: v(0.9, 0.95, 1.0), clouds: None, veil: 0.15, stars: 0.5, neighbour, land: v(0.55, 0.6, 0.66) },
                        fog: Fog { density: 0.0007, height_falloff: 0.006, base_height: 0.0, start: 0.0 },
                        shafts: shafts(0.0015, 0.05),
                        post: PostProcess { shadow_tint: Color::rgb(0.95, 0.99, 1.06), ..post(1.0, 1.28, 1.05) },
                        air: Air::Snow,
                        voice: Voice { wind: 0.7, howl: 0.6, water: 0.0, birds: 0.0 },
                        underfoot: Underfoot::Snow,
                    }
                }
            }
            (_, late) => {
                let mut dice = Dice::new(choice.ground() + 5);
                let hue = |d: &mut Dice| v(d.between(0.25, 1.0), d.between(0.25, 1.0), d.between(0.25, 1.0));
                let tint = hue(&mut dice);
                let air = v(0.045, 0.1, 0.2).lerp(tint * 0.14, 0.7) * if late { 0.55 } else { 1.0 };
                let star = v(5.0, dice.between(3.4, 4.9), dice.between(2.2, 5.0));
                let up = dice.between(9.0, 40.0);
                let clouds = Clouds { cover: dice.between(0.2, 0.55), size: dice.between(1300.0, 3000.0), depth: dice.between(0.4, 0.8), drawn: dice.unit() * 0.5, seed: dice.roll() % 1000 };
                let clouds = (!late).then_some(clouds);
                let far = dice.between(-70.0, 70.0f32).to_radians();
                let ringed = dice.unit() > 0.45;
                let neighbour = Some(Neighbour { toward: v(far.sin(), dice.between(0.3, 0.9), far.cos()), radius: dice.between(0.05, 0.3), pale: hue(&mut dice) * 0.8, dark: hue(&mut dice) * 0.35, bands: if dice.unit() > 0.4 { dice.between(9.0, 24.0) } else { 0.0 }, rings: ringed.then(|| (1.3, dice.between(1.8, 2.5), v(dice.between(-0.6, 0.6), 1.0, dice.between(-0.4, 0.4)))) });
                let level = dice.between(-80.0, 80.0);
                Self {
                    sky: SkySpec { sun: sun(level, up), sunlight: star, sun_radius: dice.between(0.004, 0.02), air, dust: dice.between(0.02, 0.1), dust_color: Vec3::ONE.lerp(tint, 0.35), clouds, veil: dice.unit() * 0.5, stars: if late { 0.6 } else { 0.0 }, neighbour, land: v(0.25, 0.2, 0.17) },
                    fog: Fog { density: dice.between(0.0008, 0.002), height_falloff: 0.01, base_height: 0.0, start: 0.0 },
                    shafts: shafts(0.005, 0.05),
                    post: post(1.15, 1.28, 1.05),
                    air: if late { Air::Dust } else { Air::Motes },
                    voice: Voice { wind: 0.6, howl: 0.3, water: if late { 0.0 } else { 0.5 }, birds: 0.0 },
                    underfoot: if late { Underfoot::Sand } else { Underfoot::Stone },
                }
            }
        }
    }
}

/// The two materials the ground is made of, what lies on the rock, and how much.
fn ground_maps(choice: Choice, size: u32) -> (Maps, Maps, Vec3, f32) {
    use surfaces::{
        stone::{basalt, gneiss, sandstone, travertine},
        stuff::{ice, salt, sand, turf},
    };
    let red = |size| sandstone(size, v(0.52, 0.255, 0.14), v(0.27, 0.105, 0.055), 203);
    let grey = |size, pale: f32| gneiss(size, v(0.165, 0.16, 0.156) * pale, v(0.05, 0.049, 0.053) * pale, 205);
    match (choice.world, choice.late) {
        (0, false) => (turf(size, 0), sandstone(size, v(0.55, 0.53, 0.47), v(0.3, 0.29, 0.25), 201), v(0.05, 0.07, 0.02), 0.8),
        (0, true) => (salt(size, 0), sandstone(size, v(0.5, 0.4, 0.32), v(0.24, 0.17, 0.13), 202), v(0.55, 0.47, 0.4), 0.7),
        (1, false) => (travertine(size, 0), red(size), v(0.36, 0.185, 0.1), 0.35),
        (1, true) => (sand(size, v(0.5, 0.265, 0.12), 204), red(size), v(0.48, 0.26, 0.12), 0.75),
        (2, false) => (ice(size, 0.72, 0), grey(size, 1.0), v(0.8, 0.85, 0.9), 1.0),
        (2, true) => (basalt(size, 0), grey(size, 0.8), v(0.7, 0.74, 0.78), 0.12),
        (_, late) => {
            let mut dice = Dice::new(choice.ground() + 9);
            let mut hue = |low: f32, high: f32| v(dice.between(low, high), dice.between(low, high), dice.between(low, high));
            let (a, b) = (hue(0.12, 0.6), hue(0.12, 0.5));
            let first = if late { salt(size, 0) } else { sand(size, a, choice.ground()) };
            let seed = choice.ground() + 1;
            (first, if Land::new(choice).bedded() { sandstone(size, b, b * 0.42, seed) } else { gneiss(size, b * 0.8, b * 0.32, seed) }, a, 0.6)
        }
    }
}

/// What a world's water is like, on whatever mesh, and what the wind does to it.
fn waters_of(choice: Choice) -> (fn(Handle<Mesh>) -> Water, Waves) {
    let wind = Vec2::new(0.86, 0.5);
    match (choice.world, choice.late) {
        // Out over the open Atlantic, with a swell from far off.
        (0, _) => (|mesh| Water::sea(mesh), Waves { wind: 6.5, toward: wind, swell: 0.8, swell_length: 46.0, gusts: 0.55 }),
        // Springs full of lime, milky where they are deep, in pools the wind hardly gets down to.
        (1, _) => (|mesh| Water { waves: 0.75, ..Water::clear(mesh).colored(Color::rgb(0.5, 0.875, 0.86), Color::rgb(0.045, 0.19, 0.205), 0.24) }, Waves { wind: 1.6, toward: wind, gusts: 0.8, ..Default::default() }),
        // Melted snow over black rock.
        (2, _) => (|mesh| Water::clear(mesh), Waves { wind: 2.6, toward: -wind, gusts: 0.7, ..Default::default() }),
        _ => (|mesh| Water::lake(mesh), Waves { wind: 3.5, toward: wind, ..Default::default() }),
    }
}

impl Made {
    /// Makes a world. It takes every core for a few seconds.
    pub fn new(choice: Choice, detail: u32) -> Self {
        let land = Land::new(choice);
        let look = Look::of(choice);
        let environment = look.sky.paint(detail * 4);
        let frame = Frame::standing(&land.globe, HOME, 0.0, 0.0);
        let stock = Stock::new(land, frame, look.sky.sun.as_dvec3());

        let (level, rock, settled, much) = ground_maps(choice, detail);
        let (normal, finish) = level.together(&rock);
        // Whole numbers of each picture between one seam of the charts and the next.
        let every = period(&land);
        let often = |across: f32| ((every / across as f64).round() / every) as f32;
        let ground_material = Material {
            color: Color::WHITE,
            roughness: 1.0,
            metallic: 0.0,
            normal_strength: 0.0,
            height_scale: 0.0,
            subsurface: much,
            weathering: if land.bedded() { 1.0 } else { 0.0 },
            emissive: Color::rgb(settled.x, settled.y, settled.z),
            flow: Vec2::new(often(level.across), often(rock.across)),
            ..Default::default()
        };
        let ground_images = [level.color(), normal, finish, rock.color()];
        let (water, waves) = waters_of(choice);
        let meadow = (choice.world == 0 && !choice.late).then(|| Meadow::about(&land, &frame, Vec2::ZERO, Vec2::ZERO));
        let (shapes, rock_images) = shapes(&land, detail);
        Self { choice, look, environment, stock, ground_images, ground_material, water, waves, rock_images, shapes, meadow }
    }

    /// Puts it in the world. What was there before must have been cleared.
    pub fn stand(self, commands: &mut Commands, meshes: &mut Assets<Mesh>, images: &mut Assets<Image>) -> (Standing, Option<Meadow>) {
        let mut borrowed = Borrowed::default();
        let mut picture = |image: Image, borrowed: &mut Borrowed| {
            let handle = images.add(image);
            borrowed.images.push(handle);
            handle
        };
        let [color, normal, finish, other] = self.ground_images.map(|image| picture(image, &mut borrowed));
        let mut ground = self.ground_material;
        (ground.base_color_texture, ground.normal_texture, ground.metallic_roughness_texture, ground.height_texture) = (Some(color), Some(normal), Some(finish), Some(other));
        let pictures: Vec<[Handle<Image>; 3]> = self.rock_images.into_iter().map(|three| three.map(|image| picture(image, &mut borrowed))).collect();
        let shapes = self
            .shapes
            .into_iter()
            .map(|shape| {
                let [color, normal, finish] = pictures[shape.picture];
                let material = Material { base_color_texture: Some(color), normal_texture: Some(normal), metallic_roughness_texture: Some(finish), ..shape.material };
                let last = shape.lods.len() - 1;
                let levels = shape.lods.into_iter().enumerate().map(|(i, (mesh, far))| {
                    let mesh = meshes.add(mesh);
                    borrowed.meshes.push(mesh);
                    let max_distance = if i < last { strew::gives_way(far) } else { far };
                    LodLevel { mesh, material, max_distance }
                });
                Lods(levels.collect())
            })
            .collect();
        let country = {
            let sky = &self.look.sky;
            let land = self.stock.land;
            let (dry, ice) = land.climates();
            let clouds = sky.clouds.map_or(0.0, |clouds| (clouds.cover * 1.5).min(0.85));
            let thin = if land.globe.radius > 3e6 { 10_000.0 } else { 8000.0 };
            let above = [sky.air.extend(thin), sky.sunlight.extend(sky.dust), Vec4::new(0.0, clouds, dry, ice)];
            Country::new(self.stock, Paint { ground, water: self.water, shapes }, self.meadow.is_some(), above, meshes, commands)
        };
        // Seen only from high up, and out of the way until then.
        let mut heavens = crate::shapes::ball(4);
        crate::shapes::inside_out(&mut heavens);
        let stars = self.look.sky.stars.max(0.8);
        let heavens = meshes.add(heavens);
        borrowed.meshes.push(heavens);
        commands.spawn((Transform::IDENTITY.with_scale(Vec3::splat(1e-6)), Mesh3d(heavens), Material { emissive: Color::rgb(stars, stars, stars), ..Default::default() }, Surface::new("parallax::heavens"), NotShadowCaster, Heavens, Scenery));
        let (at, light) = self.environment.sun_light();
        commands.spawn((at, light, Scenery));
        commands.insert_resource(self.environment);
        commands.insert_resource(self.look.fog);
        commands.insert_resource(self.look.shafts);
        commands.insert_resource(self.waves);
        commands.insert_resource(country.values());
        (Standing { choice: self.choice, country, air: self.look.air, voice: self.look.voice, underfoot: self.look.underfoot, post: self.look.post, sky: self.look.sky, fog: self.look.fog, shafts: self.look.shafts, fog_base: self.look.fog.base_height, borrowed }, self.meadow)
    }
}

/// The shapes of what lies about on a world, in the order `strew` numbers them, and their
/// pictures.
fn shapes(land: &Land, detail: u32) -> (Vec<Shape>, Vec<[Image; 3]>) {
    let c = land.choice;
    let (_, _, settled, much) = ground_maps(c, 8);
    let pictures = |maps: Maps| {
        let p = maps.pictures();
        [p.color, p.normal, p.finish]
    };
    // The stuff of the stones that lie about.
    let maps = match (c.world, c.late) {
        (0, _) => surfaces::stone::limestone(detail, 0),
        _ => ground_maps(c, detail).1,
    };
    let often = 1.0 / maps.across * if c.world == 0 { 1.0 } else { 1.7 };
    let ice = surfaces::stuff::ice(if c.world == 2 { detail } else { 8 }, 0.12, 0);
    let images = vec![pictures(maps), pictures(ice)];
    let material = |often: f32, tint: Vec3, settled: (Vec3, f32), rough: f32| Material {
        color: Color::rgb(tint.x, tint.y, tint.z),
        roughness: rough,
        metallic: 0.0,
        normal_strength: 0.0,
        subsurface: settled.1,
        emissive: Color::rgb(settled.0.x, settled.0.y, settled.0.z),
        flow: Vec2::new(often, 0.0),
        ..Default::default()
    };
    let (old, blocky) = (c.late && c.world == 0, if c.world == 0 { 0.3 } else { 0.85 });
    let common = material(often, Vec3::ONE, (settled, much), 1.0);
    let mut out: Vec<Shape> = (0..strew::STONES as u32)
        .map(|kind| {
            let shape = |splits| stone(splits, blocky, c.ground() + kind * 17);
            Shape { lods: vec![(shape(5), 9.0), (shape(4), 30.0), (shape(3), 90.0), (shape(2), 280.0), (shape(1), 1500.0)], picture: 0, material: common }
        })
        .collect();

    // Blades of ice.
    for kind in 0..strew::SHARDS {
        let shape = turned(&[Vec2::new(0.52, 0.0), Vec2::new(0.5, 0.62 + kind as f32 * 0.05), Vec2::new(0.12, 0.98), Vec2::new(0.0, 1.0)], 0.0, TAU, 5 + kind as u32 % 3);
        // Hewn faces: no vertex shared from one to the next.
        let mut flat = Mesh::default();
        for t in shape.indices.as_chunks::<3>().0 {
            let lean = |q: Vec3| q + v((q.y * 1.9 + kind as f32).sin() * 0.16, 0.0, (q.y * 1.3).cos() * 0.12);
            let [a, b, c] = t.map(|i| lean(Vec3::from(shape.vertices[i as usize].position)));
            let n = (b - a).cross(c - a).normalize_or(Vec3::Y);
            let first = vertex(&mut flat, a, n, Vec2::ZERO);
            vertex(&mut flat, b, n, Vec2::ZERO);
            vertex(&mut flat, c, n, Vec2::ZERO);
            flat.indices.extend([first, first + 1, first + 2]);
        }
        out.push(Shape { lods: vec![(flat, 900.0)], picture: 1, material: material(0.4, v(0.9, 1.05, 1.1), (v(0.8, 0.85, 0.9), 0.5), 0.8) });
    }
    if c.world != 0 {
        return (out, images);
    }

    // The stones of a ring.
    let moss = material(often, Vec3::ONE, if old { (settled, 0.7) } else { (v(0.06, 0.085, 0.02), 0.55) }, 1.0);
    let stones = strew::uprights(c.ground());
    for stone in &stones {
        let (wide, tall, thick) = stone.size.into();
        let left = lerp(0.28, 0.6, stone.gone);
        // Dressed square, the edges worn; much later, stumps.
        let shape = |splits: u32| {
            let mut mesh = crate::shapes::ball(splits);
            for vtx in &mut mesh.vertices {
                let d = Vec3::from(vtx.position);
                let power = if old { 3.0f32 } else { 6.5 };
                let r = (d.x.abs().powf(power) + d.y.abs().powf(power) + d.z.abs().powf(power)).powf(-1.0 / power);
                let mut q = d * r * 0.5;
                q *= if old { v(wide * 0.8, tall * left, thick * 0.8) } else { v(wide, tall + 0.8, thick) };
                // Narrower toward the top, and hollowed by weather.
                let up = (q.y / tall + 0.5).clamp(0.0, 1.0);
                q.x *= lerp(1.06, 0.88, up);
                q.z *= lerp(1.06, 0.9, up);
                let k = crate::noise::fractal3(q * 0.85, 5, 0.55, stone.seed);
                let grooves = crate::noise::fractal3(v(q.x * 2.6, q.y * 0.5, q.z * 2.6), 4, 0.55, stone.seed + 3);
                q += d * (k * if old { 0.34 } else { 0.15 } + grooves * if old { 0.16 } else { 0.07 });
                vtx.position = q.into();
            }
            crate::shapes::smooth(&mut mesh);
            mesh
        };
        out.push(Shape { lods: vec![(shape(6), 7.0), (shape(5), 24.0), (shape(4), 2000.0)], picture: 0, material: moss });
    }
    for stone in &stones {
        let shape = |splits: u32| {
            let mut mesh = crate::shapes::ball(splits);
            for vtx in &mut mesh.vertices {
                let d = Vec3::from(vtx.position);
                let r = (d.x.abs().powf(7.0) + d.y.abs().powf(7.0) + d.z.abs().powf(7.0)).powf(-1.0 / 7.0);
                let q = d * r * 0.5 * v(strew::span() * 0.985, 0.82, 1.05);
                vtx.position = (q + d * crate::noise::fractal3(q * 1.1, 5, 0.55, stone.seed ^ 0x3f1) * 0.1).into();
            }
            crate::shapes::smooth(&mut mesh);
            mesh
        };
        out.push(Shape { lods: vec![(shape(5), 24.0), (shape(4), 2000.0)], picture: 0, material: moss });
    }
    for k in 0..2 {
        out.push(Shape { lods: vec![(stone(5, 0.5, c.ground() + 700 + k), 2000.0)], picture: 0, material: moss });
    }
    (out, images)
}

/// The world outside the door, as it stands: what the rest of the game asks about it.
pub struct Standing {
    pub choice: Choice,
    pub country: Country,
    pub air: Air,
    pub voice: Voice,
    pub underfoot: Underfoot,
    pub post: PostProcess,
    pub sky: SkySpec,
    /// Its haze and its shafts of light near the ground.
    pub fog: Fog,
    pub shafts: VolumetricLight,
    /// How high its haze lies over the low ground.
    pub fog_base: f32,
    pub borrowed: Borrowed,
}

impl Standing {
    /// Lets go of everything that was made for it, once nothing is drawn with it.
    pub fn give_back(self, meshes: &mut Assets<Mesh>, images: &mut Assets<Image>) {
        for mesh in self.country.meshes() {
            meshes.remove(mesh);
        }
        self.borrowed.give_back(meshes, images);
    }
}

impl Borrowed {
    /// Lets the pictures and meshes go, once nothing is drawn with them.
    fn give_back(self, meshes: &mut Assets<Mesh>, images: &mut Assets<Image>) {
        for mesh in self.meshes {
            meshes.remove(mesh);
        }
        for image in self.images {
            images.remove(image);
        }
    }
}

/// The land's own shaders.
pub const SHADERS: [(&str, &str); 3] = [("parallax::heavens", concat!(include_str!("air.wgsl"), include_str!("heavens.wgsl"))), ("parallax::ground", concat!(include_str!("air.wgsl"), include_str!("ground.wgsl"))), ("parallax::rock", include_str!("rock.wgsl"))];

/// Something that stands on the land and is in the way, as an upright round.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub at: Vec2,
    pub wide: f32,
    /// How high its foot and its top are.
    pub low: f32,
    pub top: f32,
    /// Its top is a dome and not a flat.
    pub domed: bool,
}

impl Block {
    /// How high its top is over a place, if it is under it at all.
    pub fn over(&self, p: Vec2) -> Option<f32> {
        let r = p.distance(self.at) / self.wide;
        (r < 1.0).then(|| if self.domed { lerp(self.top - self.wide * 0.8, self.top, (1.0 - r * r).sqrt()) } else { self.top })
    }

    /// How far one is outside it: an upright of a girth and a height with its feet at `p`.
    pub fn free(&self, p: Vec3, girth: f32, tall: f32) -> f32 {
        let aside = Vec2::new(p.x, p.z).distance(self.at) - self.wide - girth;
        aside.max(p.y - self.top).max(self.low - p.y - tall)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::country::Here;

    fn here(choice: Choice) -> Here {
        let land = Land::new(choice);
        Here { land, frame: Frame::standing(&land.globe, HOME, 0.0, 0.0) }
    }

    fn all() -> impl Iterator<Item = Choice> {
        (0..WORLDS).flat_map(|world| [false, true].map(|late| Choice { world, late, seed: 4 }))
    }

    /// Whatever the seed, the ship stands on level dry ground, and one can walk out of it.
    #[test]
    fn a_charted_place_is_the_same_whatever_the_seed() {
        let here = Choice { world: 1, late: false, seed: 7 };
        assert!(here.same(Choice { seed: 8, ..here }) && !here.same(Choice { late: true, ..here }));
        let far = Choice { world: 3, ..here };
        assert!(far.same(far) && !far.same(Choice { seed: 8, ..far }));
    }

    #[test]
    fn the_ship_stands_level_and_dry() {
        let uncharted = (0..200).flat_map(|seed| [false, true].map(|late| Choice { world: 3, late, seed }));
        for choice in all().chain(uncharted) {
            let land = here(choice);
            for i in 0..64 {
                let p = Vec2::new(0.0, -1.2) + Vec2::from_angle(i as f32 * TAU / 64.0) * 2.6;
                let h = land.height(p);
                assert!(h.abs() < 0.13, "{choice:?} at {p}: {h}");
                assert!(land.water(p).is_none_or(|w| w < h), "{choice:?} is under water at {p}");
            }
            for i in 0..40 {
                let (a, b) = (land.height(Vec2::new(0.0, i as f32 * 0.2)), land.height(Vec2::new(0.0, i as f32 * 0.2 + 0.2)));
                assert!((a - b).abs() < 0.16, "{choice:?}: a step of {} at {}", b - a, i as f32 * 0.2);
            }
        }
    }

    /// The same hills stand there at both times.
    #[test]
    fn a_place_is_the_same_place_later() {
        for world in 0..3 {
            let [early, late] = [false, true].map(|late| here(Choice { world, late, seed: 0 }));
            let places: Vec<Vec2> = (0..400).map(|i| Vec2::from_angle(i as f32 * 2.4) * (150.0 + i as f32 * 4.0)).collect();
            let of = |land: &Here| places.iter().map(|p| land.height(*p)).collect::<Vec<_>>();
            let (a, b) = (of(&early), of(&late));
            let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
            let (ma, mb) = (mean(&a), mean(&b));
            let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
            for (x, y) in a.iter().zip(&b) {
                (ab, aa, bb) = (ab + (x - ma) * (y - mb), aa + (x - ma).powi(2), bb + (y - mb).powi(2));
            }
            assert!(ab / (aa * bb).sqrt() > 0.85, "world {world}: {}", ab / (aa * bb).sqrt());
        }
    }
}
