# Rooms bigger than what they stand in

Three things that go together: a doorway into a room that is larger than what it stands in,
clear glass, and light in a room where there is no hardware ray tracing. The demo game
[Parallax](PARALLAX.md) is made of them.

## A passage

```rust
app.insert_resource(Passage { sill, outward: Vec3::Z, width: 1.75, height: 2.2, ..Default::default() });
commands.spawn((Transform::IDENTITY, Mesh3d(hall), material, Within::Room));
```

The room and the outside lie in the same coordinates. Each entity is `Within::Outside` (as is
whatever doesn't say), `Within::Room`, or `Within::Both` for what stands in the doorway. At
each pixel the straight line from the eye to a surface either goes through the opening or
does not, and that says whether it is seen. So there is one view and one depth buffer, the
parallax is right from anywhere, and stepping through is not a cut: only the traveller's side
changes. `Passage::follow` works that out from where something was and where it is; the game
sets `Passage::eye` with it for the camera.

Light asks the same: the sun falls in at the opening and nowhere else, lamps in the room show
on the ground before the door, and each shadow map holds only what is in its light's space.
What the eye can see nothing of is left out of the frame.

`leaf` is how far a glass door stands open, in radians. From outside, whatever is behind the
leaf is the outside: shut, it hides the room and shows the scenery. From within, one looks out
through it.

The room may have a window besides: a `Porthole` in the passage's `window`, a ball that the
room's wall cuts through, of which the part beyond the wall is glass. From the room, and from
within the ball, the outside is seen through it whichever way one looks, from where it is; the
sun and the sky light the room by it. From outside there is no window. Give the glass itself a
`Glass`, and let the room's own shapes hide the edges.

There is one passage at a time, and it is not for scenes with ray tracing: those rays know one
space. Set `RayTracingSettings { enabled: false, .. }` with it.

## Glass

`Glass` in place of a mesh and a material makes a clear pane: it bends what is seen through it
by its `thickness`, is tinted by its depth, reflects the sky at a slant, and shows `dust` where
the sun catches it. Panes are drawn over the finished scene, farthest first, and are not in the
depth buffer: haze and light shafts go by what is behind them. They need
`Multisampling(false)`: with it on, which is how a game begins, glass is not drawn, and the log
says so.

## Light in a room

`RoomBake` takes a room's meshes, its lamps and a grid of probes, follows the light through
several bounces on the processor's cores, and gives a `RoomLight` to insert as a resource. It
is asked for once, and may be made on another thread (the demo's hall, 34 m across, takes a
few seconds). It also paints a picture of the room for its polished things to reflect.

## Tracing the screen

`ScreenTracing::all()` asks for shading where surfaces meet, a bounce of colour, fine contact
shadows and reflections, from what the last frame drew. It needs `PostProcess::taa`, and is for
cards without ray tracing. It knows nothing of what is not on the screen: a reflection falls
back on the sky, or on the room's own picture.

## A sky of one's own

`Environment::painted` makes the sky, its light and its reflections from pixels a game works
out. A pixel's alpha is how clear the sky is there, so a cloud can stand before the sun, and
`sun_radius` lets the sun be as large as a story needs.
