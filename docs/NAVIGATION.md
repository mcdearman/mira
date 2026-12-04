# Finding the way

## Somewhere to walk

A `NavGrid` is a level as somewhere to walk: square cells laid over the ground, each with
the height of the ground there, or nothing where there is no standing. Insert one as a
resource.

From a level made of colliders, once physics has them:

```rust
let grid = NavGrid::from_physics(&physics, Vec3::new(-40.0, -2.0, -40.0), Vec3::new(40.0, 10.0, 40.0), 0.5, Walker::default());
commands.insert_resource(grid);
```

A ray is sent down the middle of each cell. There is standing where it meets ground no
steeper than the walker stands on (`Walker::slope`), with the walker's `height` clear above
it. Things that move are not ground and are not in the way.

From a world of blocks, a cell to a block:

```rust
let grid = NavGrid::from_voxels(&world, &registry, IVec3::new(-64, 0, -64), IVec3::new(64, 80, 64), 2);
```

In each column the ground is the highest block with two blocks of air above it.

Or by hand: `NavGrid::flat(origin, cell, across, along, height)` and `grid.set(cell, None)`
where a wall is.

## The way

```rust
if let Some(way) = grid.path(from, to) {
    // points to walk through in turn, ending at `to`
}
```

It goes round what is in the way, never up or down a step taller than `Walker::step`
between one cell and the next, never across a corner, and is the shortest there is over the
cells, with the corners that need not be turned left out. `None` where there is no way or
either place is off the grid. A goal with no standing, inside a wall, is taken to mean the
nearest standing to it.

## Walking it

```rust
commands.spawn((Transform::from_xyz(2.0, 0.0, 2.0), Mesh3d(body), Navigator::new(3.5)));

fn chase(player: Query<&Transform, With<Player>>, mut hunters: Query<&mut Navigator>) { /* … */
    hunter.go_to(player_at);
}
```

A `Navigator` finds the way when its goal changes and walks its entity along it at its
`speed`, turning to face the way it goes. An entity with a `CharacterController` is steered,
so it is stopped by walls and carried by the ground as a player is; any other is moved
itself and kept on the grid's ground. `arrived` says when it is there, `stuck` when there is
no way, and `way()` gives the points still ahead.

## Keeping out of each other's way

Navigators keep out of each other's way, as a crowd does. Each is a circle on the ground,
`radius` metres (0.3 unless set), and each frame:

- one about to meet another within a second steers aside, away from the side the other is on
  (to its right of one dead ahead, as people passing in a corridor do, so two meeting both
  do), by as much as they would have touched;
- one already against another is pushed apart from it (from one standing, only aside, so it
  slides round rather than stops behind);
- one standing (with nowhere to go, or there) is gone round, and is not moved itself;
- one making for where another stands already has arrived beside it, so two sent to one
  place both get there rather than jostling for it for ever;
- one held up (making little headway) for a second and a half keeps out of the way less and
  less, and after as long again squeezes through as a walker alone would, until it is free:
  so a crowd jammed together at a crossing still gets through.

A walker is never faster than its `speed`, whichever way it is steered, and never steered off
the grid's ground; along its way it goes as a walker alone does, so a way that cuts a corner,
or a grid made again under it, doesn't stop it. `avoids = false` walks it straight along its way, through the others, as
before; a radius that is no number is none, and none is wider than 10 metres. Others are
found by squares of the ground (at most 4 metres wide, a walker looking over as many as its
speed needs, up to 8 either way), so a crowd of hundreds costs little more than its neighbours.

## What it is and is not

- One height to a cell: ground, slopes, stairs and floors seen from above. Not a bridge and
  the road under it at once, and nothing is walked under: a beam's top is the ground there.
- Made when asked for. A level that changes makes it again, or sets the cells that changed.
- Walkers keep out of each other's way by steering, not by planning: in a narrow corridor
  two can still meet head on and have to sidle past.
- Behaviour trees, to decide where to go, are not here yet.