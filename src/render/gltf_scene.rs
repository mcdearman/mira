//! Loads glTF 2.0 scenes (`.gltf` + `.bin`, or `.glb`) as meshes and PBR materials.
//!
//! Skins and animations are ignored: skinned meshes load in their bind pose, so pose figures
//! in a modelling tool and export the result.

use std::{collections::HashMap, path::Path};

use anyhow::Context;
use glam::{Mat4, Vec2, Vec3};

use super::{
    animation::{AnimationClip, Animator, Channel, Property, SkinWeights, Skeleton, Skinned},
    image::Image,
    mesh::Vertex,
    Color, Material, Mesh, Mesh3d,
};
use crate::{
    assets::{Assets, Handle},
    ecs::{Commands, Entity, World},
    transform::{Parent, Transform},
};

/// A model file read and decoded, not yet made into meshes and images. See
/// [`GltfScene::import`].
pub struct Imported(Read);

/// What a model file was read as.
enum Read {
    Gltf(Box<GltfRead>),
    /// A motion recording (`.bvh`): a skeleton, its clip, and no meshes but its figure.
    Recording(super::bvh::Recording),
}

/// A glTF file read.
struct GltfRead {
    document: gltf::Document,
    buffers: Vec<gltf::buffer::Data>,
    images: Vec<gltf::image::Data>,
    /// Images made ready ahead of the build, by which image of the file and whether it is
    /// colour: see [`Imported::prepare`].
    ready: HashMap<(usize, bool), Image>,
}

/// The biggest motion recording read, in bytes.
pub const MOST_RECORDING_FILE: u64 = 256 << 20;

/// One drawable piece of a glTF scene: a primitive, its material, and where it sits relative
/// to the scene's origin.
#[derive(Clone, Debug)]
pub struct GltfPart {
    pub name: String,
    pub mesh: Handle<Mesh>,
    pub material: Material,
    /// The material's name in the file, for recolouring particular parts.
    pub material_name: String,
    pub transform: Mat4,
    /// For a skinned part, the joints moving each vertex. Its transform is then the identity:
    /// the skeleton places it.
    pub skin: Option<std::sync::Arc<SkinWeights>>,
}

/// A loaded glTF file.
#[derive(Clone, Debug, Default)]
pub struct GltfScene {
    pub parts: Vec<GltfPart>,
    /// Bounds of all parts, in scene space.
    pub min: Vec3,
    pub max: Vec3,
    /// The skeleton skinned parts bind to, and the file's animations, if it has them.
    pub skeleton: Option<std::sync::Arc<Skeleton>>,
    pub clips: Vec<std::sync::Arc<AnimationClip>>,
    /// Every node of the file as a skeleton, skinned or not: the bones its clips move, for
    /// them to be retargeted to another skeleton. Empty with no nodes.
    pub nodes: std::sync::Arc<Skeleton>,
    /// The file's pictures as its materials use them: the picture's place in the file, whether
    /// it is used as colour (sRGB), and the image made of it, in that order. An image may be
    /// shared with another file that holds the same picture.
    pub images: Vec<(usize, bool, Handle<Image>)>,
}

impl GltfScene {
    /// Loads the default scene. Meshes and images go into the asset stores; the returned parts
    /// refer to them, so spawning many copies shares everything.
    pub fn load(path: impl AsRef<Path>, meshes: &mut Assets<Mesh>, images: &mut Assets<Image>) -> anyhow::Result<Self> {
        Self::build(Self::import(path)?, meshes, images)
    }

    /// Reads and decodes a model file, which is the slow part of loading one, without
    /// touching the asset stores: so it can be done on another thread.
    ///
    /// A `.bvh` file is a motion recording: see [`bvh`](super::bvh). Its clip is named for the
    /// file (`walk` for `moves/walk.bvh`).
    pub fn import(path: impl AsRef<Path>) -> anyhow::Result<Imported> {
        let path = path.as_ref();
        if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("bvh")) {
            let size = std::fs::metadata(path).with_context(|| format!("loading {}", path.display()))?.len();
            anyhow::ensure!(size <= MOST_RECORDING_FILE, "{} is {} MiB, more than a recording may be", path.display(), size >> 20);
            let text = std::fs::read_to_string(path).with_context(|| format!("loading {}", path.display()))?;
            let name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
            let recording = super::bvh::parse(&text, &name).with_context(|| format!("reading the recording {}", path.display()))?;
            return Ok(Imported(Read::Recording(recording)));
        }
        let (document, buffers, images) =
            gltf::import(path).with_context(|| format!("loading {}", path.display()))?;
        Ok(Imported(Read::Gltf(Box::new(GltfRead {
            document,
            buffers,
            images,
            ready: HashMap::new(),
        }))))
    }

}

impl Imported {
    /// The file's nodes as a skeleton and its clips, without making its meshes and images:
    /// what it would play, and on what bones.
    pub fn motion(&self) -> (Skeleton, Vec<AnimationClip>) {
        match &self.0 {
            Read::Gltf(gltf) => (read_nodes(&gltf.document), read_clips(&gltf.document, &gltf.buffers)),
            Read::Recording(recording) => (recording.skeleton.clone(), vec![recording.clip.clone()]),
        }
    }

    /// Makes the file's textures into images now, each passed through `finish`, so that
    /// work on them (compressing them for the graphics card, say) is done where the file
    /// was read and not where the scene is built. Each image is made once for each way the
    /// file's materials use it: as colour, as data, or both.
    pub fn prepare(&mut self, finish: impl Fn(Image) -> Image) {
        let Read::Gltf(gltf) = &mut self.0 else {
            return;
        };
        let GltfRead { document, images, ready, .. } = &mut **gltf;
        let mut uses: Vec<(usize, bool)> = Vec::new();
        for material in document.materials() {
            let pbr = material.pbr_metallic_roughness();
            let colour = pbr.base_color_texture().map(|t| (t.texture().source().index(), true));
            let normal = material.normal_texture().map(|t| (t.texture().source().index(), false));
            let rough = pbr.metallic_roughness_texture().map(|t| (t.texture().source().index(), false));
            uses.extend(colour.into_iter().chain(normal).chain(rough));
        }
        uses.sort_unstable();
        uses.dedup();
        for (index, srgb) in uses {
            if let Some(data) = images.get(index) {
                ready.insert((index, srgb), finish(to_image(data, srgb)));
            }
        }
    }
}

impl GltfScene {
    /// Makes a scene of a file that has been read: its meshes and images go into the asset
    /// stores, as [`load`](Self::load) says.
    pub fn build(imported: Imported, meshes: &mut Assets<Mesh>, images: &mut Assets<Image>) -> anyhow::Result<Self> {
        let (document, buffers, image_data, mut ready) = match imported.0 {
            Read::Gltf(gltf) => {
                let GltfRead { document, buffers, images, ready } = *gltf;
                (document, buffers, images, ready)
            }
            Read::Recording(recording) => return Ok(Self::of_recording(recording, meshes)),
        };

        // An image may be colour in one material and data in another; upload each use once.
        // Files often repeat each other's images (a figure in several poses, say), so images
        // are also shared across files by their content.
        let mut uploaded: HashMap<(usize, bool), Handle<Image>> = HashMap::new();
        let mut image = |index: usize, srgb: bool| -> Handle<Image> {
            *uploaded.entry((index, srgb)).or_insert_with(|| {
                let data = &image_data[index];
                let key = (images.store(), content_hash(&data.pixels, data.width, data.height), srgb);
                let mut shared = SHARED_IMAGES.lock().unwrap_or_else(|e| e.into_inner());
                let shared = shared.get_or_insert_with(HashMap::new);
                // One shared earlier may have been unloaded since.
                if let Some(handle) = shared.get(&key).filter(|handle| images.contains_id(handle.id())) {
                    return *handle;
                }
                let handle = images.add(ready.remove(&(index, srgb)).unwrap_or_else(|| to_image(data, srgb)));
                shared.insert(key, handle);
                handle
            })
        };
        let materials: Vec<Material> = document
            .materials()
            .map(|m| {
                let pbr = m.pbr_metallic_roughness();
                let [r, g, b, a] = pbr.base_color_factor();
                let [er, eg, eb] = m.emissive_factor();
                let strength = m.emissive_strength().unwrap_or(1.0);
                Material {
                    color: Color { r, g, b, a },
                    roughness: pbr.roughness_factor(),
                    metallic: pbr.metallic_factor(),
                    emissive: Color::rgb(er * strength, eg * strength, eb * strength),
                    translucency: 0.0,
                    base_color_texture: pbr.base_color_texture().map(|t| image(t.texture().source().index(), true)),
                    normal_texture: m.normal_texture().map(|t| image(t.texture().source().index(), false)),
                    normal_strength: m.normal_texture().map_or(1.0, |t| t.scale()),
                    metallic_roughness_texture: pbr
                        .metallic_roughness_texture()
                        .map(|t| image(t.texture().source().index(), false)),
                    // Blended glTF materials are cut out instead: close enough for foliage and
                    // hair, and no sorting needed.
                    alpha_cutoff: match m.alpha_mode() {
                        gltf::material::AlphaMode::Opaque => None,
                        gltf::material::AlphaMode::Mask => Some(m.alpha_cutoff().unwrap_or(0.5)),
                        gltf::material::AlphaMode::Blend => Some(0.5),
                    },
                    double_sided: m.double_sided(),
                    ..Default::default()
                }
            })
            .collect();
        let mut used: Vec<(usize, bool, Handle<Image>)> =
            uploaded.into_iter().map(|((index, srgb), handle)| (index, srgb, handle)).collect();
        used.sort_by_key(|(index, srgb, _)| (*index, !*srgb));

        let mut scene = GltfScene {
            images: used,
            parts: Vec::new(),
            min: Vec3::splat(f32::MAX),
            max: Vec3::splat(f32::MIN),
            skeleton: read_skeleton(&document, &buffers).map(std::sync::Arc::new),
            nodes: std::sync::Arc::new(read_nodes(&document)),
            clips: read_clips(&document, &buffers).into_iter().map(std::sync::Arc::new).collect(),
        };
        let root = document
            .default_scene()
            .or_else(|| document.scenes().next())
            .context("the file has no scenes")?;
        let mut stack: Vec<(gltf::Node, Mat4)> = root.nodes().map(|n| (n, Mat4::IDENTITY)).collect();
        let mut visited: std::collections::HashSet<usize> = root.nodes().map(|n| n.index()).collect();
        let mut loaded: HashMap<(usize, usize), Handle<Mesh>> = HashMap::new();
        while let Some((node, parent)) = stack.pop() {
            let transform = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
            if let Some(mesh) = node.mesh() {
                let skinned = node.skin().is_some() && scene.skeleton.is_some();
                for primitive in mesh.primitives() {
                    let key = (mesh.index(), primitive.index());
                    let handle = match loaded.get(&key) {
                        Some(h) => *h,
                        None => {
                            let Some(m) = read_primitive(&primitive, &buffers)? else {
                                continue;
                            };
                            let h = meshes.add(m);
                            loaded.insert(key, h);
                            h
                        }
                    };
                    if let Some(m) = meshes.get(handle) {
                        for v in &m.vertices {
                            let p = transform.transform_point3(Vec3::from(v.position));
                            scene.min = scene.min.min(p);
                            scene.max = scene.max.max(p);
                        }
                    }
                    let material = primitive
                        .material()
                        .index()
                        .map_or_else(Material::default, |i| materials[i]);
                    let material_name = primitive.material().name().unwrap_or_default().to_string();
                    let skin = if skinned { read_weights(&primitive, &buffers).map(std::sync::Arc::new) } else { None };
                    scene.parts.push(GltfPart {
                        name: node.name().or(mesh.name()).unwrap_or_default().to_string(),
                        mesh: handle,
                        material,
                        material_name,
                        // A skinned mesh ignores its node's transform; its joints place it.
                        transform: if skin.is_some() { Mat4::IDENTITY } else { transform },
                        skin,
                    });
                }
            }
            // A node is visited once: a file whose nodes are their own children, or share
            // one, would otherwise be walked for ever.
            stack.extend(
                node.children()
                    .filter(|child| visited.insert(child.index()))
                    .map(|c| (c, transform)),
            );
        }
        Ok(scene)
    }

    /// The scene of a motion recording: its skeleton, with every joint a bone of its figure,
    /// its one clip, and the figure, skinned to the skeleton, as its only part.
    fn of_recording(recording: super::bvh::Recording, meshes: &mut Assets<Mesh>) -> Self {
        let figure = recording.figure();
        let skeleton = std::sync::Arc::new(recording.skeleton);
        let mut scene = GltfScene {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
            skeleton: Some(skeleton.clone()),
            nodes: skeleton,
            clips: vec![std::sync::Arc::new(recording.clip)],
            ..Default::default()
        };
        if let Some((mesh, weights)) = figure {
            let (min, max) = mesh.vertices.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(min, max), v| {
                (min.min(Vec3::from(v.position)), max.max(Vec3::from(v.position)))
            });
            (scene.min, scene.max) = (min, max);
            scene.parts.push(GltfPart {
                name: "figure".to_owned(),
                mesh: meshes.add(mesh),
                // Warm, to stand out from grey ground and walls.
                material: Material { color: Color::rgb(0.86, 0.52, 0.22), roughness: 0.55, ..Default::default() },
                material_name: "figure".to_owned(),
                transform: Mat4::IDENTITY,
                skin: Some(std::sync::Arc::new(weights)),
            });
        }
        scene
    }

    /// Spawns every part as a child of a new entity placed at `transform`, and returns it.
    pub fn spawn(&self, commands: &mut Commands, transform: Transform) -> Entity {
        let root = commands.spawn(transform).id();
        for part in &self.parts {
            let (scale, rotation, translation) = part.transform.to_scale_rotation_translation();
            commands.spawn((
                Transform {
                    translation,
                    rotation,
                    scale,
                },
                Mesh3d(part.mesh),
                part.material,
                Parent(root),
            ));
        }
        root
    }

    /// Spawns a copy that can be animated, and returns its root, which carries an `Animator`
    /// playing the file's clips. Each skinned part gets its own copy of its mesh, which the GPU
    /// poses every frame. `material` picks each part's material.
    pub fn spawn_animated(&self, world: &mut World, transform: Transform, material: impl Fn(&GltfPart) -> Material) -> Entity {
        let root = match &self.skeleton {
            Some(skeleton) => world.spawn((transform, Animator::new(skeleton.clone(), self.clips.clone()))),
            None => world.spawn(transform),
        };
        let palette = world.get::<Animator>(root).map(|a| a.palette.clone());
        for part in &self.parts {
            let m = material(part);
            match (&part.skin, &palette) {
                (Some(weights), Some(palette)) => {
                    let meshes = world.resource_mut::<Assets<Mesh>>();
                    let Some(copy) = meshes.get(part.mesh).cloned() else { continue };
                    let mesh = meshes.add(copy);
                    let skinned = Skinned {
                        source: part.mesh,
                        weights: weights.clone(),
                        palette: palette.clone(),
                    };
                    world.spawn((Transform::IDENTITY, Mesh3d(mesh), m, skinned, Parent(root)));
                }
                _ => {
                    let (scale, rotation, translation) = part.transform.to_scale_rotation_translation();
                    world.spawn((Transform { translation, rotation, scale }, Mesh3d(part.mesh), m, Parent(root)));
                }
            }
        }
        root
    }

    /// Every part with `f` applied to its material, for recolouring or tweaking a model.
    pub fn with_materials(mut self, f: impl Fn(&str, &mut Material)) -> Self {
        for part in &mut self.parts {
            f(&part.name, &mut part.material);
        }
        self
    }

    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }
}

/// Every node of the file as a joint hierarchy, with the first skin's joints.
fn read_skeleton(document: &gltf::Document, buffers: &[gltf::buffer::Data]) -> Option<Skeleton> {
    let skin = document.skins().next()?;
    let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
    let reader = skin.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
    let inverse_bind = match reader.read_inverse_bind_matrices() {
        Some(m) => m.map(|m| Mat4::from_cols_array_2d(&m)).collect(),
        None => vec![Mat4::IDENTITY; joints.len()],
    };
    Some(Skeleton { joints, inverse_bind, ..read_nodes(document) })
}

/// Every node of the file as a hierarchy, with no joints.
fn read_nodes(document: &gltf::Document) -> Skeleton {
    let count = document.nodes().len();
    let mut parents = vec![None; count];
    for node in document.nodes() {
        for child in node.children() {
            parents[child.index()] = Some(node.index());
        }
    }
    let names = document.nodes().map(|n| n.name().unwrap_or_default().to_string()).collect();
    let rest = document
        .nodes()
        .map(|n| {
            let (t, r, s) = n.transform().decomposed();
            (Vec3::from(t), glam::Quat::from_array(r), Vec3::from(s))
        })
        .collect();
    // Parents before children: walk down from the roots.
    let mut order = Vec::with_capacity(count);
    let mut stack: Vec<usize> = (0..count).filter(|&i| parents[i].is_none()).collect();
    let mut visited = vec![false; count];
    while let Some(i) = stack.pop() {
        // Each once, however the file links them (a node its own child, say).
        if std::mem::replace(&mut visited[i], true) {
            continue;
        }
        order.push(i);
        stack.extend(document.nodes().nth(i).into_iter().flat_map(|n| n.children().map(|c| c.index())));
    }
    Skeleton {
        names,
        parents,
        rest,
        order,
        joints: Vec::new(),
        inverse_bind: Vec::new(),
    }
}

fn read_clips(document: &gltf::Document, buffers: &[gltf::buffer::Data]) -> Vec<AnimationClip> {
    use gltf::animation::{util::ReadOutputs, Interpolation};
    document
        .animations()
        .map(|animation| {
            let mut duration: f32 = 0.0;
            let mut channels = Vec::new();
            for channel in animation.channels() {
                let reader = channel.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
                let Some(times) = reader.read_inputs() else { continue };
                let times: Vec<f32> = times.collect();
                let (property, values): (Property, Vec<[f32; 4]>) = match reader.read_outputs() {
                    Some(ReadOutputs::Translations(t)) => (Property::Translation, t.map(|v| [v[0], v[1], v[2], 0.0]).collect()),
                    Some(ReadOutputs::Scales(s)) => (Property::Scale, s.map(|v| [v[0], v[1], v[2], 0.0]).collect()),
                    Some(ReadOutputs::Rotations(r)) => (Property::Rotation, r.into_f32().collect()),
                    _ => continue,
                };
                let interpolation = channel.sampler().interpolation();
                // Cubic splines store (in-tangent, value, out-tangent); keep the values.
                let values = if interpolation == Interpolation::CubicSpline {
                    values.chunks(3).filter_map(|c| c.get(1).copied()).collect()
                } else {
                    values
                };
                if times.is_empty() || values.len() < times.len() {
                    continue;
                }
                duration = duration.max(*times.last().unwrap());
                channels.push(Channel {
                    node: channel.target().node().index(),
                    property,
                    times,
                    values,
                    step: interpolation == Interpolation::Step,
                });
            }
            AnimationClip {
                name: animation.name().unwrap_or_default().to_string(),
                duration,
                channels,
            }
        })
        .collect()
}

fn read_weights(primitive: &gltf::Primitive, buffers: &[gltf::buffer::Data]) -> Option<SkinWeights> {
    let reader = primitive.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
    let joints: Vec<[u16; 4]> = reader.read_joints(0)?.into_u16().collect();
    let weights: Vec<[f32; 4]> = reader.read_weights(0)?.into_f32().collect();
    Some(SkinWeights { joints, weights })
}

fn read_primitive(primitive: &gltf::Primitive, buffers: &[gltf::buffer::Data]) -> anyhow::Result<Option<Mesh>> {
    if primitive.mode() != gltf::mesh::Mode::Triangles {
        return Ok(None);
    }
    let reader = primitive.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
    let Some(positions) = reader.read_positions() else {
        return Ok(None);
    };
    let positions: Vec<Vec3> = positions.map(Vec3::from).collect();
    let indices: Vec<u32> = match reader.read_indices() {
        Some(i) => i.into_u32().collect(),
        None => (0..positions.len() as u32).collect(),
    };
    // A file can say anything: every index must name a vertex, and every attribute have one
    // value for each vertex, or the mesh is refused rather than read past its end.
    if let Some(index) = indices.iter().find(|&&index| index as usize >= positions.len()) {
        anyhow::bail!("a mesh's index {index} is past its {} vertices", positions.len());
    }
    let normals: Vec<Vec3> = match reader.read_normals() {
        Some(n) => n.map(Vec3::from).collect(),
        None => flat_normals(&positions, &indices),
    };
    let uvs: Vec<Vec2> = reader
        .read_tex_coords(0)
        .map(|t| t.into_f32().map(Vec2::from).collect())
        .unwrap_or_else(|| vec![Vec2::ZERO; positions.len()]);
    let colors: Option<Vec<[f32; 4]>> = reader.read_colors(0).map(|c| c.into_rgba_f32().collect());
    let counts = [("normals", normals.len()), ("texture coordinates", uvs.len())]
        .into_iter()
        .chain(colors.as_ref().map(|colors| ("colours", colors.len())));
    for (what, count) in counts {
        if count != positions.len() {
            anyhow::bail!("a mesh has {count} {what} for its {} vertices", positions.len());
        }
    }
    let vertices = positions
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut v = Vertex::new(*p, normals[i], uvs[i]);
            if let Some(c) = &colors {
                v.color = [c[i][0], c[i][1], c[i][2]];
            }
            v
        })
        .collect();
    Ok(Some(Mesh { vertices, indices }))
}

/// Per-vertex normals averaged from the faces, for files that leave them out.
fn flat_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for t in indices.as_chunks::<3>().0 {
        if t.iter().any(|&i| i as usize >= positions.len()) {
            continue;
        }
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| positions[i as usize]);
        let n = (b - a).cross(c - a);
        for i in t {
            normals[*i as usize] += n;
        }
    }
    normals.iter().map(|n| n.normalize_or(Vec3::Y)).collect()
}

fn to_image(data: &gltf::image::Data, srgb: bool) -> Image {
    use gltf::image::Format;
    let pixels = data.width as usize * data.height as usize;
    let rgba: Vec<u8> = match data.format {
        Format::R8G8B8A8 => data.pixels.clone(),
        Format::R8G8B8 => data.pixels.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        Format::R8G8 => data.pixels.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[1], 0, 255]).collect(),
        Format::R8 => data.pixels.iter().flat_map(|p| [*p, *p, *p, 255]).collect(),
        Format::R16G16B16A16 => data.pixels.as_chunks::<8>().0.iter().flat_map(|p| [p[1], p[3], p[5], p[7]]).collect(),
        Format::R16G16B16 => data.pixels.as_chunks::<6>().0.iter().flat_map(|p| [p[1], p[3], p[5], 255]).collect(),
        other => {
            log::warn!("unsupported glTF image format {other:?}; using white");
            vec![255; pixels * 4]
        }
    };
    Image::from_rgba(data.width, data.height, rgba, srgb)
}

/// Images loaded from any glTF file, by the store they went into and their content, so
/// identical ones are uploaded once.
type SharedImages = HashMap<(u64, u64, bool), Handle<Image>>;
static SHARED_IMAGES: std::sync::Mutex<Option<SharedImages>> = std::sync::Mutex::new(None);

fn content_hash(pixels: &[u8], width: u32, height: u32) -> u64 {
    // FNV-style over whole words: quick enough to read every byte of a big texture.
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ ((width as u64) << 32 | height as u64);
    let (words, tail) = pixels.as_chunks::<8>();
    for w in words {
        h = (h ^ u64::from_le_bytes(*w)).wrapping_mul(0x0100_0000_01b3);
    }
    for b in tail {
        h = (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model file of a triangle, written out with whatever the test makes of its parts: the
    /// buffer's bytes, the accessors and the nodes.
    fn file(name: &str, bytes: &[u8], accessors: &str, attributes: &str, indices: &str, nodes: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("mira-gltf-{name}-{}.gltf", std::process::id()));
        let text = format!(
            r#"{{"asset": {{"version": "2.0"}},
              "buffers": [{{"byteLength": {len}, "uri": "data:application/octet-stream;base64,{data}"}}],
              "bufferViews": [{{"buffer": 0, "byteOffset": 0, "byteLength": {len}}}],
              "accessors": [{accessors}],
              "meshes": [{{"primitives": [{{"attributes": {{{attributes}}}{indices}}}]}}],
              "nodes": [{nodes}],
              "scenes": [{{"nodes": [0]}}], "scene": 0}}"#,
            len = bytes.len(),
            data = crate::mcp::base64(bytes),
        );
        std::fs::write(&path, text).unwrap();
        path
    }

    fn positions(count: usize) -> String {
        format!(r#"{{"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": {count}, "type": "VEC3", "min": [0, 0, 0], "max": [0, 0, 0]}}"#)
    }

    fn load(path: &std::path::Path) -> anyhow::Result<GltfScene> {
        let result = GltfScene::load(path, &mut Assets::default(), &mut Assets::default());
        let _ = std::fs::remove_file(path);
        result
    }

    #[test]
    fn normals_fewer_than_the_vertices_are_refused_not_a_panic() {
        let normals = r#"{"bufferView": 0, "byteOffset": 36, "componentType": 5126, "count": 1, "type": "VEC3"}"#;
        let path = file(
            "normals",
            &[0; 48],
            &format!("{}, {normals}", positions(3)),
            r#""POSITION": 0, "NORMAL": 1"#,
            "",
            r#"{"mesh": 0}"#,
        );
        let error = load(&path).expect_err("refused");
        assert!(format!("{error:#}").contains("normals"), "{error:#}");
    }

    #[test]
    fn indices_past_the_vertices_are_refused_not_a_panic() {
        // Three positions (36 bytes of zeros), then indices 0, 1, 7.
        let mut bytes = vec![0u8; 36];
        bytes.extend([0, 0, 1, 0, 7, 0]);
        let indices = r#"{"bufferView": 0, "byteOffset": 36, "componentType": 5123, "count": 3, "type": "SCALAR"}"#;
        let path = file(
            "indices",
            &bytes,
            &format!("{}, {indices}", positions(3)),
            r#""POSITION": 0"#,
            r#", "indices": 1"#,
            r#"{"mesh": 0}"#,
        );
        let error = load(&path).expect_err("refused");
        assert!(format!("{error:#}").contains("index 7"), "{error:#}");
        // And the normals made for a file without them skip what is out of range.
        assert_eq!(flat_normals(&[Vec3::ZERO; 3], &[0, 1, 7]).len(), 3);
    }

    #[test]
    fn nodes_that_are_their_own_children_are_walked_once() {
        let started = std::time::Instant::now();
        let path = file(
            "cycle",
            &[0; 36],
            &positions(3),
            r#""POSITION": 0"#,
            "",
            r#"{"mesh": 0, "children": [0, 1]}, {"children": [0, 1, 1]}"#,
        );
        // Either refused by the reader or loaded with each part once; never walked for ever.
        if let Ok(scene) = load(&path) {
            assert_eq!(scene.parts.len(), 1);
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }
}
