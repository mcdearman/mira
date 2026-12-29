# Parity with Unreal, for games and for film

Mira's goal widened in December 2026: not only an engine in the class of Unreal for games,
but one good enough to make films in, with pictures that pass for photographs. The first
film to make with it is Chris's own: Julius Caesar's life, told as a third-person story with
cutscenes and as a real-time strategy game of his campaigns, as near to real as it can be made.

This page is the plan for that. It adds phases 11 to 18 to the [roadmap](ROADMAP.md), and asks
more of some phases already there (3, 4, 6, 7, 8 and 9). The same rules hold as in the roadmap:
phases are sized, not dated (**S** days, **M** weeks, **L** months, **XL** many months, for one
person working with agents); each has an exit test that must pass before it is done; and
everything still runs on Metal, with hardware ray tracing an optional upgrade.

A film's frame and a game's frame are drawn by the same engine. What differs is the budget: a
game has 16 milliseconds, a film can take minutes. So the film path is not a second renderer.
It is the same scene, the same materials and the same lights, drawn with more samples, by a
path tracer where the time allows, and written to files a film's colour pipeline reads.

## Where Mira stands against Unreal (December 2026)

What is in the repository today, read from the code and the docs, against what Unreal offers.

| Unreal | Mira today | Where it lands |
|---|---|---|
| **Games** | | |
| Nanite virtualized geometry | LODs, culling on the card, indirect draws | Phase 7 |
| Lumen dynamic global illumination | Light probes baked once; traced AO and reflections on Vulkan only | Phase 6 |
| Virtual shadow maps | Cascaded sun shadows; 16 maps for local lights; traced sun shadows (Vulkan) | Phases 7, 13 |
| Deferred shading, Substrate materials | Forward HDR PBR, surface shaders as modules | Phases 3, 13 |
| Niagara effects | Lit particles moved on the processor | Phases 3, 16 |
| Chaos physics, destruction, cloth | Own rigid-body solver, joints, character controller, water and particle fluids; no ragdolls, cloth or fracture | Phases 4, 8, 15, 16 |
| Animation: Control Rig, IK Rig, motion matching | Animation graph, 1D and 2D blends, layers, root motion, two-bone IK, retargeting by a bone map, procedural gait | Phases 15, 18 |
| Mass entities and crowds | A fast, threaded ECS | Phase 18 |
| World Partition, large coordinates | Voxel streaming only | Phase 8 |
| Blueprints | Idyll scripts with hot reload; a Script panel of boxes and typed wires with renames; no full node editor | Roadmap, next steps |
| Networking | None | Phase 9 (plus lockstep, Phase 18) |
| Editor | The Neo app: entities, inspector, assets, undo, play in editor, an agent panel | Phase 5 |
| **Film** | | |
| Path Tracer | None | Phase 14 |
| Cine Camera (sensor, lens, f-stop, shutter) | Field of view only | Phase 11 |
| Depth of field, motion blur | None (motion vectors exist, for TAA) | Phase 11 |
| ACES and OpenColorIO | AgX tone mapping, grading controls, film grain | Phase 11 |
| Movie Render Queue, EXR, render passes | Screenshots (PNG) | Phase 11 |
| Sequencer | None (the signal graph and rewind exist) | Phase 12 |
| Photoreal skin, eyes, area lights, atmosphere | One-number subsurface as wrapped light; light shafts; a clear sky from the sun | Phase 13 |
| MetaHuman (face rigs, blend shapes, groom) | No blend shapes, no hair strands | Phase 15 |
| Live Link, Take Recorder, timecode | BVH motion-capture import and recording, over MCP (`mira_import_animation`, `mira_record_animation`); takes of directed actors recorded frame by frame ([FILM.md](FILM.md)) | Phase 17 |
| Virtual camera, LED volumes | Builds for Android and iOS exist | Phase 17 |
| USD, Alembic, OpenVDB | glTF and BVH | Phases 15, 16, 17 |
| (no Unreal equivalent) | Actors played by agents and directed in words: marks, beats, notes and takes in Mira Live ([FILM.md](FILM.md)) | Directing actors, below |

What Mira has that Unreal does not, and that the plan leans on: agents drive the engine from
outside and inside (MCP), games are Idyll scripts rebuilt while they run, every value is
reflected data, voxel worlds are first-class, and actors are agents that a director talks to
(see [FILM.md](FILM.md)).

## Phase 11: Camera and colour (L)

Everything a frame needs to be graded and cut with film from a real camera. First because any
film work, and judging any later phase, needs it.

- [ ] A physical camera: focal length and sensor size (the field of view follows from them),
      aperture as an f-stop, shutter angle, ISO; exposure in EV100, set or measured
- [ ] Lights in physical units throughout: the sun in lux, lamps in lumens or candela, the
      sky in its own luminance, so a scene exposed for daylight looks like daylight
- [ ] Exposure measured from the picture (a histogram, eased over time), beside fixed exposure
- [ ] Depth of field from the lens: circle of confusion from focal length, f-stop and focus
      distance; bokeh shaped by the aperture's blades; focus pulled to a distance or kept on
      an entity
- [ ] Motion blur from the shutter: per pixel from the motion vectors in real time, from
      sub-frames when rendering a shot
- [ ] Lens: distortion, chromatic aberration, glare by convolution, anamorphic squeeze
- [ ] Colour managed end to end: a scene-referred linear working space (ACEScg as an
      option), OpenColorIO configurations, ACES and AgX output transforms, `.cube` looks, and
      HDR output to displays that take it
- [ ] A shot rendered offline: frame by frame at a fixed time step, unhurried by the clock;
      spatial and temporal sub-samples; warm-up frames so TAA, particles and simulation have
      settled; tiles for resolutions above the card's limit
- [ ] Output a film's tools read: OpenEXR (half and float, multi-layer), PNG sequences, and
      ProRes or H.265 through ffmpeg; the sound mixed down beside it
- [ ] Render passes for compositing: beauty, depth, normals, motion, albedo, light by light,
      object and material IDs, Cryptomatte
- [ ] Rendering with no window, on a cloud GPU, and `mira_render_shot` over MCP, so an agent
      can render a shot and look at it

**Exit test:** a ten-second shot of the Paris square, with focus pulled from a cart to the
church and a wagon passing with motion blur, rendered at 4K to ACEScg EXR, opens correctly in
DaVinci Resolve; played in the game, the same shot looks the same apart from noise.

## Phase 12: Sequencer (L)

A timeline that says what happens when: the cutscenes of the Caesar game and the shots of a film
are the same thing.

- [ ] A sequence as data (reflected, saved in scenes, edited by agents and scripts): tracks
      for transforms, for any reflected value as keyed curves, for animation clips blended
      together, for camera cuts, for sound, for signals, for entities appearing and leaving,
      and sequences inside sequences
- [ ] Shots and takes; a master sequence of shots; frame rates including 23.976 and 24;
      timecode
- [ ] Evaluation that is the same every time: frame N gives the same pose, the same camera
      and the same simulation state whether played, scrubbed or rendered
- [ ] Played in the game as a cutscene: skipped, blended in and out of the game's camera,
      and handing control back where it left off
- [ ] A Sequencer panel in the engine app: tracks, a curve editor, keys set from the inspector
      at the current time, piloting a camera from the viewport
- [ ] Camera rigs: rails, cranes, a handheld shake from recorded motion, look-at and
      focus-tracking
- [ ] Gameplay recorded into a sequence, building on `MotionRecording`
- [ ] Sequences built and changed over MCP and from Idyll, so an agent can block out a scene
- [ ] A directed take (`mira::actor::Takes`) placed in a sequence as a shot, so a rehearsal
      becomes footage without being played again

**Exit test:** a sixty-second cutscene of five shots, with dialogue and a character moved by
motion capture, plays in the game between two stretches of play, and renders through Phase 11
frame for frame the same.

## Phase 13: Light and surfaces to reference (XL)

The raster renderer brought up to photographs, checked against the path tracer of Phase 14.
Needs the visibility buffer or deferred shading from Phase 3.

- [ ] A layered material: base, specular with a tint at grazing angles, clear coat, sheen,
      anisotropy, thin film, transmission; energy kept across bounces of the microfacets;
      specular occlusion
- [ ] Subsurface scattering by diffusion profiles in screen space, replacing the wrapped
      light of today's `subsurface`; skin, marble, wax, leaves
- [ ] Area lights (rectangles, discs, tubes) by linearly transformed cosines; IES profiles;
      light functions; meshes that light what is near them
- [ ] Soft shadows whose softness follows a light's size; contact shadows for every light
- [ ] A physical sky and atmosphere with aerial perspective; volumetric clouds; volumetric fog
      lit by every light, grown from today's light shafts
- [ ] Transparency: order-independent, refraction, rough glass
- [ ] The material editor from Phase 5 as a graph (textures are one already: the Textures
      panel); scanned texture sets and UDIMs
- [ ] Calibration scenes kept in the tests: a colour chart, grey and chrome balls, a white
      furnace; each compared, pixel by pixel, with the path tracer (`frame_diff`)

**Exit test:** a look-development scene (colour chart, skin, wool, bronze, marble, glass)
under a captured HDR sky matches the path tracer within a set error, on Metal and on Vulkan.

## Phase 14: Path tracer (XL)

Ground truth for the raster renderer, and the final picture for a film.

- [ ] A bounding-volume hierarchy traced in compute, so it runs on every card including
      Metal; hardware ray queries as the faster tier on Vulkan, and on Metal where they work
      (wgpu 30, which mira is on, lists Metal ray queries; not yet tried with mira)
- [ ] Paths with multiple importance sampling, next-event estimation and many-light sampling
      (a light tree, or ReSTIR), shading with the same material code as the raster renderer
- [ ] Alpha-tested geometry such as leaves in the traced scene (left out today)
- [ ] Volumes (fog, smoke, OpenVDB), subsurface by random walk, and the hair model of Phase 15
- [ ] Denoising: Open Image Denoise for final frames, a temporal denoiser for the viewport
- [ ] A progressive viewport in the engine app; final frames through Phase 11's shot render

**Exit test:** the Phase 11 shot, path-traced at 4K and denoised, takes minutes a frame on one
cloud GPU, and Phase 13's look-development scene matches it.

## Phase 6 and 7, asked for more

The roadmap's answers to Lumen (Phase 6) and Nanite (Phase 7) stand as written. For film,
two things are added:

- [ ] Phase 6: indirect light that holds still under a slow camera (no crawling), and specular
      bounces in traced reflections and translucency
- [ ] Phase 7: photogrammetry-scale assets imported as they come (tens of millions of
      triangles, 8K textures), and virtual shadow maps fine enough for a close-up

## Directing actors, grown (L)

The rehearsal in [FILM.md](FILM.md) (December 2026) directs actors played by agents: a note in
words becomes a beat (where to go, how fast, what to look at, what to say), the engine performs
it every frame, and a take records every frame so it plays back exactly. This is the part of
film mode that Unreal has no answer to. Growing it to a film set:

- [ ] A take rendered at film quality from its recorded frames, through Phase 11, and placed
      in a sequence as a shot (Phase 12)
- [ ] Voices: lines spoken, not only shown as words, with the voice chosen per character
      (a paid voice service only on Chris's word, since it costs money)
- [ ] Faces that say the lines: blend shapes and lip sync from Phase 15, driven by the voice
- [ ] Bodies beyond walking: gestures, sitting, handling props, and motion matching over a
      library of recorded motion, so a beat can ask for more than the models' own clips
- [ ] The light following the actors: Phase 6's dynamic light first, since a performance is
      lit, and Phase 7's geometry after
- [ ] Each actor's agent limited to its own actor by the engine, not only by what it is told
- [ ] How long a real agent takes to answer a note measured, and kept low enough to direct by
- [ ] More actors and a crowd of extras, the extras played by rules rather than agents, for
      the Senate and the camp

**Exit test:** a director gives notes to three actors in the Senate set; a take is recorded,
played back, and rendered as a shot with voices and moving faces.

## Phase 15: Digital humans (XL)

The largest phase. A close-up of a face is where photorealism is won or lost, and the Caesar
story is told in faces.

- [ ] Blend shapes from glTF, mixed on the card, with normals
- [ ] A face rig: the 52 ARKit shapes as the base, then a fuller FACS set, corrective shapes,
      and wrinkle maps that follow the expression
- [ ] Skin from Phase 13 with two specular lobes, pore-level detail and cavity; eyes with a
      refracting cornea, iris depth, a wet tear line and caustics; teeth and the mouth's
      shadow
- [ ] Hair and fur as strands: grooms imported from Alembic curves, a hair shading model,
      deep shadows, strands thinned to cards at a distance, and simulated
- [ ] Bodies: dual-quaternion skinning, corrective shapes by pose, flesh that moves
- [ ] Cloth simulated (XPBD) against skinned bodies, for togas, cloaks and standards; cached to
      Alembic for film so a take is repeatable
- [ ] Full-body IK, a control rig as data, eyes and head that look, hands and feet that touch
- [ ] Lip sync from recorded speech
- [ ] A way to make people: base meshes that share a topology, and a face and body that can be
      shaped from them or from scans (licences to be checked before any library is used)

**Exit test:** a close-up of a Roman senator speaking, his face driven by a phone's face
capture, holds up at 4K under the path tracer beside a filmed reference.

## Phase 16: Effects and simulation (L)

- [ ] Particles moved on the card (Phase 3), ribbons, meshes as particles, collisions with the
      depth buffer
- [ ] Fire and smoke as volumes: OpenVDB imported and drawn, and a small grid simulation for
      the game
- [ ] Fracture and collapse (Phase 8), ragdolls (Phase 4), horses and chariots as rigs with
      their own physics
- [ ] Rivers and an ocean; today's `WaterSurface` and `ParticleFluid` grown to scale
- [ ] Every simulation recordable and played back the same, so a take can be rendered again

**Exit test:** a siege tower burns and falls at Alesia, rendered for film.

## Phase 17: Capture and virtual production (L)

- [ ] Live capture streamed into a running game or the engine app: body suits, cameras and
      phone face capture (ARKit), over common protocols (OSC, VRPN and the vendors' own)
- [ ] A take recorder: live capture and any reflected value recorded into sequence tracks
      against timecode, building on `mira_record_animation`
- [ ] Timecode and genlock (SMPTE LTC); sound kept in sync
- [ ] A virtual camera: a phone running Mira (the Android and iOS builds exist) tracked by ARKit
      or ARCore, with the viewport streamed to it
- [ ] Exchange with other tools: USD stages in and out, Alembic, FBX in, and cuts out as EDL or
      OpenTimelineIO
- [ ] Later and only if the work calls for it: LED-wall rendering across machines, with an inner
      frustum for the camera

**Exit test:** an actor in a suit and a face-capture rig performs; the take drives the Caesar rig
live in the engine app, lands in a sequence with timecode, and renders.

## Phase 18: Armies at scale (XL)

The real-time strategy half of the Caesar game.

- [ ] Crowds: ten thousand or more animated soldiers, skinned in instances, with animation
      shared or baked into textures far away, and impostors at the horizon
- [ ] Strategy controls: selection, orders, formations (the legion's lines and cohorts), flow
      fields over Phase 4's navigation, fog of war
- [ ] Battle simulation through the ECS, deterministic so that lockstep multiplayer and replays
      work (alongside Phase 9's rollback)
- [ ] The same world played from above and as one person, with Phase 12 moving the camera
      between them
- [ ] Phase 8's world at the scale of Gaul: terrain, foliage, weather, time of day
- [ ] Battle sound: reverb by place, sound blocked by walls and hills, crowds of voices

**Exit test:** Alesia: twenty thousand soldiers fight at 60 fps on a desktop card, and a
recorded skirmish renders again as a film shot.

## Order

Phase 11 starts now: it is the smallest and every film test needs it, and the directed takes
of [FILM.md](FILM.md) are waiting to be rendered by it. Phase 12 follows it. Directing actors
grows alongside, each step as the phase it needs lands (rendering after 11, shots after 12,
faces after 15).
Phase 3's visibility buffer leads into Phase 13, and Phase 14's first tracer (static scenes,
plain materials) runs alongside 13 as its ground truth. Phase 15 needs 13 and 14; Phase 17
runs alongside 15. Phase 16 waits for particles on the card (Phase 3). Phase 18 needs
Phases 4, 8 and 9.

Three pieces of the Caesar project mark the way:

1. **The Rubicon** (after 11 and 12): a thirty-second cinematic in the raster renderer, cut
   from shots in a sequence.
2. **The Senate** (after 13, 14 and 15): a digital human in close-up, path-traced.
3. **Alesia** (after 16 and 18): the battle, played and filmed.

## What this plan could not check

- Whether CI passes on main today, and how fast frames are on any card; no GPU was used to
  write this plan.
- Whether wgpu 30's Metal ray queries work on Chris's Mac; until they are seen to, the compute
  tracer carries Metal.
- Which licences allow a library of human base meshes or scanned assets to be used.
- What capture hardware Chris has, which decides the first protocols in Phase 17.
