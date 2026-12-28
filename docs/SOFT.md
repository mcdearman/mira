# What bends, stretches and squashes

Ropes, cloth and soft bodies are made of points held together by constraints, stepped by
small-step XPBD (Macklin et al. 2019) in `mira::physics::soft`. Each is a feature of its own
(see [FEATURES.md](FEATURES.md)); this page is for writing a new one.

A `Soft` holds points (`add_point`, with a mass; 0 for one that doesn't move) and what holds
them:

| Constraint | What it does | Made with |
|---|---|---|
| `Distance` | two points kept a length apart (`slack`: only pulls, as a rope does) | `link` |
| `Bend` | the points either side of a shared edge kept apart: a sheet's stiffness | `add_faces` |
| `Tet` | four points keep their volume: what is solid all through | `add_tet` |
| `Pressure` | a closed surface keeps what it holds | `add_pressure` |
| `Pin` | a point held to the world, or to a spot on an entity that it pulls in turn | `pins.push` |

Compliance is the inverse of stiffness, metres per newton: 0 as stiff as can be, 1e-6 like
leather, 1e-3 like a rubber band. `SoftSettings` has the substeps (more is stiffer), damping,
friction, `drag` (how a point is carried by the air) and `lift` (how the air pushes on faces,
about 1 for cloth).

Each step, in a system after the rigid step (`.after(mira::physics::STEP)`):

```rust
let bodies = soft::gather_bodies(&bodies_query);
let around = Surroundings { gravity, colliders: physics.colliders(), bodies: &bodies, air: &air, time };
let pushes = soft.step(dt, &around);
soft::apply_pushes(&pushes, &mut rigid_bodies);
```

Points collide with every collider (land and meshes too) with friction, and push back on
dynamic bodies they press or hang from. `draw_into` writes the faces into a mesh with smoothed
normals. `sheet` makes a grid of points and faces, for cloth.
