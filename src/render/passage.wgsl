// The doorway between two spaces that lie in the same place: see passage.rs. A module of its
// own, `mira::passage`, since the pass that draws how things moved asks it too.

struct Passage {
    // xyz: the middle of the sill, w: 1 where there is a passage
    sill: vec4<f32>,
    // xyz: out of the room, w: 1 when the eye is in the room
    outward: vec4<f32>,
    // x: half the opening's width, y: its height, z: how much higher its middle is, w: how
    // brightly the room's lamps burn
    size: vec4<f32>,
    // xyz: the foot of the leaf's hinge, w: how wide the leaf is
    hinge: vec4<f32>,
    // xyz: the way the leaf stretches from its hinge, w: how much daylight comes in
    leaf: vec4<f32>,
    // rgb: how bright the room is, seen from outside
    glow: vec4<f32>,
};

fn passage_before(p: Passage, at: vec3<f32>) -> f32 {
    return dot(at - p.sill.xyz, p.outward.xyz);
}

// Whether the straight line between two points passes through the opening.
fn passage_crosses(p: Passage, a: vec3<f32>, b: vec3<f32>) -> bool {
    let da = passage_before(p, a);
    let db = passage_before(p, b);
    if (da > 0.0) == (db > 0.0) {
        return false;
    }
    let at = a + (b - a) * (da / (da - db)) - p.sill.xyz;
    let across = dot(at, cross(p.outward.xyz, vec3<f32>(0.0, 1.0, 0.0)));
    if abs(across) > p.size.x || at.y < -0.02 {
        return false;
    }
    let along = across / p.size.x;
    return at.y < p.size.y + p.size.z * sqrt(max(1.0 - along * along, 0.0));
}

// Whether the line from a point outside to one behind the opening meets the leaf first.
fn passage_behind_leaf(p: Passage, outside: vec3<f32>, inside: vec3<f32>) -> bool {
    let facing = cross(p.leaf.xyz, vec3<f32>(0.0, 1.0, 0.0));
    let da = dot(outside - p.hinge.xyz, facing);
    let db = dot(inside - p.hinge.xyz, facing);
    if (da > 0.0) == (db > 0.0) {
        return false;
    }
    let at = outside + (inside - outside) * (da / (da - db));
    let place = at - p.hinge.xyz;
    let along = dot(place, p.leaf.xyz);
    return passage_before(p, at) > -1e-3 && along >= 0.0 && along <= p.hinge.w && place.y >= -0.02 && place.y < p.size.y + p.size.z;
}

// Which space a surface is in, 0 the outside and 1 the room, from what its entity says: 2 is
// standing in the doorway, where it goes by the side of the plane.
fn passage_space(p: Passage, within: f32, at: vec3<f32>) -> f32 {
    if within > 1.5 {
        return select(0.0, 1.0, passage_before(p, at) <= 0.0);
    }
    return within;
}

// Whether the eye sees a point that is in the given space.
fn passage_sees(p: Passage, eye: vec3<f32>, at: vec3<f32>, space: f32) -> bool {
    var through = passage_crosses(p, eye, at);
    if through {
        if p.outward.w > 0.5 {
            through = passage_before(p, eye) <= 0.0;
        } else {
            through = passage_before(p, eye) > 0.0 && !passage_behind_leaf(p, eye, at);
        }
    }
    return (space == p.outward.w) != through;
}
