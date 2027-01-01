//! These tests compile real plugins with the system C compiler and load them, because the
//! thing under test is the boundary itself.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use glam::Vec3;

use super::library_file_name;
use crate::{
    app::App,
    ecs::{Entity, World},
    time::TimePlugin,
    transform::{Transform, TransformPlugin},
};

const PRELUDE: &str = r#"
#include "mira.h"
static const MiraApi *api;
MIRA_EXPORT uint32_t mira_plugin_abi_version(void) { return ABI; }
"#;

/// Counts frames on every entity with a transform and moves it `STEP` along X each frame.
/// Writes the number of times the plugin has been loaded into Z.
const COUNTER: &str = r#"
typedef struct { int32_t frames; } Counter;
static MiraComponent transform_c, counter_c;
static int32_t *loads;

static void boot(MiraSystem *s, void *user) {
    Counter c = {100};
    api->insert(s, api->spawn(s), counter_c, &c);
}

static void adopt(MiraSystem *s, void *user) {
    MiraEntity e;
    while (api->query_next(s, &e, NULL)) {
        Counter c = {0};
        api->insert(s, e, counter_c, &c);
    }
}

static void step(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[2];
    while (api->query_next(s, &e, found)) {
        MiraTransform *t = found[0];
        Counter *c = found[1];
#ifdef LIMIT
        if (t->translation[0] >= LIMIT) {
            api->system_fail(s, MIRA_STR("ran off the edge"), MIRA_STR("counter.c: step"));
            api->spawn(s); /* dropped with the rest of this run */
            return;
        }
#endif
        t->translation[0] += STEP;
        t->translation[2] = (float)*loads;
        c->frames += 1;
    }
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    size_t size = 0, align = 0;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), &size, &align);
    if (!transform_c || size != sizeof(MiraTransform) || align != _Alignof(MiraTransform))
        return -2;
    counter_c = api->component_register(app, MIRA_STR("test.Counter"), sizeof(Counter),
                                        _Alignof(Counter), NULL);
    loads = api->state(app, MIRA_STR("test.loads"), sizeof(int32_t), _Alignof(int32_t));
    *loads += 1;

    MiraTerm adopt_terms[] = {{transform_c, MIRA_WITH}, {counter_c, MIRA_WITHOUT}};
    MiraTerm step_terms[] = {{transform_c, MIRA_WRITE}, {counter_c, MIRA_WRITE}};
    MiraSystemDesc systems[] = {
        {MIRA_STR("boot"), MIRA_STAGE_STARTUP, 0, boot, NULL, NULL, 0},
        {MIRA_STR("adopt"), MIRA_STAGE_UPDATE, 0, adopt, NULL, adopt_terms, 2},
        {MIRA_STR("step"), MIRA_STAGE_UPDATE, 0, step, NULL, step_terms, 2},
    };
    for (int i = 0; i < 3; i++)
        if (api->system_add(app, &systems[i]) != 0) return -3;
    return 0;
}
"#;

/// Asks for the same component mutably and immutably, which the engine must refuse.
const CONFLICTING: &str = r#"
static void run(MiraSystem *s, void *user) {}
MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    MiraComponent t = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    MiraTerm terms[] = {{t, MIRA_WRITE}, {t, MIRA_READ}};
    MiraSystemDesc desc = {MIRA_STR("bad"), MIRA_STAGE_UPDATE, 0, run, NULL, terms, 2};
    return api->system_add(app, &desc);
}
"#;

/// Uses what a plugin needs to be a game by itself: input, meshes and materials, and a
/// system with two queries.
///
/// `setup` creates a mesh and spawns a visible "player". `drive` moves players right while D
/// is held and counts presses of SPACE in the player's Y. `tag` has two queries: for every
/// player it finds, it marks each other entity that has a transform (query 1) by setting Z.
const GAME: &str = r#"
typedef struct { int32_t unused; } Player;
static MiraComponent transform_c, player_c;
static MiraMesh *cube;

static void setup(MiraSystem *s, void *user) {
    *cube = api->mesh_shape(s, MIRA_SHAPE_CUBE, 1.0f);
    MiraVertex corners[3] = {{{0, 0, 0}, {0, 1, 0}, {0, 0}},
                             {{0, 0, 1}, {0, 1, 0}, {0, 1}},
                             {{1, 0, 0}, {0, 1, 0}, {1, 0}}};
    uint32_t triangle[3] = {0, 1, 2};
    MiraMesh custom = api->mesh_create(s, corners, 3, triangle, 3);

    MiraEntity e = api->spawn(s);
    MiraTransform t = {{0, 0, 0}, 0, {0, 0, 0, 1}, {1, 1, 1}, 0};
    Player p = {0};
    MiraMaterial red = {{1, 0, 0, 1}, {0, 0, 0}, 0.5f, 0.0f};
    api->insert(s, e, transform_c, &t);
    api->insert(s, e, player_c, &p);
    api->set_mesh(s, e, custom ? *cube : 0);
    api->set_material(s, e, &red);
}

static void drive(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[1];
    while (api->query_next(s, &e, found)) {
        MiraTransform *t = found[0];
        if (api->key_down(s, MIRA_KEY_A + ('d' - 'a'))) t->translation[0] += 1.0f;
        if (api->key_pressed(s, MIRA_KEY_SPACE)) t->translation[1] += 1.0f;
        if (api->key_down(s, MIRA_KEY_F1 + 11) || api->mouse_down(s, MIRA_MOUSE_RIGHT))
            t->translation[1] = -100.0f;
        float motion[2];
        api->mouse_motion(s, motion);
        t->scale[0] += motion[0];
    }
}

static void tag(MiraSystem *s, void *user) {
    MiraEntity player, other;
    void *found[1];
    while (api->query_next(s, &player, NULL)) {
        api->query_rewind(s, 1);
        while (api->query_next_in(s, 1, &other, found))
            ((MiraTransform *)found[0])->translation[2] += 1.0f;
        /* The player itself is not in query 1. */
        if (api->query_get_in(s, 1, player, found)) ((MiraTransform *)found[0])->translation[2] = -1;
    }
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    player_c = api->component_register(app, MIRA_STR("game.Player"), sizeof(Player),
                                       _Alignof(Player), NULL);
    cube = api->state(app, MIRA_STR("game.cube"), sizeof(MiraMesh), _Alignof(MiraMesh));

    MiraTerm players_moving[] = {{transform_c, MIRA_WRITE}, {player_c, MIRA_WITH}};
    MiraTerm players[] = {{player_c, MIRA_WITH}};
    MiraTerm others[] = {{transform_c, MIRA_WRITE}, {player_c, MIRA_WITHOUT}};
    MiraTerm everything[] = {{transform_c, MIRA_WRITE}};
    MiraSystemDesc systems[] = {
        {MIRA_STR("setup"), MIRA_STAGE_STARTUP, 0, setup, NULL, NULL, 0},
        {MIRA_STR("drive"), MIRA_STAGE_UPDATE, 0, drive, NULL, players_moving, 2},
        {MIRA_STR("tag"), MIRA_STAGE_UPDATE, 0, tag, NULL, players, 1},
    };
    for (int i = 0; i < 3; i++)
        if (api->system_add(app, &systems[i]) != 0) return -3;
    if (api->system_add_query(app, MIRA_STR("tag"), others, 2) != 1) return -4;
    /* A second writer of every transform would overlap `others`: must be refused. */
    if (api->system_add_query(app, MIRA_STR("tag"), everything, 1) >= 0) return -5;
    if (api->system_add_query(app, MIRA_STR("nobody"), others, 2) >= 0) return -6;
    return 0;
}
"#;

/// Owns a scene (camera, sun, ambient light), drops a ball onto the ground with physics, and
/// sends a `test.Tick` event every frame. What it observes goes in a `test.Report` component.
const SCENE: &str = r#"
typedef struct { int32_t n; } Tick;
typedef struct { int32_t contacts; float speed; float ray; int32_t ticks_sent; } Report;
static MiraComponent transform_c, report_c;
static MiraEvent tick_e, contact_e;
static MiraEntity *ball;

static MiraTransform at(float x, float y, float z) {
    MiraTransform t = {{x, y, z}, 0, {0, 0, 0, 1}, {1, 1, 1}, 0};
    return t;
}

static void setup(MiraSystem *s, void *user) {
    MiraTransform origin = at(0, 0, 0), above = at(0, 5, 0);

    MiraEntity camera = api->spawn(s);
    MiraCamera lens = {1.0f, 0.5f, 1};
    api->insert(s, camera, transform_c, &origin);
    api->set_camera(s, camera, &lens);

    MiraEntity sun = api->spawn(s);
    MiraLight light = {{1.0f, 0.5f, 0.25f}, 4.0f, 0};
    api->insert(s, sun, transform_c, &origin);
    api->set_light(s, sun, &light);

    float sky[3] = {0.1f, 0.2f, 0.3f};
    api->set_ambient(s, sky, 0.7f);
    api->set_window_title(s, MIRA_STR("no window here; must not crash"));

    MiraEntity ground = api->spawn(s);
    MiraCollider floor = {MIRA_COLLIDER_GROUND, {0, 0, 0}, 0.5f, 0.0f, 0};
    api->insert(s, ground, transform_c, &origin);
    api->set_collider(s, ground, &floor);

    *ball = api->spawn(s);
    MiraCollider round = {MIRA_COLLIDER_SPHERE, {0.5f, 0, 0}, 0.5f, 0.0f, 0};
    MiraBody body = {MIRA_BODY_DYNAMIC, 2.0f, {0, 0, 0}, 0};
    Report report = {0, 0, 0, 0};
    api->insert(s, *ball, transform_c, &above);
    api->insert(s, *ball, report_c, &report);
    api->set_collider(s, *ball, &round);
    api->set_body(s, *ball, &body);
}

static void observe(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[1];
    while (api->query_next(s, &e, found)) {
        Report *report = found[0];

        Tick tick = {report->ticks_sent++};
        api->event_send(s, tick_e, &tick);

        MiraContact contact;
        while (api->event_next(s, contact_e, &contact))
            if (contact.a == *ball || contact.b == *ball) report->contacts += 1;

        float v[3];
        report->speed = api->velocity(s, e, v) ? (v[1] < 0 ? -v[1] : v[1]) : -1.0f;

        float from[3] = {0, 10, 0}, down[3] = {0, -3, 0};
        MiraRayHit hit;
        report->ray = api->raycast(s, from, down, 100.0f, &hit) && hit.entity == *ball
                          ? hit.distance : -1.0f;
        if (api->key_pressed(s, MIRA_KEY_ENTER)) {
            float up[3] = {0, 20, 0};
            api->apply_impulse(s, e, up);
        }
    }
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    report_c = api->component_register(app, MIRA_STR("test.Report"), sizeof(Report),
                                       _Alignof(Report), NULL);
    ball = api->state(app, MIRA_STR("test.ball"), sizeof(MiraEntity), _Alignof(MiraEntity));
    tick_e = api->event_register(app, MIRA_STR("test.Tick"), sizeof(Tick));
    contact_e = api->event_register(app, MIRA_STR("mira.Contact"), sizeof(MiraContact));
    if (!tick_e || !contact_e) return -2;
    /* The same name with another size would make the two sides misread each other. */
    if (api->event_register(app, MIRA_STR("test.Tick"), 64)) return -3;

    MiraTerm reports[] = {{report_c, MIRA_WRITE}};
    MiraSystemDesc systems[] = {
        {MIRA_STR("setup"), MIRA_STAGE_STARTUP, 0, setup, NULL, NULL, 0},
        {MIRA_STR("observe"), MIRA_STAGE_UPDATE, 0, observe, NULL, reports, 1},
    };
    for (int i = 0; i < 2; i++)
        if (api->system_add(app, &systems[i]) != 0) return -4;
    return 0;
}
"#;

/// The scene plugin in Idyll, with mira's bindings: and besides, a mesh made from its
/// vertices and a material, on the ground, and its systems put in order.
const IDYLL_SCENE: &str = r#"
use Mira as M
use Mira (Stage, Term, Vec3, Vertex, Color, Shape, Motion, Key, Contact, RayHit)
use Std.Num.Float as F

-- What is kept: the transform, test.Report (the contacts, the speed, the ray and the
-- ticks sent), where the ball is kept, and the two events.
@export
mira_plugin_load : (api : Int) -> (app : Int) -> Int32 ! Process
mira_plugin_load api app = M.load api app (\p ->
  let transform = M.lookupComponent p "mira.Transform" in
  let report = M.registerComponent p "test.Report" 16 4 in
  let ball = M.state p "test.ball" 8 8 in
  let tick = M.registerEvent p "test.Tick" 4 in
  let contact = M.contactEvent p in
  if M.eventId tick == 0 or M.eventId contact == 0 then 0 - 2
  -- The same name with another size would make the two sides misread each other.
  else if M.eventId (M.registerEvent p "test.Tick" 64) != 0 then 0 - 3
  else
    let _ = M.keep p #[M.componentId transform, M.componentId report, M.address ball, M.eventId tick, M.eventId contact] in
    let setup = M.addSystem p "setup" Stage.Startup "scene_setup" Nil in
    let observe = M.addSystem p "observe" Stage.Update "scene_observe" #[Term.Writes report] in
    let later = M.addSystem p "later" Stage.Update "scene_later" Nil in
    if setup == 0 and observe == 0 and later == 0 and M.runAfter p "later" "observe" == 0 and M.runBefore p "nothing" "observe" != 0 then 0 else 0 - 4)

origin : Vec3
origin = Vec3.Vec3 0.0 0.0 0.0

@export
scene_setup : (s : Int) -> (user : Int) -> () ! Process
scene_setup s user =
  let sys = M.system s user in
  let transform = M.keptComponent sys 0 in
  let camera = M.spawn sys in
  let _ = M.insertAt sys camera transform origin in
  let _ = M.setCameraWith sys camera 1.0 0.5 True in
  let sun = M.spawn sys in
  let _ = M.insertAt sys sun transform origin in
  let _ = M.setLightWith sys sun (M.rgb 1.0 0.5 0.25) 4.0 False in
  let _ = M.setAmbient sys (M.rgb 0.1 0.2 0.3) 0.7 in
  let _ = M.setWindowTitle sys "no window here; must not crash" in

  let ground = M.spawn sys in
  let _ = M.insertAt sys ground transform origin in
  let _ = M.setCollider sys ground Shape.Ground 0.5 0.0 False in
  let up = Vec3.Vec3 0.0 1.0 0.0 in
  let corners = #[Vertex.Vertex origin up 0.0 0.0, Vertex.Vertex (Vec3.Vec3 1.0 0.0 0.0) up 1.0 0.0, Vertex.Vertex (Vec3.Vec3 0.0 0.0 1.0) up 0.0 1.0] in
  let _ = M.setMesh sys ground (M.meshCreate sys corners #[0, 2, 1]) in
  let _ = M.setMaterial sys ground (Color.Color 0.2 0.4 0.6 1.0) (M.rgb 0.0 0.5 0.0) 0.3 1.0 in

  let ball = M.spawn sys in
  let _ = M.writeEntity (M.pointer (M.kept sys 2)) ball in
  let _ = M.insertAt sys ball transform (Vec3.Vec3 0.0 5.0 0.0) in
  let _ = M.insertFloats sys ball (M.keptComponent sys 1) #[0.0, 0.0, 0.0, 0.0] in
  let _ = M.setCollider sys ball (Shape.Sphere 0.5) 0.5 0.0 False in
  M.setBody sys ball Motion.Dynamic 2.0 origin False

-- Whether a contact touched the ball.
touching : M.Entity -> Contact -> Bool
touching ball (Contact.Contact a b point normal impulse) = M.entityId a == M.entityId ball or M.entityId b == M.entityId ball

-- How fast the ball falls, or -1 if it has no body.
falling : Maybe Vec3 -> Float
falling (Just (Vec3.Vec3 x y z)) = F.abs y
falling Nothing = 0.0 - 1.0

-- How far down the ray the ball is, or -1 if the ray met something else.
reached : M.Entity -> Maybe RayHit -> Float
reached ball (Just (RayHit.RayHit hit point normal distance)) = if M.entityId hit == M.entityId ball then distance else 0.0 - 1.0
reached ball Nothing = 0.0 - 1.0

@export
scene_observe : (s : Int) -> (user : Int) -> () ! Process
scene_observe s user =
  let sys = M.system s user in
  let ball = M.readEntity (M.pointer (M.kept sys 2)) in
  M.forEach1 sys (\e report ->
    let sent = M.readInt32At report 3 in
    let _ = M.sendInts sys (M.keptEvent sys 3) #[sent] in
    let _ = M.writeInt32At report 3 (sent + 1) in
    let touches = M.foldEvents sys (M.keptEvent sys 4) M.contactSize 0 (\n v -> if touching ball (M.readContact v) then n + 1 else n) in
    let _ = M.writeInt32At report 0 (M.readInt32At report 0 + touches) in
    let _ = M.writeFloat32 report 1 (falling (M.velocity sys e)) in
    let _ = M.writeFloat32 report 2 (reached ball (M.raycast sys (Vec3.Vec3 0.0 10.0 0.0) (Vec3.Vec3 0.0 (0.0 - 3.0) 0.0) 100.0)) in
    if M.keyPressed sys Key.Enter then M.applyImpulse sys e (Vec3.Vec3 0.0 20.0 0.0) else ())

@export
scene_later : (s : Int) -> (user : Int) -> () ! Process
scene_later s user = ()
"#;

/// A separate plugin that knows nothing of the first but the name and size of its event.
const LISTENER: &str = r#"
typedef struct { int32_t n; } Tick;
typedef struct { int32_t count; int32_t sum; } Heard;
static MiraComponent heard_c;
static MiraEvent tick_e;

static void setup(MiraSystem *s, void *user) {
    Heard heard = {0, 0};
    api->insert(s, api->spawn(s), heard_c, &heard);
}

static void listen(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[1];
    while (api->query_next(s, &e, found)) {
        Heard *heard = found[0];
        Tick tick;
        while (api->event_next(s, tick_e, &tick)) {
            heard->count += 1;
            heard->sum += tick.n;
        }
    }
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    heard_c = api->component_register(app, MIRA_STR("test.Heard"), sizeof(Heard),
                                      _Alignof(Heard), NULL);
    tick_e = api->event_register(app, MIRA_STR("test.Tick"), sizeof(Tick));
    MiraTerm heard[] = {{heard_c, MIRA_WRITE}};
    MiraSystemDesc systems[] = {
        {MIRA_STR("setup"), MIRA_STAGE_STARTUP, 0, setup, NULL, NULL, 0},
        {MIRA_STR("listen"), MIRA_STAGE_UPDATE, 0, listen, NULL, heard, 1},
    };
    for (int i = 0; i < 2; i++)
        if (api->system_add(app, &systems[i]) != 0) return -4;
    return tick_e ? 0 : -2;
}
"#;

/// A plugin whose component the engine can understand, because the plugin describes it; and
/// which loads an image and a model from files.
const INVENTORY: &str = r#"
#include <stddef.h>
typedef struct { float weight; int32_t count; uint8_t rare; MiraEntity owner; float tint[3]; } Item;
static MiraComponent transform_c, item_c;
static MiraEntity *hen, *camp;

static MiraTransform at(float x, float y, float z) {
    MiraTransform t = {{x, y, z}, 0, {0, 0, 0, 1}, {1, 1, 1}, 0};
    return t;
}

static void setup(MiraSystem *s, void *user) {
    MiraTransform here = at(0, 0, 0), there = at(5, 0, 0);
    MiraEntity owner = api->spawn(s);
    api->insert(s, owner, transform_c, &here);

    MiraEntity sword = api->spawn(s);
    Item item = {2.5f, 3, 1, owner, {0.1f, 0.2f, 0.3f}};
    api->insert(s, sword, transform_c, &here);
    api->insert(s, sword, item_c, &item);
    api->set_mesh(s, sword, api->mesh_shape(s, MIRA_SHAPE_CUBE, 1.0f));
    MiraImage tile = api->image_load(s, MIRA_STR("tile.png"));
    if (tile != api->image_load(s, MIRA_STR("tile.png"))) tile = 0; /* one name, one image */
    api->set_textures(s, sword, tile, 0, 0);

    *hen = api->spawn_model(s, MIRA_STR("hen.glb"), &there);
    api->spawn_model(s, MIRA_STR("no-such-model.glb"), &there); /* logged, not fatal */
    *camp = api->spawn_prefab(s, MIRA_STR("camp.json"), &there);

    /* A lantern carried by the owner: its place is relative to the owner's. */
    MiraTransform beside = at(0, 2, 0);
    MiraEntity lantern = api->spawn(s);
    api->insert(s, lantern, transform_c, &beside);
    api->set_parent(s, lantern, owner);
}

static void clear(MiraSystem *s, void *user) {
    if (api->key_pressed(s, MIRA_KEY_BACKSPACE)) api->despawn_tree(s, *hen);
}

/* The item's place shows its total weight, so a change to the component from outside (an
 * inspector, a loaded scene) is something the plugin acts on. */
static void weigh(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[2];
    while (api->query_next(s, &e, found)) {
        MiraTransform *t = found[0];
        const Item *item = found[1];
        t->translation[0] = item->weight * (float)item->count;
    }
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    item_c = api->component_register(app, MIRA_STR("inv.Item"), sizeof(Item), _Alignof(Item), NULL);

    MiraField fields[] = {
        {MIRA_STR("weight"), MIRA_FIELD_F32, 1, offsetof(Item, weight)},
        {MIRA_STR("count"), MIRA_FIELD_I32, 1, offsetof(Item, count)},
        {MIRA_STR("rare"), MIRA_FIELD_BOOL, 1, offsetof(Item, rare)},
        {MIRA_STR("owner"), MIRA_FIELD_ENTITY, 1, offsetof(Item, owner)},
        {MIRA_STR("tint"), MIRA_FIELD_F32, 3, offsetof(Item, tint)},
    };
    /* A field that runs off the end of the component, and describing an engine component,
     * must both be refused. */
    MiraField too_far[] = {{MIRA_STR("x"), MIRA_FIELD_F64, 1, sizeof(Item) - 4}};
    if (api->component_describe(app, item_c, too_far, 1) == 0) return -2;
    if (api->component_describe(app, transform_c, fields, 5) == 0) return -3;
    if (api->component_describe(app, item_c, fields, 5) != 0) return -4;

    MiraTerm items[] = {{transform_c, MIRA_WRITE}, {item_c, MIRA_READ}};
    hen = api->state(app, MIRA_STR("inv.hen"), sizeof(MiraEntity), _Alignof(MiraEntity));
    camp = api->state(app, MIRA_STR("inv.camp"), sizeof(MiraEntity), _Alignof(MiraEntity));
    MiraSystemDesc systems[] = {
        {MIRA_STR("setup"), MIRA_STAGE_STARTUP, 0, setup, NULL, NULL, 0},
        {MIRA_STR("weigh"), MIRA_STAGE_UPDATE, 0, weigh, NULL, items, 2},
        {MIRA_STR("clear"), MIRA_STAGE_UPDATE, 0, clear, NULL, NULL, 0},
    };
    for (int i = 0; i < 3; i++)
        if (api->system_add(app, &systems[i]) != 0) return -5;
    return 0;
}
"#;

/// Queries with terms that keep nothing out and terms that let through only what is new.
///
/// `tagger` tags the entities whose transform's X is 1 and 3 on the first frame, and the one
/// at 2 on the fourth; nothing tags the one at 4. `look` (a transform to write, a tag that may
/// not be there) writes each entity's tag into its Y, or -1 where it hasn't one. `fresh`
/// counts into scale X each time it finds a tag added since it last ran, and `fresh_or_new`
/// into scale Y each time one was added or changed. `poke` (only a tag that may not be there)
/// adds 100 to every tag on the seventh frame, which changes them but adds none.
const NEWS: &str = r#"
typedef struct { int32_t n; } Tag;
static MiraComponent transform_c, tag_c;
static int32_t *frame;

static void tagger(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[1];
    while (api->query_next(s, &e, found)) {
        MiraTransform *t = found[0];
        int x = (int)t->translation[0];
        if (((x == 1 || x == 3) && *frame == 0) || (x == 2 && *frame == 3)) {
            Tag tag = {x};
            api->insert(s, e, tag_c, &tag);
        }
    }
}

static void look(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[2];
    while (api->query_next(s, &e, found)) {
        MiraTransform *t = found[0];
        Tag *tag = found[1];
        t->translation[1] = tag ? (float)tag->n : -1.0f;
    }
}

static void fresh(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[1];
    while (api->query_next(s, &e, found)) ((MiraTransform *)found[0])->scale[0] += 1.0f;
}

static void fresh_or_new(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[1];
    while (api->query_next(s, &e, found)) ((MiraTransform *)found[0])->scale[1] += 1.0f;
}

static void poke(MiraSystem *s, void *user) {
    if (*frame != 6) return;
    MiraEntity e;
    void *found[1];
    while (api->query_next(s, &e, found)) {
        Tag *tag = found[0];
        if (tag) tag->n += 100;
    }
}

static void tick(MiraSystem *s, void *user) { *frame += 1; }

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    tag_c = api->component_register(app, MIRA_STR("test.Tag"), sizeof(Tag), _Alignof(Tag), NULL);
    frame = api->state(app, MIRA_STR("news.frame"), sizeof(int32_t), _Alignof(int32_t));
    MiraTerm tagger_terms[] = {{transform_c, MIRA_READ}, {tag_c, MIRA_WITHOUT}};
    MiraTerm look_terms[] = {{transform_c, MIRA_WRITE}, {tag_c, MIRA_MAYBE_READ}};
    MiraTerm fresh_terms[] = {{transform_c, MIRA_WRITE}, {tag_c, MIRA_ADDED}};
    MiraTerm new_terms[] = {{transform_c, MIRA_WRITE}, {tag_c, MIRA_CHANGED}};
    MiraTerm poke_terms[] = {{tag_c, MIRA_MAYBE_WRITE}};
    MiraSystemDesc systems[] = {
        {MIRA_STR("tagger"), MIRA_STAGE_PRE_UPDATE, 0, tagger, NULL, tagger_terms, 2},
        {MIRA_STR("poke"), MIRA_STAGE_PRE_UPDATE, 0, poke, NULL, poke_terms, 1},
        {MIRA_STR("look"), MIRA_STAGE_UPDATE, 0, look, NULL, look_terms, 2},
        {MIRA_STR("fresh"), MIRA_STAGE_UPDATE, 0, fresh, NULL, fresh_terms, 2},
        {MIRA_STR("fresh_or_new"), MIRA_STAGE_UPDATE, 0, fresh_or_new, NULL, new_terms, 2},
        {MIRA_STR("tick"), MIRA_STAGE_LAST, 0, tick, NULL, NULL, 0},
    };
    for (int i = 0; i < 6; i++)
        if (api->system_add(app, &systems[i]) != 0) return -3;
    /* A term of an unknown kind is refused. */
    MiraTerm odd[] = {{tag_c, 8}};
    MiraSystemDesc bad = {MIRA_STR("odd"), MIRA_STAGE_UPDATE, 0, tick, NULL, odd, 1};
    if (api->system_add(app, &bad) == 0) return -4;
    return 0;
}
"#;

/// Hooks: `tagger` tags every entity with a transform and no tag; the hook on a tag's
/// arrival sets the entity's transform Y to `MARK`; the hook on its leaving adds `MARK` to the
/// signal `hooks.gone`. Built again with another `MARK`, only the new version's hooks are
/// called.
const HOOKED: &str = r#"
typedef struct { int32_t n; } Tag;
static MiraComponent transform_c, tag_c;

static void tagger(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[1];
    while (api->query_next(s, &e, found)) {
        Tag tag = {1};
        api->insert(s, e, tag_c, &tag);
    }
}

static void arrived(MiraSystem *s, MiraEntity e, void *user) {
    MiraTransform t = {{0, MARK, 0}, 0, {0, 0, 0, 1}, {1, 1, 1}, 0};
    api->insert(s, e, transform_c, &t);
}

static void leaving(MiraSystem *s, MiraEntity e, void *user) {
    double gone = 0;
    api->signal_get(s, MIRA_STR("hooks.gone"), &gone);
    api->signal_set(s, MIRA_STR("hooks.gone"), gone + MARK, 1);
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    tag_c = api->component_register(app, MIRA_STR("test.Hooked"), sizeof(Tag), _Alignof(Tag), NULL);
    MiraTerm terms[] = {{transform_c, MIRA_WITH}, {tag_c, MIRA_WITHOUT}};
    MiraSystemDesc tag_them = {MIRA_STR("tagger"), MIRA_STAGE_UPDATE, 0, tagger, NULL, terms, 2};
    if (api->system_add(app, &tag_them) != 0) return -2;
    if (api->hook_add(app, tag_c, MIRA_HOOK_ADDED, arrived, NULL) != 0) return -3;
    if (api->hook_add(app, tag_c, MIRA_HOOK_REMOVED, leaving, NULL) != 0) return -4;
    /* Refused: a moment that isn't one, a component that isn't one, no function. */
    if (api->hook_add(app, tag_c, 2, arrived, NULL) == 0) return -5;
    if (api->hook_add(app, 999999, MIRA_HOOK_ADDED, arrived, NULL) == 0) return -6;
    if (api->hook_add(app, tag_c, MIRA_HOOK_ADDED, NULL, NULL) == 0) return -7;
    return 0;
}
"#;

/// Hooks at their edges. Loaded after the game has begun, its startup puts a transform on a
/// new entity (heard: `edge.seen`); later a system sets a transform by name, with X 42, which
/// the hook reads back by name (`edge.read`). Built with `RUNAWAY`, a hook on `test.Edge`
/// puts a `test.Edge` on a new entity each time it hears of one.
const EDGES: &str = r#"
#include <string.h>
typedef struct { int32_t n; } Edge;
static MiraComponent transform_c, edge_c;
static int32_t *placed;

static void boot(MiraSystem *s, void *user) {
    MiraEntity e = api->spawn(s);
    MiraTransform t = {{0, 0, 0}, 0, {0, 0, 0, 1}, {1, 1, 1}, 0};
    api->insert(s, e, transform_c, &t);
    Edge g = {1};
    api->insert(s, api->spawn(s), edge_c, &g);
}

static void place(MiraSystem *s, void *user) {
    if (*placed) return;
    *placed = 1;
    const char *json = "{\"translation\": [42.0, 0.0, 0.0], \"rotation\": [0.0, 0.0, 0.0, 1.0], \"scale\": [1.0, 1.0, 1.0]}";
    api->component_set_value(s, api->spawn(s), MIRA_STR("mira.Transform"), json, strlen(json));
}

static void heard(MiraSystem *s, MiraEntity e, void *user) {
    api->signal_set(s, MIRA_STR("edge.seen"), 1, 0);
    char buf[512];
    int64_t got = api->component_get_value(s, e, MIRA_STR("mira.Transform"), buf, sizeof buf - 1);
    if (got >= 0 && got < (int64_t)sizeof buf) {
        buf[got] = 0;
        if (strstr(buf, "42")) api->signal_set(s, MIRA_STR("edge.read"), 1, 0);
    }
}

#ifdef RUNAWAY
static void again(MiraSystem *s, MiraEntity e, void *user) {
    Edge g = {2};
    api->insert(s, api->spawn(s), edge_c, &g);
}
#endif

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    edge_c = api->component_register(app, MIRA_STR("test.Edge"), sizeof(Edge), _Alignof(Edge), NULL);
    placed = api->state(app, MIRA_STR("edges.placed"), sizeof(int32_t), _Alignof(int32_t));
    MiraSystemDesc systems[] = {
        {MIRA_STR("boot"), MIRA_STAGE_STARTUP, 0, boot, NULL, NULL, 0},
        {MIRA_STR("place"), MIRA_STAGE_UPDATE, 0, place, NULL, NULL, 0},
    };
    for (int i = 0; i < 2; i++)
        if (api->system_add(app, &systems[i]) != 0) return -2;
    if (api->hook_add(app, transform_c, MIRA_HOOK_ADDED, heard, NULL) != 0) return -3;
#ifdef RUNAWAY
    if (api->hook_add(app, edge_c, MIRA_HOOK_ADDED, again, NULL) != 0) return -4;
#endif
    return 0;
}
"#;

struct Workspace {
    dir: PathBuf,
}

impl Workspace {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mira-test-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn library(&self, name: &str) -> PathBuf {
        self.dir.join(library_file_name(name))
    }

    /// Compiles `body` into the shared library `name`, with the given `-D` definitions.
    fn compile(&self, name: &str, body: &str, defines: &[&str]) -> PathBuf {
        self.compile_whole(name, &format!("{PRELUDE}{body}"), defines)
    }

    /// As `compile`, from a whole source file that includes its own header.
    fn compile_whole(&self, name: &str, whole: &str, defines: &[&str]) -> PathBuf {
        let source = self.dir.join(format!("{name}.c"));
        std::fs::write(&source, whole).unwrap();
        let out = self.library(name);
        // Build beside the target and rename, as a real build does: the engine must never
        // see a half-written library.
        let staging = self.dir.join(format!("{name}.tmp"));
        let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
        // Windows has no `cc`; clang is the compiler there, and its code needs no `-fPIC`.
        let (compiler, placed): (&str, &[&str]) = if cfg!(windows) { ("clang", &[]) } else { ("cc", &["-fPIC"]) };
        let output = Command::new(compiler)
            .args(placed)
            .args([
                "-shared",
                "-std=c11",
                "-Wall",
                "-Werror",
                "-Wno-unused-parameter",
            ])
            .arg("-I")
            .arg(include)
            .args(defines.iter().map(|d| format!("-D{d}")))
            .arg("-o")
            .arg(&staging)
            .arg(&source)
            .output()
            .expect("these tests need a C compiler (`cc`, or `clang` on Windows) on the PATH");
        assert!(
            output.status.success(),
            "cc failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::rename(&staging, &out).unwrap();
        out
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin);
    app
}

fn counter(world: &World, entity: Entity) -> Option<i32> {
    let id = world.named_component_id("test.Counter")?;
    let storage = world.erased_storage(world.named_component(id)?.key)?;
    // SAFETY: nothing else is using the world, and the component is one `int32_t`.
    unsafe { Some(*storage.value_ptr(entity)?.cast::<i32>()) }
}

fn position(app: &App, entity: Entity) -> Vec3 {
    app.world.get::<Transform>(entity).unwrap().translation
}

/// Asks for voxels, finds the ground under it with a ray, puts a block of stone on it, and
/// says what it found as signals.
const BUILDER: &str = r#"
static MiraComponent transform_c;
static int32_t *placed, ground;

static void say(MiraSystem *s, const char *name, size_t len, double value) {
    api->signal_set(s, name, len, value, 1);
}

static void setup(MiraSystem *s, void *user) {
    MiraTransform high = {{0.5f, 90, 0.5f}, 0, {0, 0, 0, 1}, {1, 1, 1}, 0};
    MiraEntity eye = api->spawn(s);
    api->insert(s, eye, transform_c, &high);
    api->set_chunk_viewer(s, eye);
    say(s, MIRA_STR("built.unknown"), api->voxel_block(s, MIRA_STR("unobtainium")) == MIRA_BLOCK_UNKNOWN);
    say(s, MIRA_STR("built.air"), api->voxel_block(s, MIRA_STR("air")));
    api->set_cursor_grabbed(s, 1); /* no window: nothing happens */
    say(s, MIRA_STR("built.grabbed"), api->cursor_grabbed(s));
}

static void build(MiraSystem *s, void *user) {
    float from[3] = {0.5f, 120, 0.5f}, down[3] = {0, -3, 0};
    MiraVoxelHit hit;
    if (!api->voxel_raycast(s, from, down, 200, &hit)) return;
    int32_t x = hit.block[0], y = hit.block[1] + hit.normal[1], z = hit.block[2];
    say(s, MIRA_STR("built.ground"), hit.block[1]);
    say(s, MIRA_STR("built.facing_up"), hit.normal[1] == 1 && hit.normal[0] == 0 && hit.normal[2] == 0);
    say(s, MIRA_STR("built.hit_solid"), api->voxel_solid(s, hit.block[0], hit.block[1], hit.block[2]));
    say(s, MIRA_STR("built.kind_known"), hit.kind != MIRA_BLOCK_UNKNOWN && hit.kind != 0);
    MiraBlock stone = api->voxel_block(s, MIRA_STR("stone"));
    if (!*placed) {
        say(s, MIRA_STR("built.above_was_air"), api->voxel_get(s, x, y, z) == 0 && !api->voxel_solid(s, x, y, z));
        api->voxel_set(s, x, y, z, stone);
        ground = hit.block[1];
        *placed = 1;
    } else {
        /* The ray now stops on the stone, one higher. */
        say(s, MIRA_STR("built.stone_there"), hit.kind == stone && hit.block[1] == ground + 1);
        api->quit(s);
    }
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    if (api->require(app, MIRA_STR("dragons")) != -1) return -2;
    if (api->require(app, MIRA_STR("voxels")) != 0) return -3;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    placed = api->state(app, MIRA_STR("built.placed"), sizeof(int32_t), _Alignof(int32_t));
    MiraSystemDesc systems[] = {
        {MIRA_STR("setup"), MIRA_STAGE_STARTUP, 0, setup, NULL, NULL, 0},
        {MIRA_STR("build"), MIRA_STAGE_UPDATE, 0, build, NULL, NULL, 0},
    };
    for (int i = 0; i < 2; i++)
        if (api->system_add(app, &systems[i]) != 0) return -1;
    return 0;
}
"#;

#[test]
fn a_plugin_asks_for_voxels_finds_the_ground_and_builds_on_it() {
    use crate::{signal::Signals, voxel::VoxelWorld};
    let workspace = Workspace::new("builder");
    let library = workspace.compile("builder", BUILDER, &["ABI=MIRA_ABI_VERSION"]);
    let mut app = app();
    assert!(!app.world.contains_resource::<VoxelWorld>());
    app.load_native_plugin(&library).expect("it asked for voxels, and for something there is none of");
    assert!(app.world.contains_resource::<VoxelWorld>(), "asked for, voxels were added");
    // The world is made on other threads around the viewer: frames until it has been built on.
    let began = std::time::Instant::now();
    while !app.should_exit() {
        assert!(began.elapsed() < std::time::Duration::from_secs(60), "the stone was never placed");
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // What a plugin says in a frame the signals have in the next.
    app.update();
    let signals = app.world.resource::<Signals>();
    for (name, expected) in [
        ("built.unknown", 1.0),
        ("built.air", 0.0),
        ("built.grabbed", 0.0),
        ("built.facing_up", 1.0),
        ("built.hit_solid", 1.0),
        ("built.kind_known", 1.0),
        ("built.above_was_air", 1.0),
        ("built.stone_there", 1.0),
    ] {
        assert_eq!(signals.number(name), expected, "{name}");
    }
    assert!(signals.number("built.ground") > 0.0);
}

/// The cut-down header that a language binding starts from describes the counter's calls at
/// the places the engine fills: built against it alone, the counter runs as it does against
/// the full one, and its table is the size the engine says.
#[test]
fn the_cut_down_header_lays_the_table_out_as_the_engine_does() {
    let workspace = Workspace::new("cut-header");
    let whole = format!(
        "#include \"mira_counter.h\"\nstatic const MiraApi *api;\nMIRA_EXPORT uint32_t mira_plugin_abi_version(void) {{ return MIRA_ABI_VERSION; }}\n{}",
        COUNTER.replace("    api = a;", "    api = a;\n    if (api->size != sizeof(MiraApi)) return -9;")
    );
    let library = workspace.compile_whole("counter", &whole, &["STEP=1.0f"]);
    let mut app = app();
    let entity = app.world.spawn(Transform::IDENTITY);
    app.load_native_plugin(&library).expect("the table is the size the engine says, and the counter loads");
    for _ in 0..5 {
        app.update();
    }
    assert_eq!(position(&app, entity), Vec3::new(5.0, 0.0, 1.0));
    // Every slot of the engine's table is in the cut-down one, in the same order.
    let full = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("include/mira_counter.h")).unwrap();
    let table = full.split("typedef struct MiraApi {").nth(1).unwrap().split("} MiraApi;").next().unwrap();
    // A slot is a declaration, to its `;`: a function pointer, `(*name)(...)`, whose first
    // `(*` is its own, or a `void *name` standing in for one. Comments are left out first.
    let table: String = table.lines().map(|line| line.split("/*").next().unwrap()).collect::<Vec<_>>().join(" ");
    let slots: Vec<&str> = table
        .split(';')
        .map(str::trim)
        .filter(|declaration| !declaration.starts_with("uint32_t") && !declaration.is_empty())
        .filter_map(|line| match line.split_once("(*") {
            Some((_, rest)) => rest.split(')').next(),
            None => line.strip_prefix("void *").and_then(|rest| rest.split(';').next()),
        })
        .collect();
    let api = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/plugin/api.rs")).unwrap();
    let table = api.split("static API: MiraApi = MiraApi {").nth(1).unwrap().split("};").next().unwrap();
    let engine: Vec<&str> = table.lines().map(|line| line.trim().trim_end_matches(',')).filter(|line| !line.is_empty() && !line.contains(':')).collect();
    assert_eq!(slots, engine, "mira_counter.h has a slot for each of the engine's, in order");
}

#[test]
fn a_c_plugin_runs_reloads_and_keeps_its_data() {
    let workspace = Workspace::new("reload");
    let library = workspace.compile("counter", COUNTER, &["ABI=MIRA_ABI_VERSION", "STEP=1.0f"]);

    let mut app = app();
    let moved = app.world.spawn(Transform::IDENTITY);
    let other = app.world.spawn(Transform::from_xyz(0.0, 5.0, 0.0));
    let bystander = app.world.spawn_empty();
    app.update(); // the app is running before the plugin arrives

    // A watching agent is told of the plugin as it comes, and again as it is reloaded.
    let mut known = crate::remote::Known::of(&app);
    let told = |known: &mut crate::remote::Known, app: &App, kind: &str| {
        known.news(app).into_iter().filter(|event| event.field("event") == Some(&crate::reflect::Value::Text(kind.to_owned()))).collect::<Vec<_>>()
    };
    app.load_native_plugin(&library).unwrap();
    let loaded = told(&mut known, &app, "plugin_loaded");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].field("name"), Some(&crate::reflect::Value::Text("counter".into())));
    assert!(told(&mut known, &app, "plugin_loaded").is_empty(), "told once");
    assert_eq!(
        app.world.entity_count(),
        4,
        "the startup system spawned one entity, late"
    );
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(position(&app, moved), Vec3::new(3.0, 0.0, 1.0));
    assert_eq!(position(&app, other), Vec3::new(3.0, 5.0, 1.0));
    assert_eq!(counter(&app.world, moved), Some(3));
    assert_eq!(counter(&app.world, bystander), None);

    // Nothing changed on disk, so nothing reloads.
    assert_eq!(app.reload_native_plugins(), 0);

    // Rebuild with different behaviour, while the app is running.
    workspace.compile("counter", COUNTER, &["ABI=MIRA_ABI_VERSION", "STEP=10.0f"]);
    assert_eq!(app.reload_native_plugins(), 1);
    let reloaded = told(&mut known, &app, "plugin_reloaded");
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].field("times"), Some(&crate::reflect::Value::Int(2)));
    for _ in 0..2 {
        app.update();
    }
    // New code (steps of 10), old data (it carried on from x = 3 and frame 3), and state that
    // remembers this is the second load.
    assert_eq!(position(&app, moved), Vec3::new(23.0, 0.0, 2.0));
    assert_eq!(counter(&app.world, moved), Some(5));
    assert_eq!(
        app.world.entity_count(),
        4,
        "startup systems don't run again on reload"
    );
    assert_eq!(
        app.native_plugins().loaded().collect::<Vec<_>>(),
        [("counter", 2)]
    );
}

#[test]
fn a_plugin_system_that_fails_pauses_the_game_until_it_is_fixed() {
    use crate::live::Live;

    let workspace = Workspace::new("fragile");
    let defines = ["ABI=MIRA_ABI_VERSION", "STEP=1.0f", "LIMIT=3.0f"];
    let library = workspace.compile("counter", COUNTER, &defines);
    let mut app = app();
    app.world.resource_mut::<Live>().catch_failures = true;
    let entity = app.world.spawn(Transform::IDENTITY);
    app.load_native_plugin(&library).unwrap();
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(position(&app, entity).x, 3.0);
    assert!(!app.world.resource::<Live>().is_paused());
    let entities = app.world.entity_count();

    // The frame it fails on, and some more: the game holds still and stays alive.
    for _ in 0..4 {
        app.update();
    }
    let live = app.world.resource::<Live>();
    assert!(live.is_paused());
    let [failure] = live.failures() else {
        panic!("one failure, not {:?}", live.failures());
    };
    assert_eq!(failure.system, "counter::step");
    assert_eq!(failure.message, "ran off the edge");
    assert_eq!(failure.stack, "counter.c: step");
    assert_eq!(position(&app, entity).x, 3.0);
    assert_eq!(
        app.world.entity_count(),
        entities,
        "what the failed run queued was dropped"
    );

    // Fix the code and save. The plugin reloads, and the game carries on by itself.
    workspace.compile("counter", COUNTER, &["ABI=MIRA_ABI_VERSION", "STEP=10.0f"]);
    assert_eq!(app.reload_native_plugins(), 1);
    app.update();
    assert!(!app.world.resource::<Live>().is_paused());
    assert_eq!(position(&app, entity).x, 13.0);

    // Where failures aren't caught (a release build), it is logged and the game goes on.
    app.world.resource_mut::<Live>().catch_failures = false;
    workspace.compile("counter", COUNTER, &defines);
    assert_eq!(app.reload_native_plugins(), 1);
    app.update();
    app.update();
    assert_eq!(position(&app, entity).x, 13.0);
    assert!(!app.world.resource::<Live>().is_paused());
}

/// A plugin that tells the signal graph facts, builds a rule on them and on the host's
/// signals, and acts on a signal.
const RULES: &str = r#"
static MiraComponent transform_c;
static int32_t *frames;

static void facts(MiraSystem *s, void *user) {
    *frames += 1;
    api->signal_set(s, MIRA_STR("c.frames"), (double)*frames, 1);
    api->signal_set(s, MIRA_STR("c.even"), *frames % 2 == 0, 0);
    api->signal_define(s, MIRA_STR("c.odd"), MIRA_SIGNAL_NOT, 0, MIRA_STR("c.even"));
    api->signal_define(s, MIRA_STR("c.late"), MIRA_SIGNAL_GREATER_OR_EQUAL, 0,
                       MIRA_STR("c.frames host.limit"));
    api->signal_define(s, MIRA_STR("c.go"), MIRA_SIGNAL_AND, 0, MIRA_STR("c.late  host.allowed"));
    api->signal_define(s, MIRA_STR("c.bad"), 99, 0, MIRA_STR("c.even")); /* logged, not fatal */
}

static void act(MiraSystem *s, void *user) {
    double go = 0, nothing = 5;
    if (api->signal_get(s, MIRA_STR("c.nothing"), &nothing) != 0 || nothing != 5) return;
    if (!api->signal_get(s, MIRA_STR("c.go"), &go) || go == 0) return;
    MiraEntity e;
    void *found[1];
    while (api->query_next(s, &e, found)) ((MiraTransform *)found[0])->translation[0] += 1;
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    frames = api->state(app, MIRA_STR("rules.frames"), sizeof(int32_t), _Alignof(int32_t));
    MiraTerm moved[] = {{transform_c, MIRA_WRITE}};
    MiraSystemDesc systems[] = {
        {MIRA_STR("facts"), MIRA_STAGE_UPDATE, 0, facts, NULL, NULL, 0},
        {MIRA_STR("act"), MIRA_STAGE_UPDATE, 0, act, NULL, moved, 1},
    };
    for (int i = 0; i < 2; i++)
        if (api->system_add(app, &systems[i]) != 0) return -3;
    return transform_c ? 0 : -2;
}
"#;

#[test]
fn a_plugin_can_set_define_and_read_signals() {
    use crate::signal::{Signal, Signals};

    let workspace = Workspace::new("rules");
    let library = workspace.compile("rules", RULES, &["ABI=MIRA_ABI_VERSION"]);
    let mut app = app();
    app.world.resource_mut::<Signals>().set("host.limit", 4.0);
    app.world
        .resource_mut::<Signals>()
        .set("host.allowed", true);
    let entity = app.world.spawn(Transform::IDENTITY);
    app.load_native_plugin(&library).unwrap();

    // Frame n: the plugin sets its facts; frame n + 1: the graph has them; so the rule
    // `c.go` (frames >= 4, and allowed) is first true on frame 5, and `act` moves from then.
    for _ in 0..4 {
        app.update();
    }
    let signals = app.world.resource::<Signals>();
    assert_eq!(
        signals.get("c.frames"),
        Some(Signal::Number(3.0)),
        "as of the last update"
    );
    assert!(signals.is_true("c.odd") && !signals.is_true("c.late"));
    assert!(signals.get("c.bad").is_none());
    assert_eq!(position(&app, entity).x, 0.0);
    for _ in 0..3 {
        app.update();
    }
    assert!(app.world.resource::<Signals>().is_true("c.go"));
    assert_eq!(position(&app, entity).x, 3.0);

    // The host changes its mind, and the plugin's rule follows at once.
    app.world
        .resource_mut::<Signals>()
        .set("host.allowed", false);
    app.update();
    app.update();
    assert_eq!(position(&app, entity).x, 3.0);
    // The plugin's rules are data like any other: seen in the graph, and rewirable.
    let graph = app.world.resource::<Signals>().graph();
    let go = graph.iter().find(|node| node.name == "c.go").unwrap();
    assert_eq!((go.kind.as_str(), go.inputs.len()), ("and", 2));
    assert!(graph.iter().all(|node| node.problem.is_none()));
}

/// A plugin whose two systems must run in an order other than the one they were added in,
/// and which looks at the world through an orthographic camera.
const ORDERED: &str = r#"
static MiraComponent transform_c;
static int32_t *made;

static void add(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[1];
    while (api->query_next(s, &e, found)) ((MiraTransform *)found[0])->translation[0] += 1;
}

static void twice(MiraSystem *s, void *user) {
    MiraEntity e;
    void *found[1];
    while (api->query_next(s, &e, found)) ((MiraTransform *)found[0])->translation[0] *= 2;
}

static void view(MiraSystem *s, void *user) {
    if (*made) return;
    *made = 1;
    api->set_camera_orthographic(s, api->spawn(s), 40.0f, 0.5f, 300.0f, 1);
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    made = api->state(app, MIRA_STR("ordered.made"), sizeof(int32_t), _Alignof(int32_t));
    MiraTerm moved[] = {{transform_c, MIRA_WRITE}};
    MiraSystemDesc systems[] = {
        {MIRA_STR("add"), MIRA_STAGE_UPDATE, 0, add, NULL, moved, 1},
        {MIRA_STR("twice"), MIRA_STAGE_UPDATE, 0, twice, NULL, moved, 1},
        {MIRA_STR("view"), MIRA_STAGE_UPDATE, 0, view, NULL, NULL, 0},
    };
    for (int i = 0; i < 3; i++)
        if (api->system_add(app, &systems[i]) != 0) return -3;
#ifdef TWICE_FIRST
    if (api->system_order(app, MIRA_STR("twice"), MIRA_BEFORE, MIRA_STR("add")) != 0) return -4;
#endif
    /* Something that isn't there to be ordered against is no error; a system that isn't
     * this plugin's to order is. */
    if (api->system_order(app, MIRA_STR("add"), MIRA_AFTER, MIRA_STR("some.other::system")) != 0)
        return -5;
    if (api->system_order(app, MIRA_STR("nothing"), MIRA_AFTER, MIRA_STR("add")) == 0) return -6;
    return transform_c ? 0 : -2;
}
"#;

#[test]
fn a_plugin_orders_its_systems_and_sets_an_orthographic_camera() {
    use crate::render::Camera;

    let workspace = Workspace::new("ordered");
    let library = workspace.compile("ordered", ORDERED, &["ABI=MIRA_ABI_VERSION", "TWICE_FIRST"]);
    let mut app = app();
    let entity = app.world.spawn(Transform::from_xyz(1.0, 0.0, 0.0));
    app.load_native_plugin(&library).unwrap();
    app.update();
    app.update();
    // Doubled, then one added, twice over: not the order they were added in.
    assert_eq!(position(&app, entity).x, 7.0);
    let names: Vec<String> = app
        .systems(crate::app::Stage::Update)
        .into_iter()
        .map(|system| system.name)
        .filter(|name| name.starts_with("ordered::"))
        .collect();
    assert_eq!(names, ["ordered::twice", "ordered::add", "ordered::view"]);
    let camera = app
        .world
        .query::<&Camera>()
        .iter()
        .next()
        .copied()
        .expect("the plugin made a camera");
    assert_eq!(
        (camera.orthographic_height, camera.near, camera.far),
        (Some(40.0), 0.5, 300.0)
    );

    // Rebuilt without the constraint, the systems go back to the order they are added in.
    workspace.compile("ordered", ORDERED, &["ABI=MIRA_ABI_VERSION"]);
    assert_eq!(app.reload_native_plugins(), 1);
    app.update();
    assert_eq!(position(&app, entity).x, 16.0, "one added, then doubled");
}

#[test]
fn the_frame_loop_reloads_a_changed_plugin_once_it_settles() {
    let workspace = Workspace::new("watch");
    let library = workspace.compile("counter", COUNTER, &["ABI=MIRA_ABI_VERSION", "STEP=1.0f"]);
    let mut app = app();
    let entity = app.world.spawn(Transform::IDENTITY);
    app.load_native_plugin(&library).unwrap();
    app.native_plugins().check_interval = std::time::Duration::ZERO;
    app.update();
    assert_eq!(position(&app, entity).x, 1.0);

    workspace.compile("counter", COUNTER, &["ABI=MIRA_ABI_VERSION", "STEP=100.0f"]);
    app.update(); // sees the change, waits to see if the file is still being written
    assert_eq!(position(&app, entity).x, 2.0);
    app.update(); // unchanged since last look: reloads, then runs the new code
    assert_eq!(position(&app, entity).x, 102.0);
}

#[test]
fn a_broken_rebuild_leaves_the_old_version_running() {
    let workspace = Workspace::new("broken");
    let library = workspace.compile("counter", COUNTER, &["ABI=MIRA_ABI_VERSION", "STEP=1.0f"]);
    let mut app = app();
    let entity = app.world.spawn(Transform::IDENTITY);
    app.load_native_plugin(&library).unwrap();
    app.update();

    std::fs::write(&library, b"this is not a shared library").unwrap();
    assert_eq!(app.reload_native_plugins(), 0);
    app.update();
    assert_eq!(
        position(&app, entity).x,
        2.0,
        "the old code is still stepping"
    );

    // A good build afterwards is picked up.
    workspace.compile("counter", COUNTER, &["ABI=MIRA_ABI_VERSION", "STEP=5.0f"]);
    assert_eq!(app.reload_native_plugins(), 1);
    app.update();
    assert_eq!(position(&app, entity).x, 7.0);
}

#[test]
fn unusable_plugins_are_refused() {
    let workspace = Workspace::new("refused");
    let mut app = app();

    let missing = app.load_native_plugin(workspace.library("nowhere"));
    assert!(missing.is_err());

    let old = workspace.compile("old", COUNTER, &["ABI=999", "STEP=1.0f"]);
    let err = app.load_native_plugin(&old).err().unwrap();
    assert!(format!("{err:#}").contains("version 999"), "{err:#}");

    let conflicting = workspace.compile("conflicting", CONFLICTING, &["ABI=MIRA_ABI_VERSION"]);
    assert!(app.load_native_plugin(&conflicting).is_err());

    // None of that left anything behind.
    app.world.spawn(Transform::IDENTITY);
    app.update();
    assert_eq!(app.native_plugins().loaded().count(), 0);
}

/// Builds one of the workspace's Rust example plugins and says where it is.
fn build_rust_plugin(name: &str) -> PathBuf {
    // Built into its own directory: the outer `cargo test` may hold the lock on the main one.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let target = root.join("target").join("plugin-tests");
    let status = Command::new(env!("CARGO"))
        .args(["build", "-p", name, "--manifest-path"])
        .arg(root.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success(), "building the {name} plugin failed");
    target.join("debug").join(library_file_name(name))
}

/// The Rust bindings, through the real example plugin.
#[test]
fn the_rust_example_plugin_loads() {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Cell {
        x: f32,
        z: f32,
    }
    impl crate::ecs::Component for Cell {}

    let library = build_rust_plugin("wave");

    let mut app = app();
    app.world.export_component::<Cell>("demo.Cell");
    let entity = app
        .world
        .spawn((Transform::IDENTITY, Cell { x: 1.0, z: 2.0 }));
    app.load_native_plugin(library).unwrap();
    app.world
        .resource_mut::<crate::time::Time>()
        .advance_by(std::time::Duration::from_millis(250));
    app.update();
    app.update();

    let rider = app.world.named_component_id("wave.Rider").unwrap();
    let key = app.world.named_component(rider).unwrap().key;
    assert!(app.world.erased_storage(key).unwrap().contains(entity));
    let y = position(&app, entity).y;
    assert!(y != 0.0 && y.abs() <= 1.0, "the wave moved it to y = {y}");
}

#[test]
fn a_plugin_can_read_input_draw_things_and_run_two_queries() {
    use crate::{
        assets::Assets,
        input::{ButtonInput, InputPlugin, KeyCode, Mouse, MouseButton},
        render::{Material, Mesh, Mesh3d},
    };

    let workspace = Workspace::new("game");
    let library = workspace.compile("game", GAME, &["ABI=MIRA_ABI_VERSION"]);
    let mut app = app();
    app.add_plugins(InputPlugin).init_resource::<Assets<Mesh>>();
    let rock = app.world.spawn(Transform::from_xyz(5.0, 0.0, 0.0));
    app.load_native_plugin(&library).unwrap();
    app.update();

    // The startup system made two meshes and one visible entity.
    assert_eq!(app.world.resource::<Assets<Mesh>>().len(), 2);
    let players = app.world.query::<(Entity, &Mesh3d, &Material)>();
    let (player, _, material) = players.single();
    assert_eq!(material.color.to_array(), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(material.roughness, 0.5);
    // Nothing is pressed yet; the two-query system marked the rock, and only the rock.
    assert_eq!(position(&app, player), Vec3::ZERO);
    assert_eq!(position(&app, rock), Vec3::new(5.0, 0.0, 1.0));

    let keys = app.world.resource_mut::<ButtonInput<KeyCode>>();
    keys.press(KeyCode::KeyD);
    keys.press(KeyCode::Space);
    app.world.resource_mut::<Mouse>().delta = glam::Vec2::new(0.25, 9.0);
    app.update();
    app.update();
    // D is held for both frames; SPACE only counts on the frame it went down.
    assert_eq!(position(&app, player), Vec3::new(2.0, 1.0, 0.0));
    assert_eq!(app.world.get::<Transform>(player).unwrap().scale.x, 1.25);
    assert_eq!(position(&app, rock).z, 3.0);

    app.world
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::KeyD);
    app.world
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(MouseButton::Right);
    app.update();
    assert_eq!(position(&app, player), Vec3::new(2.0, -100.0, 0.0));
}

/// The one value of a runtime-defined component that exists, as `T`.
fn only<T: Copy>(app: &App, component: &str) -> (Entity, T) {
    let id = app.world.named_component_id(component).unwrap();
    let storage = app
        .world
        .erased_storage(app.world.named_component(id).unwrap().key)
        .unwrap();
    let [entity] = storage.entities() else {
        panic!("expected exactly one `{component}`");
    };
    // SAFETY: nothing else is using the world, and the test names the component's real type.
    (*entity, unsafe {
        *storage.value_ptr(*entity).unwrap().cast::<T>()
    })
}

#[test]
fn a_plugin_can_own_the_scene_use_physics_and_talk_to_another_plugin() {
    let workspace = Workspace::new("scene");
    let scene = workspace.compile("scene", SCENE, &["ABI=MIRA_ABI_VERSION"]);
    play_the_scene(&workspace, |app| {
        app.load_native_plugin(&scene).unwrap();
    });
}

/// The same, with the scene plugin in Idyll; and the mesh and material it gives the ground.
#[test]
fn an_idyll_plugin_can_own_the_scene_use_physics_and_talk_to_another_plugin() {
    use crate::{assets::Assets, render::{Material, Mesh, Mesh3d}};
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("idyll-scene");
    let scripts = workspace.dir.join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join("Scene.idl"), IDYLL_SCENE).unwrap();
    let mut app = play_the_scene(&workspace, |app| {
        app.init_resource::<Assets<Mesh>>();
        app.load_scripts(&scripts).unwrap();
        assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    });
    let (mesh, material) = app.world.query::<(&Mesh3d, &Material)>().iter().map(|(mesh, material)| (*mesh, *material)).next().expect("the ground has a mesh and a material");
    assert_eq!(app.world.resource::<Assets<Mesh>>().get(mesh.0).map(|mesh| mesh.vertices.len()), Some(3), "the triangle");
    assert_eq!((material.color.b, material.emissive.g, material.roughness, material.metallic), (0.6, 0.5, 0.3, 1.0));
}

/// Plays the scene plugin, loaded by load_scene, with the listener beside it, and checks
/// what it did.
fn play_the_scene(workspace: &Workspace, load_scene: impl FnOnce(&mut App)) -> App {
    use crate::{
        input::{ButtonInput, InputPlugin, KeyCode},
        physics::PhysicsPlugin,
        render::{AmbientLight, Camera, DirectionalLight},
        time::Time,
    };
    use std::time::Duration;

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct Report {
        contacts: i32,
        speed: f32,
        ray: f32,
        ticks_sent: i32,
    }

    let listener = workspace.compile("listener", LISTENER, &["ABI=MIRA_ABI_VERSION"]);

    let mut app = app();
    app.add_plugins(InputPlugin).add_plugins(PhysicsPlugin);
    app.world
        .resource_mut::<Time>()
        .set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
    load_scene(&mut app);
    app.load_native_plugin(&listener).unwrap();
    for _ in 0..180 {
        app.update();
    }

    // The scene the plugin set up.
    let camera = *app.world.query::<&Camera>().single();
    assert_eq!((camera.fov_y, camera.near, camera.active), (1.0, 0.5, true));
    let sun = *app.world.query::<&DirectionalLight>().single();
    assert_eq!((sun.intensity, sun.shadows), (4.0, false));
    assert_eq!(sun.color.to_array(), [1.0, 0.5, 0.25, 1.0]);
    let ambient = app.world.resource::<AmbientLight>();
    assert_eq!((ambient.intensity, ambient.color.b), (0.7, 0.3));

    // Physics: the ball fell five metres and came to rest on the ground, and the plugin saw
    // it happen through contact events, its velocity, and a ray cast from above.
    let (ball, report) = only::<Report>(&app, "test.Report");
    let height = position(&app, ball).y;
    assert!(
        (height - 0.5).abs() < 0.05,
        "the ball rests on the ground: y = {height}"
    );
    assert!(report.contacts > 0, "{report:?}");
    assert!(report.speed.abs() < 0.2, "{report:?}");
    assert!((report.ray - 9.0).abs() < 0.1, "{report:?}");

    // Events: the other plugin heard every tick, once each.
    assert_eq!(report.ticks_sent, 180);
    let (_, heard) = only::<[i32; 2]>(&app, "test.Heard");
    assert_eq!(heard, [180, (0..180).sum()]);

    // An impulse, on a key press.
    app.world
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Enter);
    for _ in 0..10 {
        app.update();
    }
    assert!(position(&app, ball).y > 1.0, "the ball was knocked upward");
    app
}

/// An app with what a plugin needs to load files, rooted at a folder with a picture and a
/// model in it.
fn app_with_assets(workspace: &Workspace) -> App {
    use crate::{
        asset_server::AssetServer,
        assets::Assets,
        render::{Image, Material, Mesh, Mesh3d},
    };
    image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]))
        .save(workspace.dir.join("tile.png"))
        .unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("res/paris/models/animals/hen_white.glb"),
        workspace.dir.join("hen.glb"),
    )
    .unwrap();
    // A prefab: a camp of two tents.
    let mut camp = World::new();
    camp.spawn(Transform::from_xyz(-1.0, 0.0, 0.0));
    camp.spawn(Transform::from_xyz(1.0, 0.0, 0.0));
    let mut transforms = crate::reflect::TypeRegistry::default();
    transforms.register::<Transform>();
    crate::reflect::Scene::capture(&camp, &transforms)
        .save(workspace.dir.join("camp.json"))
        .unwrap();
    let mut app = app();
    app.add_plugins(crate::input::InputPlugin)
        .add_plugins(crate::prefab::PrefabPlugin);
    app.insert_resource(AssetServer::new(&workspace.dir))
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<Image>>()
        .register_type::<Mesh3d>()
        .register_type::<Material>();
    app
}

#[test]
fn a_described_plugin_component_can_be_inspected_saved_and_loaded() {
    use crate::{
        asset_server::AssetServer,
        assets::Assets,
        reflect::{Scene, Schema, TypeRegistry, Value},
        render::{Image, Material, Mesh3d},
        transform::Parent,
    };

    let workspace = Workspace::new("inventory");
    let library = workspace.compile("inventory", INVENTORY, &["ABI=MIRA_ABI_VERSION"]);
    let mut app = app_with_assets(&workspace);
    app.load_native_plugin(&library).unwrap();
    app.update();
    app.update();

    // The engine knows the shape of a component it has no type for.
    let registry = app.world.resource::<TypeRegistry>();
    let item_type = registry
        .get("inv.Item")
        .expect("the plugin described its component");
    let Schema::Struct { fields, .. } = (item_type.schema)() else {
        panic!("a described component is a struct");
    };
    let Schema::Fields(fields) = *fields else {
        panic!("with fields");
    };
    let names: Vec<_> = fields.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["weight", "count", "rare", "owner", "tint"]);
    assert_eq!(fields[4].1, Schema::Array(Box::new(Schema::Float), 3));

    // And its values, by name.
    let sword = (item_type.entities)(&app.world)[0];
    let item = (item_type.get)(&app.world, sword).unwrap();
    assert_eq!(item.field("weight"), Some(&Value::Float(2.5)));
    assert_eq!(item.field("count"), Some(&Value::Int(3)));
    assert_eq!(item.field("rare"), Some(&Value::Bool(true)));
    let Some(&Value::Entity(owner)) = item.field("owner") else {
        panic!("the owner is an entity");
    };
    assert!(app.world.contains_entity(Entity::from_bits(owner)));
    assert_eq!(
        position(&app, sword).x,
        7.5,
        "the plugin shows weight times count"
    );

    // An inspector edits it, and the plugin acts on the new value.
    let mut edited = item.clone();
    edited.set_path("count", Value::Int(10));
    app.world
        .resource_scope(|world, registry: &mut TypeRegistry| {
            (registry.get("inv.Item").unwrap().insert)(world, sword, &edited).unwrap();
            let bad = Value::Map(vec![("count".into(), Value::Text("many".into()))]);
            assert!((registry.get("inv.Item").unwrap().insert)(world, sword, &bad).is_err());
        });
    app.update();
    assert_eq!(position(&app, sword).x, 25.0);

    // Files: the image it loaded by name, and the model it spawned as a parent with parts.
    app.world.resource_scope(|world, server: &mut AssetServer| {
        server.wait(world.resource_mut::<Assets<Image>>());
    });
    let texture = app
        .world
        .get::<Material>(sword)
        .unwrap()
        .base_color_texture
        .unwrap();
    let server = app.world.resource::<AssetServer>();
    assert_eq!(server.name_of(texture), Some("tile.png"));
    assert_eq!(
        server.name_of(app.world.get::<Mesh3d>(sword).unwrap().0),
        Some("shape:cube:1")
    );
    assert_eq!(
        app.world
            .resource::<Assets<Image>>()
            .get(texture)
            .unwrap()
            .data[..4],
        [10, 20, 30, 255]
    );
    let parts: Vec<Entity> = app
        .world
        .query::<(Entity, &Parent, &Mesh3d)>()
        .iter()
        .map(|(e, ..)| e)
        .collect();
    assert!(
        !parts.is_empty(),
        "the model's parts hang off the entity the plugin was given"
    );
    let root = app.world.get::<Parent>(parts[0]).unwrap().0;
    assert_eq!(position(&app, root).x, 5.0);

    // A prefab: the instance the plugin asked for, with the file's two entities below it.
    let (camp, tents) = app
        .world
        .query::<(Entity, &crate::prefab::PrefabInstance)>()
        .iter()
        .map(|(entity, instance)| (entity, instance.entities().to_vec()))
        .next()
        .expect("the plugin spawned a prefab instance");
    assert_eq!(position(&app, camp).x, 5.0);
    assert_eq!(tents.len(), 2);
    assert!(tents
        .iter()
        .all(|&tent| app.world.get::<Parent>(tent) == Some(&Parent(camp))));

    // Hierarchy: the lantern the plugin hung on the owner is placed relative to it.
    let owner_entity = Entity::from_bits(owner);
    let lantern = app
        .world
        .query::<(Entity, &Parent)>()
        .iter()
        .find(|(_, parent)| parent.0 == owner_entity)
        .map(|(entity, _)| entity)
        .expect("the lantern is the owner's child");
    app.world
        .get_mut::<Transform>(owner_entity)
        .unwrap()
        .translation
        .x = 3.0;
    app.update();
    let lantern_at = app
        .world
        .get::<crate::transform::GlobalTransform>(lantern)
        .unwrap()
        .translation();
    assert_eq!(lantern_at, Vec3::new(3.0, 2.0, 0.0));

    // The whole thing saved, and loaded into another run of the same game.
    let text = Scene::capture(&app.world, app.world.resource::<TypeRegistry>()).to_json();
    assert!(text.contains("\"inv.Item\""), "{text}");
    let other_workspace = Workspace::new("inventory-again");
    let mut other = app_with_assets(&other_workspace);
    other.load_native_plugin(&library).unwrap();
    other.update();
    let spawned = other
        .world
        .resource_scope(|world, registry: &mut TypeRegistry| {
            Scene::from_json(&text).unwrap().spawn(world, registry)
        });
    assert!(spawned.skipped.is_empty(), "{:?}", spawned.skipped);
    let registry = other.world.resource::<TypeRegistry>();
    let item_type = registry.get("inv.Item").unwrap();
    let loaded: Vec<Entity> = (item_type.entities)(&other.world)
        .into_iter()
        .filter(|e| spawned.entities.contains(e))
        .collect();
    let [loaded_sword] = loaded[..] else {
        panic!("one item came from the scene");
    };
    let item = (item_type.get)(&other.world, loaded_sword).unwrap();
    assert_eq!(
        item.field("count"),
        Some(&Value::Int(10)),
        "the edited value was saved"
    );
    assert_eq!(
        item.field("tint"),
        Some(&Value::List(vec![
            Value::Float(0.1f32 as f64),
            Value::Float(0.2f32 as f64),
            Value::Float(0.3f32 as f64)
        ]))
    );
    let Some(&Value::Entity(new_owner)) = item.field("owner") else {
        panic!("the owner is an entity");
    };
    assert_ne!(new_owner, owner);
    assert!(
        spawned.entities.contains(&Entity::from_bits(new_owner)),
        "it points at the loaded owner"
    );

    // Despawning the model's root takes its parts with it.
    assert!(app.world.contains_entity(root));
    app.world
        .resource_mut::<crate::input::ButtonInput<crate::input::KeyCode>>()
        .press(crate::input::KeyCode::Backspace);
    app.update();
    assert!(!app.world.contains_entity(root));
    assert!(parts.iter().all(|part| !app.world.contains_entity(*part)));
}

/// Makes sounds, plays one, gives one to an entity, and says what it found, as signals.
const NOISY: &str = r#"
static MiraComponent transform_c;
static int32_t *frames;
static MiraVoice *note;

static void say(MiraSystem *s, const char *name, size_t len, uint32_t value) {
    api->signal_set(s, name, len, (double)value, 1);
}

static void setup(MiraSystem *s, void *user) {
    MiraTransform here = {{3, 0, 0}, 0, {0, 0, 0, 1}, {1, 1, 1}, 0};
    MiraSound tone = api->sound_tone(s, 440.0f, 0.5f);
    say(s, MIRA_STR("noisy.same"), tone != 0 && tone == api->sound_tone(s, 440.0f, 0.5f) && tone != api->sound_tone(s, 220.0f, 0.5f));
    say(s, MIRA_STR("noisy.missing"), api->sound_load(s, MIRA_STR("no/such/sound.wav")) == 0);
    *note = api->sound_play(s, tone, 0.5f, 0.0f, 1.0f, 1);
    say(s, MIRA_STR("noisy.began"), api->sound_playing(s, *note));

    MiraEntity hummer = api->spawn(s);
    api->insert(s, hummer, transform_c, &here);
    api->set_sound_source(s, hummer, tone, 0.6f, 12.0f, 1);
    MiraEntity ears = api->spawn(s);
    here.translation[0] = 0;
    api->insert(s, ears, transform_c, &here);
    api->set_listener(s, ears);
    api->set_master_volume(s, 0.25f);
}

static void later(MiraSystem *s, void *user) {
    *frames += 1;
    if (*frames == 3) api->sound_stop(s, *note);
    say(s, MIRA_STR("noisy.playing"), api->sound_playing(s, *note));
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    frames = api->state(app, MIRA_STR("noisy.frames"), sizeof(int32_t), _Alignof(int32_t));
    note = api->state(app, MIRA_STR("noisy.note"), sizeof(MiraVoice), _Alignof(MiraVoice));
    MiraSystemDesc systems[] = {
        {MIRA_STR("setup"), MIRA_STAGE_STARTUP, 0, setup, NULL, NULL, 0},
        {MIRA_STR("later"), MIRA_STAGE_UPDATE, 0, later, NULL, NULL, 0},
    };
    for (int i = 0; i < 2; i++)
        if (api->system_add(app, &systems[i]) != 0) return -1;
    return 0;
}
"#;

#[test]
fn a_plugin_makes_sounds_plays_them_and_puts_them_in_the_world() {
    use crate::audio::{Audio, AudioListener, AudioSource, SilentAudioPlugin};
    let workspace = Workspace::new("noisy");
    let library = workspace.compile("noisy", NOISY, &["ABI=MIRA_ABI_VERSION"]);
    let mut app = app();
    app.add_plugins(SilentAudioPlugin);
    app.load_native_plugin(&library).unwrap();
    let said = |app: &App, what: &str| app.world.resource::<crate::signal::Signals>().number(what);
    app.update();
    app.update();
    // The same numbers give the same tone, a file that is not there gives none, and what
    // was played is playing.
    for what in ["noisy.same", "noisy.missing", "noisy.began", "noisy.playing"] {
        assert_eq!(said(&app, what), 1.0, "{what}");
    }
    // The note that goes round, and the hummer's sound once it was heard to be there.
    assert_eq!(app.world.resource::<Audio>().playing(), 2);
    assert_eq!(app.world.resource::<Audio>().master_volume(), 0.25);
    assert_eq!(app.world.query::<&AudioSource>().iter().count(), 1);
    assert_eq!(app.world.query::<&AudioListener>().iter().count(), 1);
    // Stopped on the plugin's third frame: it plays no longer, and the hummer still does.
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(said(&app, "noisy.playing"), 0.0);
    assert_eq!(app.world.resource::<Audio>().playing(), 1);
}

/// Makes its own picture and sound, sets the look and the input it wants, and keeps a file:
/// what a game drawn and heard from code, as Tail Lights is, needs of the engine. What it
/// found it says as signals.
const MAKER: &str = r#"
static MiraComponent transform_c;
static int32_t *presses;

static void say(MiraSystem *s, const char *name, size_t len, double value) {
    api->signal_set(s, name, len, value, 1);
}

#define GAME "mira plugin test maker"

static void setup(MiraSystem *s, void *user) {
    /* Red, green, a clear blue, and a half-seen white. */
    uint8_t pixels[16] = {255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 0, 255, 255, 255, 128};
    MiraImage tile = api->image_create(s, MIRA_STR("maker.tile"), 2, 2, pixels, MIRA_IMAGE_PIXELATED);
    say(s, MIRA_STR("maker.same_image"), tile != 0 && tile == api->image_create(s, MIRA_STR("maker.tile"), 2, 2, pixels, MIRA_IMAGE_PIXELATED));
    say(s, MIRA_STR("maker.no_pixels"), api->image_create(s, MIRA_STR("maker.none"), 0, 0, NULL, 0) == 0);

    MiraTransform here = {{0, 0, 0}, 0, {0, 0, 0, 1}, {1, 1, 1}, 0};
    MiraEntity sprite = api->spawn(s);
    api->insert(s, sprite, transform_c, &here);
    api->set_mesh(s, sprite, api->mesh_shape(s, MIRA_SHAPE_PLANE, 1.0f));
    api->set_textures(s, sprite, tile, 0, 0);
    api->set_alpha_cutoff(s, sprite, 0.5f);

    /* A tenth of a second of a rising saw. */
    static float samples[4800];
    for (int i = 0; i < 4800; i++) samples[i] = (float)(i % 100) / 50.0f - 1.0f;
    MiraSound buzz = api->sound_create(s, MIRA_STR("maker.buzz"), 48000, 1, samples, 4800);
    say(s, MIRA_STR("maker.same_sound"), buzz != 0 && buzz == api->sound_create(s, MIRA_STR("maker.buzz"), 48000, 1, samples, 4800));
    say(s, MIRA_STR("maker.three_channels"), api->sound_create(s, MIRA_STR("maker.odd"), 48000, 3, samples, 4800) == 0);
    say(s, MIRA_STR("maker.playing"), api->sound_playing(s, api->sound_play(s, buzz, 0.5f, 0.0f, 1.0f, 1)));

    const char *best = "road 3 260";
    say(s, MIRA_STR("maker.wrote"), api->file_write(s, MIRA_STR(GAME), MIRA_STR("best.txt"), (const uint8_t *)best, 10) == 0);
    char back[4] = {0};
    say(s, MIRA_STR("maker.read_length"), (double)api->file_read(s, MIRA_STR(GAME), MIRA_STR("best.txt"), (uint8_t *)back, 4));
    say(s, MIRA_STR("maker.read_start"), back[0] == 'r' && back[3] == 'd');
    say(s, MIRA_STR("maker.missing"), api->file_read(s, MIRA_STR(GAME), MIRA_STR("nothing.txt"), NULL, 0) == -1);
    say(s, MIRA_STR("maker.kept_in"), api->file_write(s, MIRA_STR(GAME), MIRA_STR("../out.txt"), (const uint8_t *)best, 10) == -1);
}

static void play(MiraSystem *s, void *user) {
    uint32_t up = api->action_state(s, MIRA_STR("up"));
    if (up & MIRA_ACTION_PRESSED) *presses += 1;
    say(s, MIRA_STR("maker.presses"), *presses);
    say(s, MIRA_STR("maker.up_held"), (up & MIRA_ACTION_DOWN) != 0);
    say(s, MIRA_STR("maker.across"), api->action_value(s, MIRA_STR("across")));
    float at[3] = {0, 0, 0};
    say(s, MIRA_STR("maker.pointer"), api->pointer_on_ground(s, 0.5f, at));
    say(s, MIRA_STR("maker.pointer_x"), at[0]);
    say(s, MIRA_STR("maker.pointer_z"), at[2]);
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    presses = api->state(app, MIRA_STR("maker.presses"), sizeof(int32_t), _Alignof(int32_t));
    /* The flat look, and fingers that a mouse can stand for. */
    if (api->setting(app, MIRA_STR("view_mode"), MIRA_VIEW_UNLIT) != 0) return -2;
    if (api->setting(app, MIRA_STR("ray_tracing"), 0) != 0) return -2;
    if (api->setting(app, MIRA_STR("bloom"), 0) != 0 || api->setting(app, MIRA_STR("taa"), 0) != 0) return -2;
    if (api->setting(app, MIRA_STR("mouse_as_finger"), 1) != 0) return -2;
    if (api->setting(app, MIRA_STR("no_such_setting"), 1) != -1) return -3;
    if (api->setting(app, MIRA_STR("view_mode"), 9) != -1) return -3;
    if (api->action_bind(app, MIRA_STR("up"), MIRA_STR("KeyW")) != 0) return -4;
    if (api->action_bind(app, MIRA_STR("up"), MIRA_STR("SwipeUp")) != 0) return -4;
    if (api->action_bind(app, MIRA_STR("up"), MIRA_STR("Tap")) != 0) return -4;
    if (api->action_bind(app, MIRA_STR("up"), MIRA_STR("NoSuchKey")) != -1) return -5;
    if (api->action_bind_axis(app, MIRA_STR("across"), MIRA_STR("KeyA"), MIRA_STR("KeyD")) != 0) return -4;
    MiraSystemDesc systems[] = {
        {MIRA_STR("setup"), MIRA_STAGE_STARTUP, 0, setup, NULL, NULL, 0},
        {MIRA_STR("play"), MIRA_STAGE_UPDATE, 0, play, NULL, NULL, 0},
    };
    for (int i = 0; i < 2; i++)
        if (api->system_add(app, &systems[i]) != 0) return -1;
    return 0;
}
"#;

#[test]
fn a_plugin_makes_pictures_and_sounds_sets_the_look_binds_actions_and_keeps_a_file() {
    let workspace = Workspace::new("maker");
    let library = workspace.compile("maker", MAKER, &["ABI=MIRA_ABI_VERSION"]);
    play_the_maker("mira plugin test maker", |app| {
        app.load_native_plugin(&library).unwrap();
    });
}

/// The same, written in Idyll with mira's bindings.
const IDYLL_MAKER: &str = r#"
use Mira as M
use Mira (Stage, Vec3)
use Std.Collections.List as L

game : String
game = "mira plugin test idyll maker"

say : M.System -> String -> Bool -> () ! Process
say sys name so = M.setSignalNumber sys name (if so then 1.0 else 0.0)

@export
mira_plugin_load : (api : Int) -> (app : Int) -> Int32 ! Process
mira_plugin_load api app = M.load api app (\p ->
  let transform = M.lookupComponent p "mira.Transform" in
  let presses = M.state p "maker.presses" 4 4 in
  let _ = M.keep p #[M.componentId transform, M.address presses] in
  -- The flat look, and fingers that a mouse can stand for.
  let looks = #[M.setting p "view_mode" M.viewUnlit, M.setting p "ray_tracing" 0.0, M.setting p "bloom" 0.0, M.setting p "taa" 0.0, M.setting p "mouse_as_finger" 1.0] in
  let wrong = #[M.setting p "no_such_setting" 1.0, M.setting p "view_mode" 9.0, M.bindAction p "up" "NoSuchKey"] in
  let bound = #[M.bindAction p "up" "KeyW", M.bindAction p "up" "SwipeUp", M.bindAction p "up" "Tap", M.bindAxis p "across" "KeyA" "KeyD"] in
  let added = #[M.addSystem p "setup" Stage.Startup "maker_setup" Nil, M.addSystem p "play" Stage.Update "maker_play" Nil] in
  if L.any (\n -> n != 0) looks then 0 - 2
  else if L.any (\n -> n != 0 - 1) wrong then 0 - 3
  else if L.any (\n -> n != 0) bound then 0 - 4
  else if L.all (\n -> n == 0) added then 0 else 0 - 1)

-- A tenth of a second of a rising saw.
saw : Int -> List Float
saw i = if i < 4800 then (toFloat (i % 100) / 50.0 - 1.0) :: saw (i + 1) else Nil

-- Whether a file read is the text written.
readBack : Maybe String -> Bool
readBack (Just text) = text == "road 3 260"
readBack Nothing = False

isNothing : Maybe String -> Bool
isNothing (Just text) = False
isNothing Nothing = True

@export
maker_setup : (s : Int) -> (user : Int) -> () ! Process
maker_setup s user =
  let sys = M.system s user in
  -- Red, green, a clear blue, and a half-seen white.
  let pixels = #[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 0, 255, 255, 255, 128] in
  let tile = M.createImage sys "maker.tile" 2 2 pixels M.imagePixelated in
  let _ = say sys "maker.same_image" (M.imageId tile != 0 and M.imageId tile == M.imageId (M.createImage sys "maker.tile" 2 2 pixels M.imagePixelated)) in
  let _ = say sys "maker.no_pixels" (M.imageId (M.createImage sys "maker.none" 0 0 Nil 0) == 0) in
  let sprite = M.spawn sys in
  let _ = M.insertAt sys sprite (M.keptComponent sys 0) (Vec3.Vec3 0.0 0.0 0.0) in
  let _ = M.setMesh sys sprite (M.meshPlane sys 1.0) in
  let _ = M.setTextures sys sprite tile M.noImage M.noImage in
  let _ = M.setAlphaCutoff sys sprite 0.5 in
  let samples = saw 0 in
  let buzz = M.createSound sys "maker.buzz" 48000 1 samples in
  let _ = say sys "maker.same_sound" (M.soundId buzz != 0 and M.soundId buzz == M.soundId (M.createSound sys "maker.buzz" 48000 1 samples)) in
  let _ = say sys "maker.three_channels" (M.soundId (M.createSound sys "maker.odd" 48000 3 samples) == 0) in
  let _ = say sys "maker.playing" (M.soundPlaying sys (M.playSoundWith sys buzz 0.5 0.0 1.0 True)) in
  let _ = say sys "maker.wrote" (M.writeGameText sys game "best.txt" "road 3 260") in
  let same = readBack (M.readGameText sys game "best.txt") in
  let _ = M.setSignalNumber sys "maker.read_length" (if same then 10.0 else 0.0) in
  let _ = say sys "maker.read_start" same in
  let _ = say sys "maker.missing" (isNothing (M.readGameText sys game "nothing.txt")) in
  say sys "maker.kept_in" (if M.writeGameText sys game "../out.txt" "road 3 260" then False else True)

@export
maker_play : (s : Int) -> (user : Int) -> () ! Process
maker_play s user =
  let sys = M.system s user in
  let presses = M.pointer (M.kept sys 1) in
  let _ = (if M.actionPressed sys "up" then M.writeInt32 presses (M.readInt32 presses + 1) else ()) in
  let _ = M.setSignalNumber sys "maker.presses" (toFloat (M.readInt32 presses)) in
  let _ = say sys "maker.up_held" (M.actionHeld sys "up") in
  let _ = M.setSignalNumber sys "maker.across" (M.actionValue sys "across") in
  pointed sys (M.pointerOnGround sys 0.5)

-- Where the pointer is on the ground, if it is.
pointed : M.System -> Maybe Vec3 -> () ! Process
pointed sys (Just (Vec3.Vec3 x y z)) =
  let _ = say sys "maker.pointer" True in
  let _ = M.setSignalNumber sys "maker.pointer_x" x in
  M.setSignalNumber sys "maker.pointer_z" z
pointed sys Nothing = say sys "maker.pointer" False
"#;

#[test]
fn an_idyll_script_makes_pictures_and_sounds_sets_the_look_binds_actions_and_keeps_a_file() {
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("idyll-maker");
    let scripts = workspace.dir.join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join("Maker.idl"), IDYLL_MAKER).unwrap();
    play_the_maker("mira plugin test idyll maker", |app| {
        app.load_scripts(&scripts).unwrap();
        assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    });
}

/// Loads the maker plugin with `load` into an app with input, sound, meshes and images, and
/// checks what it did; `game` is the name its files are kept under.
fn play_the_maker(game: &str, load: impl FnOnce(&mut App)) {
    use crate::{
        actions::Binding,
        assets::Assets,
        audio::{Audio, SilentAudioPlugin, Sound},
        input::{InjectedInput, InputPlugin, KeyCode},
        render::{Image, Material, Mesh, PostProcess, RayTracingSettings, ViewMode},
        save::SaveGames,
        touch::{Swipe, Touches},
    };
    let kept = SaveGames::for_game(game).folder().to_path_buf();
    let _ = std::fs::remove_dir_all(&kept);
    let mut app = app();
    app.add_plugins(InputPlugin).add_plugins(SilentAudioPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    load(&mut app);

    // What it set as it loaded.
    assert_eq!(*app.world.resource::<ViewMode>(), ViewMode::Unlit);
    assert!(!app.world.resource::<RayTracingSettings>().enabled);
    let post = app.world.resource::<PostProcess>();
    assert_eq!((post.bloom, post.taa), (0.0, false));
    assert!(app.world.resource::<Touches>().mouse_too);
    let actions = app.world.resource::<crate::actions::Actions>();
    assert_eq!(actions.bindings("up"), [Binding::Key(KeyCode::KeyW), Binding::Swipe(Swipe::Up), Binding::Tap]);
    assert_eq!(actions.axis_bindings("across"), [(Binding::Key(KeyCode::KeyA), Binding::Key(KeyCode::KeyD))]);

    app.update();
    app.update();
    let said = |app: &App, what: &str| app.world.resource::<crate::signal::Signals>().number(what);
    for what in ["maker.same_image", "maker.no_pixels", "maker.same_sound", "maker.three_channels", "maker.playing", "maker.wrote", "maker.read_start", "maker.missing", "maker.kept_in"] {
        assert_eq!(said(&app, what), 1.0, "{what}");
    }
    assert_eq!(said(&app, "maker.read_length"), 10.0, "the whole file's length, though four bytes were asked for");
    assert_eq!(std::fs::read_to_string(kept.join("best.txt")).unwrap(), "road 3 260");
    assert!(!kept.parent().unwrap().join("out.txt").exists(), "nothing is written outside the game's folder");

    // The picture, on its sprite, cut out where it is clear.
    let (material, tile) = {
        let material = app.world.query::<&Material>().iter().copied().next().expect("the sprite's material");
        (material, material.base_color_texture.expect("the picture is on it"))
    };
    assert_eq!(material.alpha_cutoff, Some(0.5));
    let image = app.world.resource::<Assets<Image>>().get(tile).expect("the made picture").clone();
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(image.data[..8], [255, 0, 0, 255, 0, 255, 0, 255]);
    assert_eq!(app.world.resource::<Assets<Sound>>().len(), 1, "one sound however often asked for, and none of three channels");
    assert!(app.world.resource::<Audio>().playing() >= 1);

    // An action by any of its bindings, and an axis: what the plugin says of a frame, the
    // signals have the frame after.
    app.world.resource_mut::<InjectedInput>().tap(KeyCode::KeyW, 4);
    app.world.resource_mut::<InjectedInput>().tap(KeyCode::KeyD, 4);
    app.update();
    app.update();
    assert_eq!((said(&app, "maker.up_held"), said(&app, "maker.across")), (1.0, 1.0));
    for _ in 0..4 {
        app.update();
    }
    assert_eq!((said(&app, "maker.presses"), said(&app, "maker.up_held"), said(&app, "maker.across")), (1.0, 0.0, 0.0));

    // No pointer with no window or camera; and where a line of sight down from above meets
    // the level the plugin asked about.
    assert_eq!(said(&app, "maker.pointer"), 0.0);
    let down = (Vec3::new(1.5, 10.0, -2.0), Vec3::new(0.0, -2.0, 0.5));
    app.world.insert_resource(crate::render::PointerSight(Some(down)));
    app.update();
    app.update();
    let met = (said(&app, "maker.pointer"), said(&app, "maker.pointer_x"), said(&app, "maker.pointer_z"));
    assert_eq!(met, (1.0, 1.5, -2.0 + 9.5 / 2.0 * 0.5));
    let _ = std::fs::remove_dir_all(&kept);
}
/// What an Idyll script does with files and sounds, through mira's bindings: an image on a
/// cube, a model and a prefab, one entity found by itself, sounds loaded, played, stopped.
/// What it found it says as signals.
const IDYLL_FILES: &str = r#"
use Mira as M
use Mira (Stage, Term, Vec3, Key)

-- What is kept: the transform, then where the model, the note and the frames are kept.
@export
mira_plugin_load : (api : Int) -> (app : Int) -> Int32 ! Process
mira_plugin_load api app = M.load api app (\p ->
  let transform = M.lookupComponent p "mira.Transform" in
  let hen = M.state p "files.hen" 8 8 in
  let note = M.state p "files.note" 8 8 in
  let frames = M.state p "files.frames" 4 4 in
  let _ = M.keep p #[M.componentId transform, M.address hen, M.address note, M.address frames] in
  let setup = M.addSystem p "setup" Stage.Startup "files_setup" Nil in
  let later = M.addSystemWith p "later" Stage.Update "files_later" #[Nil, #[Term.Reads transform]] in
  if setup == 0 and later == 0 then 0 else 0 - 4)

say : M.System -> String -> Bool -> () ! Process
say sys name so = M.setSignalNumber sys name (if so then 1.0 else 0.0)

ones : Vec3
ones = Vec3.Vec3 1.0 1.0 1.0

@export
files_setup : (s : Int) -> (user : Int) -> () ! Process
files_setup s user =
  let sys = M.system s user in
  let transform = M.keptComponent sys 0 in
  let sword = M.spawn sys in
  let _ = M.insertAt sys sword transform (Vec3.Vec3 0.0 0.0 0.0) in
  let _ = M.setMesh sys sword (M.meshCube sys 1.0) in
  let tile = M.imageLoad sys "tile.png" in
  let _ = say sys "files.one_image" (M.imageId tile != 0 and M.imageId tile == M.imageId (M.imageLoad sys "tile.png")) in
  let _ = M.setTextures sys sword tile M.noImage M.noImage in
  let hen = M.spawnModel sys "hen.glb" (Vec3.Vec3 5.0 0.0 0.0) M.unturned ones in
  let _ = M.writeEntity (M.pointer (M.kept sys 1)) hen in
  let _ = M.spawnPrefab sys "camp.json" (Vec3.Vec3 5.0 0.0 0.0) M.unturned ones in
  let _ = say sys "files.missing_sound" (M.soundId (M.soundLoad sys "no/such/sound.wav") == 0) in
  let tone = M.soundTone sys 440.0 0.5 in
  let note = M.playSoundWith sys tone 0.5 0.0 1.0 True in
  let _ = M.writeInt64 (M.pointer (M.kept sys 2)) (M.voiceId note) in
  let _ = say sys "files.began" (M.soundPlaying sys note) in
  M.setMasterVolume sys 0.25

-- Where the model is across, once it is there.
henAt : M.System -> Maybe M.Ptr -> () ! Process
henAt sys (Just place) = M.setSignalNumber sys "files.hen_x" (M.readFloat32 place 0)
henAt sys Nothing = ()

@export
files_later : (s : Int) -> (user : Int) -> () ! Process
files_later s user =
  let sys = M.system s user in
  let frames = M.pointer (M.kept sys 3) in
  let n = M.readInt32 frames + 1 in
  let _ = M.writeInt32 frames n in
  let note = M.Voice.Voice (M.readInt64 (M.pointer (M.kept sys 2))) in
  let _ = (if n == 3 then M.stopSound sys note else ()) in
  let _ = say sys "files.playing" (M.soundPlaying sys note) in
  -- The model, found by itself in the system's second query, once it is there.
  let hen = M.readEntity (M.pointer (M.kept sys 1)) in
  let _ = henAt sys (M.getIn1 sys 1 hen) in
  if M.keyPressed sys Key.Backspace then M.despawnTree sys hen else ()
"#;

#[test]
fn an_idyll_script_loads_files_finds_an_entity_and_plays_and_stops_sounds() {
    use crate::{
        audio::{Audio, SilentAudioPlugin},
        input::{ButtonInput, KeyCode},
        render::{Material, Mesh3d},
        transform::Parent,
    };
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("idyll-files");
    let mut app = app_with_assets(&workspace);
    app.add_plugins(SilentAudioPlugin);
    let scripts = workspace.dir.join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join("Files.idl"), IDYLL_FILES).unwrap();
    app.load_scripts(&scripts).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    let said = |app: &App, what: &str| app.world.resource::<crate::signal::Signals>().number(what);
    for _ in 0..3 {
        app.update();
    }
    for what in ["files.one_image", "files.missing_sound", "files.began"] {
        assert_eq!(said(&app, what), 1.0, "{what}");
    }
    assert_eq!(said(&app, "files.hen_x"), 5.0, "the model, found by itself");
    assert_eq!(app.world.resource::<Audio>().master_volume(), 0.25);
    // The tile on the cube, the model's parts and the prefab's tents.
    let drawn: Vec<(Mesh3d, Material)> = app.world.query::<(&Mesh3d, &Material)>().iter().map(|(mesh, material)| (*mesh, *material)).collect();
    let server = app.world.resource::<crate::asset_server::AssetServer>();
    let on_the_cube = drawn.iter().find(|(mesh, _)| server.name_of(mesh.0) == Some("shape:cube:1")).and_then(|(_, material)| material.base_color_texture);
    assert_eq!(on_the_cube.and_then(|texture| server.name_of(texture)), Some("tile.png"), "the image is on the cube");
    let hen_parts = |app: &mut App| app.world.query::<(Entity, &Parent, &Mesh3d)>().iter().count();
    assert!(hen_parts(&mut app) > 0, "the model's parts");
    let tents = app.world.query::<&crate::prefab::PrefabInstance>().iter().map(|instance| instance.entities().len()).next();
    assert_eq!(tents, Some(2), "the prefab's two tents");
    // Stopped on the script's third frame: so it says, the frame after it stopped.
    for _ in 0..2 {
        app.update();
    }
    assert_eq!(said(&app, "files.playing"), 0.0);
    // And the model, with all its parts, cleared away on a key.
    app.world.resource_mut::<ButtonInput<KeyCode>>().press(KeyCode::Backspace);
    for _ in 0..2 {
        app.update();
    }
    assert_eq!(hen_parts(&mut app), 0, "the model and its parts are gone");
}

/// The counter (docs/BINDINGS.md) as an Idyll script, written with mira's Idyll bindings.
const IDYLL_COUNTER: &str = r#"
-- mira's counter plugin (docs/BINDINGS.md), written with mira's Idyll bindings.

use Mira as M
use Mira (Stage, Term, Vec3)

step : Float
step = STEP

@export
mira_plugin_load : (api : Int) -> (app : Int) -> Int32 ! Process
mira_plugin_load api app = M.load api app (\p ->
  let transform = M.lookupComponent p "mira.Transform" in
  let counter = M.registerComponent p "test.Counter" 4 4 in
  let loads = M.state p "test.loads" 4 4 in
  let _ = M.writeInt32 loads (M.readInt32 loads + 1) in
  let _ = M.keep p #[M.componentId transform, M.componentId counter, M.address loads] in
  let boot = M.addSystem p "boot" Stage.Startup "counter_boot" Nil in
  let adopt = M.addSystem p "adopt" Stage.Update "counter_adopt" #[Term.Having transform, Term.Lacking counter] in
  let stepping = M.addSystem p "step" Stage.Update "counter_step" #[Term.Writes transform, Term.Writes counter] in
  if M.componentId transform == 0 then 0 - 2 else if boot + adopt + stepping == 0 then 0 else 0 - 3)

-- An entity with a counter of 100.
@export
counter_boot : (s : Int) -> (user : Int) -> () ! Process
counter_boot s user =
  let sys = M.system s user in
  M.insertInt32 sys (M.spawn sys) (M.keptComponent sys 1) 100

-- Each entity with a transform and no counter is given one of 0.
@export
counter_adopt : (s : Int) -> (user : Int) -> () ! Process
counter_adopt s user =
  let sys = M.system s user in
  M.forEach0 sys (\e -> M.insertInt32 sys e (M.keptComponent sys 1) 0)

-- Each moves `step` along x, is put at the number of loads on z, and counts one more.
@export
counter_step : (s : Int) -> (user : Int) -> () ! Process
counter_step s user =
  let sys = M.system s user in
  let loads = M.readInt32 (M.pointer (M.kept sys 2)) in
  M.forEach2 sys (\e t c ->
    let _ = M.setTranslation t (stepped (M.translation t) loads) in
    M.writeInt32 c (M.readInt32 c + 1))

-- `step` further along x, at the number of loads on z.
stepped : Vec3 -> Int -> Vec3
stepped (Vec3.Vec3 x y z) loads = Vec3.Vec3 (x + step) y (toFloat loads)
"#;

/// A game of scripts packaged to give away: its script built once into the package with its
/// files and the program, and played from the package with nothing built.
#[test]
fn a_game_of_scripts_is_packaged_and_played_from_the_package() {
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("package");
    let game = workspace.dir.join("tiny_game");
    std::fs::create_dir_all(game.join("levels")).unwrap();
    std::fs::write(game.join("Counter.idl"), IDYLL_COUNTER.replace("STEP", "1.0")).unwrap();
    std::fs::write(game.join("levels").join("one.txt"), "the first level").unwrap();
    let player = workspace.dir.join("player.bin");
    std::fs::write(&player, "the program that plays it").unwrap();

    let out = workspace.dir.join("given-away");
    let packaged = crate::package::package(&game, &out, &player).unwrap();
    assert_eq!(packaged.manifest.title, "tiny-game");
    assert_eq!(packaged.manifest.plugins, [library_file_name("counter")]);
    assert_eq!(packaged.files, 1);
    assert_eq!(std::fs::read_to_string(out.join("levels").join("one.txt")).unwrap(), "the first level");
    assert!(!out.join("Counter.idl").exists(), "the scripts stay behind");
    assert!(packaged.program.starts_with(&out) && packaged.program.exists());
    let manifest = crate::package::Manifest::read(&std::fs::read_to_string(out.join(crate::package::MANIFEST)).unwrap()).unwrap();
    assert_eq!(manifest, packaged.manifest);

    // Played from the package, with the scripts' folder gone.
    std::fs::remove_dir_all(&game).unwrap();
    let mut app = app();
    let entity = app.world.spawn(Transform::IDENTITY);
    app.load_package(&out, &manifest).unwrap();
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(position(&app, entity).x, 3.0);
    assert!(app.script_problems().next().is_none() && !app.scripts_building());
}

/// A script that builds and won't load, and one named as another is, are problems with those
/// scripts: the others are loaded and the game goes on.
#[test]
fn a_script_that_will_not_load_is_a_problem_not_an_error() {
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("unloadable");
    std::fs::write(workspace.dir.join("Counter.idl"), IDYLL_COUNTER.replace("STEP", "1.0")).unwrap();
    std::fs::write(workspace.dir.join("Lone.idl"), "use Mira as M

nothing : Int -> Int
nothing x = x
").unwrap();
    // A second script called `counter`, where file names are told apart by their case (where
    // they are not, `counter.idl` is `Counter.idl`, and is not written over).
    if !workspace.dir.join("counter.idl").exists() {
        std::fs::write(workspace.dir.join("counter.idl"), "-- another counter
").unwrap();
    }
    let scripts = std::fs::read_dir(&workspace.dir).unwrap().flatten().filter(|entry| entry.path().extension().is_some_and(|ends| ends == "idl")).count();
    let mut app = app();
    app.load_scripts(&workspace.dir).expect("the folder is read");
    let problems: Vec<String> = app.script_problems().map(|(script, _)| script.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(problems.len(), scripts - 1, "{problems:?}");
    assert!(problems.iter().any(|name| name == "Lone.idl"), "{problems:?}");
    assert_eq!(app.native_plugins().loaded().map(|(name, _)| name.to_owned()).collect::<Vec<_>>(), ["counter"]);
}

/// A script whose file's name is no module's name (a dash in it, say) still builds: the
/// package is named plainly.
#[test]
fn a_script_named_with_a_dash_builds() {
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("dashed");
    std::fs::write(workspace.dir.join("two-words.idl"), IDYLL_COUNTER.replace("STEP", "1.0")).unwrap();
    let mut app = app();
    let entity = app.world.spawn(Transform::IDENTITY);
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.update();
    assert_eq!(position(&app, entity).x, 1.0);
}

/// Whether Idyll scripts can be built here: Idyll is found, as the engine looks for it
/// (`MIRA_IDYLL`, or `idyll` on the path). Without it the script tests are skipped, loudly;
/// with `MIRA_REQUIRE_IDYLL=1` they fail instead.
fn have_idyll() -> bool {
    if Command::new(super::scripts::idyll()).arg("--version").output().is_ok_and(|output| output.status.success()) {
        return true;
    }
    assert!(std::env::var("MIRA_REQUIRE_IDYLL").as_deref() != Ok("1"), "Idyll is required (MIRA_REQUIRE_IDYLL=1) but could not be run");
    eprintln!("skipped: Idyll is not here (MIRA_IDYLL, or idyll on the path), so the scripts were not tested");
    false
}

#[test]
fn a_script_is_built_loaded_and_kept_built() {
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("idyll-scripts");
    let source = workspace.dir.join("Counter.idl");
    let mut later = 0;
    let mut save = |step: &str| {
        later += 2;
        std::fs::write(&source, IDYLL_COUNTER.replace("STEP", step)).unwrap();
        let file = std::fs::File::options().write(true).open(&source).unwrap();
        file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(later)).unwrap();
    };
    save("1.0");

    let mut app = app();
    let entity = app.world.spawn(Transform::IDENTITY);
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    assert_eq!(app.native_plugins().loaded().map(|(name, _)| name.to_owned()).collect::<Vec<_>>(), ["counter"]);
    for _ in 0..5 {
        app.update();
    }
    assert_eq!(position(&app, entity), Vec3::new(5.0, 0.0, 1.0));

    // Saved with a mistake: told of, and the last that built goes on.
    let mut known = crate::remote::Known::of(&app);
    let kinds = |known: &mut crate::remote::Known, app: &App| {
        known.news(app).into_iter().filter_map(|event| match event.field("event") {
            Some(crate::reflect::Value::Text(kind)) => Some(kind.clone()),
            _ => None,
        }).collect::<Vec<_>>()
    };
    save("a_number_that_is_not_there");
    frames_until(&mut app, "the mistake to be told of", |app| app.script_problems().next().is_some());
    assert!(kinds(&mut known, &app).contains(&"script_problem".to_owned()), "a watching agent is told of it");
    let before = position(&app, entity).x;
    app.update();
    assert_eq!(position(&app, entity).x, before + 1.0);

    // Saved right and different: built behind the game and taken up, its data kept.
    save("10.0");
    let mut last = position(&app, entity).x;
    frames_until(&mut app, "the new script to be taken up", |app| {
        let (now, was) = (position(app, entity).x, last);
        last = now;
        now - was == 10.0
    });
    assert_eq!(position(&app, entity).z, 2.0, "loaded twice");
    assert!(app.script_problems().next().is_none());
    let told = kinds(&mut known, &app);
    assert!(told.contains(&"script_fixed".to_owned()) && told.contains(&"plugin_reloaded".to_owned()), "{told:?}");
}

/// An agent writes the game's scripts: a new one is made in the scripts' folder, built while
/// the game runs and taken up; one that is there is read back and written again, and built
/// again. A name that would reach outside the folder, or isn't a script's, or is a file the
/// game doesn't keep built, is refused and nothing is written.
#[test]
fn an_agent_writes_the_games_scripts() {
    let workspace = Workspace::new("write-scripts");
    let mut app = app();
    app.load_scripts(&workspace.dir).unwrap();
    // A file made since the game began is someone's own, not one of its scripts.
    std::fs::write(workspace.dir.join("Notes.idl"), "someone's own").unwrap();
    for refused in ["../Away.idl", "sub/Away.idl", "Away.txt", "Away", "Away.x.idl", "CON.idl", ".idl", "Notes.idl"] {
        assert!(app.write_script(refused, "x").is_err(), "{refused} was let through");
    }
    assert!(!workspace.dir.parent().unwrap().join("Away.idl").exists());
    assert_eq!(std::fs::read_to_string(workspace.dir.join("Notes.idl")).unwrap(), "someone's own");
    assert!(app.write_script("Big.idl", &"x".repeat(5 << 20)).is_err(), "too long");
    assert!(app.script_text("Chase.idl").unwrap_err().contains("none"));

    let (made, new) = app.write_script("Counter.idl", &IDYLL_COUNTER.replace("STEP", "1.0")).unwrap();
    assert!(new);
    assert_eq!(made, workspace.dir.join("Counter.idl"));
    assert_eq!(app.script_text("counter").unwrap().1, IDYLL_COUNTER.replace("STEP", "1.0"));
    assert_eq!(app.script_text("Counter.idl").unwrap().0, made);
    assert!(!workspace.dir.join("Counter.idl.writing").exists());
    assert!(app.script_text("Notes.idl").is_err(), "not a script the game keeps built");
    let (again, new) = app.write_script("counter", &IDYLL_COUNTER.replace("STEP", "2.0")).unwrap();
    assert_eq!((again, new), (made.clone(), false));

    if !have_idyll() {
        return;
    }
    let entity = app.world.spawn(Transform::IDENTITY);
    frames_until(&mut app, "the new script to be built and loaded", |app| app.native_plugins().loaded().any(|(name, _)| name == "counter"));
    // Adopted, then stepped by the script as last written.
    app.update();
    let before = position(&app, entity).x;
    app.update();
    assert_eq!(position(&app, entity).x - before, 2.0);
    assert!(app.script_problems().next().is_none());
}

/// A new script may not take a name another script or a plugin has: its plugin would be
/// built over that one's library, or never loaded. Its kind is spelt as the engine finds
/// scripts (`.idl`), and what is written never goes through a link or over a file of
/// someone else's beside it.
#[test]
fn a_new_script_keeps_to_a_name_of_its_own() {
    let workspace = Workspace::new("script-names");
    let mut app = app();
    app.load_scripts(&workspace.dir).unwrap();
    let counter = workspace.compile("counter", COUNTER, &["ABI=MIRA_ABI_VERSION", "STEP=1.0f"]);
    app.load_native_plugin(&counter).unwrap();
    assert!(app.write_script("Counter.idl", "x").unwrap_err().contains("already"), "a plugin's name");
    app.write_script("Chase.idl", "x").unwrap();
    // Where file names are told apart by their case, `chase.idl` would be a second script called
    // `chase`; where they are not, it is the file that is there already.
    let refused = app.write_script("chase.idl", "x").unwrap_err();
    let one_name = workspace.dir.join("CHASE.IDL").exists();
    assert!(refused.contains("already") || (one_name && refused.contains("not one of the game's scripts")), "a script's plugin's name: {refused}");
    assert_eq!(std::fs::read_to_string(workspace.dir.join("Chase.idl")).unwrap(), "x");
    assert!(!workspace.dir.join("Counter.idl").exists());
    assert!(app.write_script("Up.IDL", "x").is_err(), "found by the engine only as `.idl`");
    // Someone's file where a write once went beside the script is left as it is.
    std::fs::write(workspace.dir.join("Chase.idl.writing"), "someone's").unwrap();
    app.write_script("Chase.idl", "again").unwrap();
    assert_eq!(std::fs::read_to_string(workspace.dir.join("Chase.idl.writing")).unwrap(), "someone's");
    assert_eq!(std::fs::read_to_string(workspace.dir.join("Chase.idl")).unwrap(), "again");
    #[cfg(unix)]
    {
        // A script that has become a link is not written through.
        let outside = workspace.dir.join("outside.txt");
        std::fs::write(&outside, "mine").unwrap();
        std::fs::remove_file(workspace.dir.join("Chase.idl")).unwrap();
        std::os::unix::fs::symlink(&outside, workspace.dir.join("Chase.idl")).unwrap();
        assert!(app.write_script("Chase.idl", "through").unwrap_err().contains("link"));
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "mine");
    }
}

/// Two script folders leave a new script nowhere to go; a game with none, likewise.
#[test]
fn a_new_script_needs_one_folder_of_scripts() {
    let mut app = app();
    assert!(app.write_script("Chase.idl", "x").unwrap_err().contains("no folder"));
    let (one, two) = (Workspace::new("folder-one"), Workspace::new("folder-two"));
    app.load_scripts(&one.dir).unwrap().load_scripts(&two.dir).unwrap();
    assert!(app.write_script("Chase.idl", "x").unwrap_err().contains("more than one"));
    assert!(!one.dir.join("Chase.idl").exists() && !two.dir.join("Chase.idl").exists());
}

/// An Idyll system that fails is told of as any system that fails is, with its message, and
/// the game is not ended by it.
#[test]
fn a_script_system_that_fails_is_told_of_and_the_game_goes_on() {
    use crate::live::Live;
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("idyll-fails");
    std::fs::write(
        workspace.dir.join("Gives.idl"),
        r#"
use Mira as M
use Mira (Stage)

@export
mira_plugin_load : (api : Int) -> (app : Int) -> Int32 ! Process
mira_plugin_load api app = M.load api app (\p -> M.addSystem p "up" Stage.Update "gives_up" Nil)

@export
gives_up : (s : Int) -> (user : Int) -> () ! Process
gives_up s user =
  let sys = M.system s user in
  -- Nought, from the clock, so that nothing knows it is nought before the game runs.
  let nought = floor (M.elapsedSeconds sys * 0.0) in
  M.setSignalNumber sys "gives.ratio" (toFloat (100 / nought))
"#,
    )
    .unwrap();
    let mut app = app();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    for _ in 0..5 {
        app.update();
    }
    let failures = app.world.resource::<Live>().failures();
    let failure = failures.first().expect("the failure is told of");
    assert!(failure.system.ends_with("up") && !failure.message.is_empty(), "{} said {:?}", failure.system, failure.message);
    // And the engine is still here to say so, and to go on.
    app.update();
}

/// The sound example plays from its script: its scene, the hum from the ball, the scale a
/// note at a time, and the ball going round.
#[test]
fn the_sound_example_plays_from_its_script() {
    use crate::{
        assets::Assets,
        audio::{Audio, AudioListener, AudioSource, SilentAudioPlugin},
        render::{Camera, Mesh, Mesh3d},
        time::Time,
    };
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("sound-example");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/sound/Sound.idl");
    std::fs::copy(script, workspace.dir.join("Sound.idl")).unwrap();
    let mut app = app();
    app.add_plugins(SilentAudioPlugin).init_resource::<Assets<Mesh>>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(100)));
    app.update();
    app.update();
    assert_eq!(app.world.query::<&Mesh3d>().iter().count(), 2, "the ball and the ground");
    assert_eq!(app.world.query::<(&Camera, &AudioListener)>().iter().count(), 1);
    let (hummer, _) = app.world.query::<(Entity, &AudioSource)>().single();
    let began = position(&app, hummer);
    assert_eq!(app.world.resource::<Audio>().playing(), 1, "the hum alone at first");
    let mut most = 0;
    for _ in 0..30 {
        app.update();
        most = most.max(app.world.resource::<Audio>().playing());
    }
    assert_eq!(most, 2, "the hum and a note");
    let now = position(&app, hummer);
    assert_ne!(now, began, "the ball goes round");
    assert!((glam::Vec2::new(now.x, now.z).length() - 4.0).abs() < 0.01, "on its circle: {now}");
}

/// Runs frames until something is so, a script being built behind them: for as long as a
/// build may take, and no longer.
fn frames_until(app: &mut App, what: &str, mut so: impl FnMut(&mut App) -> bool) {
    let began = std::time::Instant::now();
    while !so(app) {
        assert!(began.elapsed() < std::time::Duration::from_secs(240), "waited four minutes for {what}");
        std::thread::sleep(std::time::Duration::from_millis(50));
        app.update();
    }
}

/// The sacred sites, played from their script.
#[test]
fn the_sacred_sites_play_from_their_script() {
    if have_idyll() {
        play_the_sacred_sites("examples/sacred_sites/Sites.idl", "sites-example");
    }
}

fn play_the_sacred_sites(script: &str, workspace: &str) {
    use crate::{assets::Assets, render::Mesh, signal::Signals, signal_rules::Rules, time::Time};
    let workspace = Workspace::new(workspace);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join(script);
    std::fs::copy(&script, workspace.dir.join(script.file_name().unwrap())).unwrap();

    let mut app = app();
    app.init_resource::<Assets<Mesh>>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    // A quarter of a second a frame, for two minutes of the game.
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(250)));
    for _ in 0..3 {
        app.update();
    }
    {
        let signals = app.world.resource::<Signals>();
        // What the script works out for itself is a source; what it defined is a rule.
        let kind = |name: &str| signals.graph().into_iter().find(|node| node.name == name).map(|node| node.kind);
        assert_eq!(kind("blue.contesting").as_deref(), Some("source"));
        assert_eq!(kind("red.clock").as_deref(), Some("timer"));
        // So the rules as text are the script's eight, and its two facts are only named.
        let text = Rules::of(signals).to_text();
        assert_eq!(text.lines().count(), 8, "{text}");
        assert!(text.contains("red.clock = timer(red.clock.running, red.clock.reset)") && text.contains("win_after = 60") && !text.contains("blue.contesting ="), "{text}");
    }
    // A setting is the script's to begin with and anyone's to change: half a minute will do.
    app.world.resource_mut::<Signals>().set("win_after", 30.0);
    let (mut ran, mut stood, mut last) = (0, 0, 0.0);
    for _ in 0..480 {
        app.update();
        let signals = app.world.resource::<Signals>();
        let clock = signals.number("red.clock");
        assert!(clock >= last, "the clock never goes back while red holds every site");
        // Running or standing still, as the rule of the frame before said it should.
        if clock > last {
            ran += 1;
        } else {
            stood += 1;
        }
        last = clock;
    }
    assert!(ran > 100 && stood > 20, "it ran for {ran} frames and stood for {stood}");
    assert!(app.world.resource::<Signals>().is_true("red.wins"), "half a minute on the clock in two: {last}");
}

/// The voxel world, played from its script.
#[test]
fn the_voxel_world_plays_from_its_script() {
    if have_idyll() {
        play_the_voxel_world("examples/voxel_world/World.idl", "voxel-example");
    }
}

fn play_the_voxel_world(script: &str, workspace: &str) {
    use crate::{assets::Assets, input::{InjectedInput, InputPlugin, KeyCode}, render::Mesh, time::Time, voxel::{ChunkViewer, VoxelWorld}};
    let workspace = Workspace::new(workspace);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join(script);
    std::fs::copy(&script, workspace.dir.join(script.file_name().unwrap())).unwrap();

    let mut app = app();
    app.add_plugins(InputPlugin).init_resource::<Assets<Mesh>>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    assert!(app.world.contains_resource::<VoxelWorld>(), "it asked for voxels");
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
    // The world is made on other threads around the camera: frames until there is ground below.
    let began = std::time::Instant::now();
    while app.world.resource::<VoxelWorld>().chunk_count() < 20 {
        assert!(began.elapsed() < std::time::Duration::from_secs(300), "no world was made");
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (eye, _) = app.world.query::<(Entity, &ChunkViewer)>().single();
    let turning = |app: &mut App| app.world.query::<&Transform>().iter().map(|at| at.rotation).collect::<Vec<_>>();
    let before = turning(&mut app);
    app.update();
    assert_ne!(turning(&mut app), before, "the cubes turn");

    // A ball, thrown: it falls and comes to rest on something solid.
    app.world.resource_mut::<InjectedInput>().tap(KeyCode::KeyF, 1);
    for _ in 0..3 {
        app.update();
    }
    let ball = app.world.named_component_id("world.Ball").expect("the script's ball component");
    let key = app.world.named_component(ball).unwrap().key;
    let placed: Vec<Entity> = app.world.query::<(Entity, &Transform)>().iter().map(|(entity, _)| entity).collect();
    let balls: Vec<Entity> = placed.into_iter().filter(|entity| {
        // SAFETY: nothing else is using the world.
        unsafe { app.world.erased_storage(key).unwrap().value_ptr(*entity).is_some() }
    }).collect();
    assert_eq!(balls.len(), 1, "F throws one ball");
    let thrown = balls[0];
    assert_ne!(thrown, eye);
    // Ten seconds of it: it has come down from where it was thrown, and is never inside a block.
    let thrown_from = position(&app, thrown).y;
    for _ in 0..600 {
        app.update();
        let at = position(&app, thrown);
        let registry = app.world.resource::<crate::voxel::BlockRegistry>();
        assert!(!app.world.resource::<VoxelWorld>().is_solid(registry, at.floor().as_ivec3()), "the ball is inside a block at {at}");
    }
    assert!(position(&app, thrown).y < thrown_from - 10.0, "it fell: {}", position(&app, thrown));
    // And after fifteen seconds it is gone.
    for _ in 0..330 {
        app.update();
    }
    assert!(app.world.get::<Transform>(thrown).is_none(), "the ball is cleared away");
}

/// A plugin linked into the program, as a static library is in an iOS app: written here in
/// Rust against the raw table, as any language's static library would present itself.
mod linked {
    use mira_plugin::sys::{self, MiraApi, MiraApp};

    pub unsafe extern "C" fn abi_version() -> u32 {
        sys::MIRA_ABI_VERSION
    }

    pub unsafe extern "C" fn too_new() -> u32 {
        sys::MIRA_ABI_VERSION + 1
    }

    /// Defines a component of its own, which the engine then knows by name.
    pub unsafe extern "C" fn load(api: *const MiraApi, app: *mut MiraApp) -> i32 {
        let api = &*api;
        let name = "linked.Marker";
        let marker = (api.component_register)(app, name.as_ptr(), name.len(), 4, 4, None);
        if marker == 0 { -1 } else { 0 }
    }
}

/// Plugins that share a component by name: one defines it, another's systems write it.
mod resize {
    use std::ffi::c_void;

    use mira_plugin::sys::{self, MiraApi, MiraApp, MiraSystem, MiraSystemDesc, MiraTerm};

    const HP: &str = "shared.Hp";

    unsafe fn define(api: *const MiraApi, app: *mut MiraApp, size: usize) -> i32 {
        if ((*api).component_register)(app, HP.as_ptr(), HP.len(), size, 4, None) == 0 { -1 } else { 0 }
    }
    pub unsafe extern "C" fn wide(api: *const MiraApi, app: *mut MiraApp) -> i32 {
        define(api, app, 64)
    }
    pub unsafe extern "C" fn narrow(api: *const MiraApi, app: *mut MiraApp) -> i32 {
        define(api, app, 4)
    }
    unsafe extern "C" fn run(_: *mut MiraSystem, _: *mut c_void) {}
    pub unsafe extern "C" fn user(api: *const MiraApi, app: *mut MiraApp) -> i32 {
        let hp = ((*api).component_lookup)(app, HP.as_ptr(), HP.len(), std::ptr::null_mut(), std::ptr::null_mut());
        let terms = [MiraTerm { component: hp, access: sys::MIRA_WRITE }];
        let desc = MiraSystemDesc {
            name: "w".as_ptr(),
            name_len: 1,
            stage: sys::MIRA_STAGE_UPDATE,
            reserved: 0,
            run: Some(run),
            user: std::ptr::null_mut(),
            terms: terms.as_ptr(),
            term_count: 1,
        };
        ((*api).system_add)(app, &desc)
    }
}

/// A component another plugin's systems write keeps its size: a third plugin can't change
/// it under them, which would have them write past the end of each value.
#[test]
fn a_component_another_plugin_writes_keeps_its_size() {
    use crate::plugin::LinkedPlugin;
    let plugin = |load| LinkedPlugin { abi_version: linked::abi_version, load, flags: None };
    let mut app = app();
    app.load_linked_plugin("wide", plugin(resize::wide)).unwrap();
    app.load_linked_plugin("user", plugin(resize::user)).unwrap();
    assert!(app.load_linked_plugin("narrow", plugin(resize::narrow)).is_err());
    let id = app.world.named_component_id("shared.Hp").unwrap();
    assert_eq!(app.world.named_component(id).unwrap().layout.size(), 64);
}

/// A plugin that keeps the pointers it was given and uses them later.
mod keeper {
    use std::{
        ffi::c_void,
        sync::atomic::{AtomicPtr, Ordering},
    };

    use mira_plugin::sys::{self, MiraApi, MiraApp, MiraSystem, MiraSystemDesc};

    pub static APP: AtomicPtr<MiraApp> = AtomicPtr::new(std::ptr::null_mut());
    pub static SYSTEM: AtomicPtr<MiraSystem> = AtomicPtr::new(std::ptr::null_mut());

    unsafe extern "C" fn run(system: *mut MiraSystem, _: *mut c_void) {
        SYSTEM.store(system, Ordering::SeqCst);
    }

    pub unsafe extern "C" fn load(api: *const MiraApi, app: *mut MiraApp) -> i32 {
        APP.store(app, Ordering::SeqCst);
        let desc = MiraSystemDesc {
            name: "keep".as_ptr(),
            name_len: 4,
            stage: sys::MIRA_STAGE_UPDATE,
            reserved: 0,
            run: Some(run),
            user: std::ptr::null_mut(),
            terms: std::ptr::null(),
            term_count: 0,
        };
        ((*api).system_add)(app, &desc)
    }
}

/// Pointers a plugin kept from a load or a system's run that is over are refused, not
/// followed into memory that is gone.
#[test]
fn pointers_kept_past_their_call_are_refused() {
    use std::sync::atomic::Ordering;

    use super::api::API;
    use crate::plugin::LinkedPlugin;
    let mut app = app();
    app.load_linked_plugin("keeper", LinkedPlugin { abi_version: linked::abi_version, load: keeper::load, flags: None })
        .unwrap();
    app.update();
    let (kept_app, kept_system) = (keeper::APP.load(Ordering::SeqCst), keeper::SYSTEM.load(Ordering::SeqCst));
    assert!(!kept_app.is_null() && !kept_system.is_null());
    let name = "late.Thing";
    assert_eq!(unsafe { (API.component_register)(kept_app, name.as_ptr(), name.len(), 4, 4, None) }, 0);
    assert!(app.world.named_component_id(name).is_none());
    assert_eq!(unsafe { (API.spawn)(kept_system) }, mira_plugin::sys::MIRA_ENTITY_NONE);
    assert_eq!(unsafe { (API.delta_seconds)(kept_system) }, 0.0);
    // A system's pointer is not an app's, nor the other way round.
    assert_eq!(unsafe { (API.delta_seconds)(kept_app.cast()) }, 0.0);
}

/// The Idyll bindings' check of the engine's table reaches exactly as far as the furthest
/// function they call (a check that stopped short would let them call past the end of an older
/// table), within the engine's own; and every function of the table up to there is one they
/// call, but those they leave to others.
#[test]
fn the_idyll_bindings_check_the_whole_table_they_use() {
    let bindings = include_str!("../../bindings/idyll/src/Lib.idl");
    // Each way the bindings call a slot of the table, and how its number is written after it:
    // a number, or `i` where the way is defined.
    let ways = ["slot api ", "slot (apiOf sys) ", "call sys ", "callUnit sys ", "callApp p "];
    let mut called = std::collections::BTreeSet::new();
    for way in ways {
        for (at, _) in bindings.match_indices(way) {
            let number = bindings[at + way.len()..].split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or_default();
            match number.parse::<usize>() {
                Ok(slot) => {
                    called.insert(slot);
                }
                Err(_) => assert_eq!(number, "i", "a slot called by something other than its number: {}", &bindings[at..(at + 60).min(bindings.len())]),
            }
        }
    }
    let furthest = *called.last().expect("the bindings call the engine");
    let checked: usize = bindings
        .lines()
        .find_map(|line| line.strip_prefix("lastSlot = "))
        .and_then(|n| n.trim().parse().ok())
        .expect("the bindings say how far they reach");
    assert_eq!(checked, furthest, "lastSlot is {checked}, and the furthest slot the bindings call is {furthest}");
    // And that far is within the engine's own table.
    assert!(8 + 8 * (checked + 1) <= std::mem::size_of::<mira_plugin::sys::MiraApi>());
    // Every slot up to there is called: `query_get` (8) only, of query 0, is left for
    // `query_get_in`, which reaches any query.
    let left: Vec<usize> = (0..=checked).filter(|slot| !called.contains(slot)).collect();
    assert_eq!(left, [8], "slots of the table the bindings do not call");
}

/// The Rust bindings refuse an engine whose table of functions is shorter than theirs, rather
/// than call past its end.
#[test]
fn a_rust_plugin_refuses_a_smaller_table() {
    use mira_plugin::sys::MiraApi;
    let mut older = unsafe { std::ptr::read(&super::api::API) };
    older.size = std::mem::offset_of!(MiraApi, file_write) as u32;
    assert_eq!(unsafe { mira_plugin::__load(&older, std::ptr::null_mut(), |_| Ok(())) }, -1);
    assert_eq!(unsafe { mira_plugin::__load(&super::api::API, std::ptr::null_mut(), |_| Ok(())) }, 0);
}

/// A plugin that asks whether there is an event, then takes it; and makes a picture too large
/// for any graphics card.
mod prober {
    use std::{
        ffi::c_void,
        sync::atomic::{AtomicU32, Ordering},
    };

    use mira_plugin::sys::{self, MiraApi, MiraApp, MiraEvent, MiraSystem, MiraSystemDesc};

    static API: std::sync::atomic::AtomicPtr<MiraApi> = std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
    static PING: AtomicU32 = AtomicU32::new(0);
    static FRAME: AtomicU32 = AtomicU32::new(0);
    pub static SAW: AtomicU32 = AtomicU32::new(0);
    pub static SAID_THERE_WAS: AtomicU32 = AtomicU32::new(0);
    pub static HUGE_PICTURE: AtomicU32 = AtomicU32::new(u32::MAX);

    unsafe extern "C" fn run(system: *mut MiraSystem, _: *mut c_void) {
        let api = &*API.load(Ordering::SeqCst);
        let ping: MiraEvent = PING.load(Ordering::SeqCst);
        match FRAME.fetch_add(1, Ordering::SeqCst) {
            0 => {
                let seven = 7u32;
                (api.event_send)(system, ping, (&raw const seven).cast());
                let one = [0u8; 4];
                let name = "huge";
                HUGE_PICTURE.store((api.image_create)(system, name.as_ptr(), name.len(), 16385, 1, one.as_ptr(), 0), Ordering::SeqCst);
            }
            1 => {
                // Asking with nowhere to put it must not take it.
                SAID_THERE_WAS.store((api.event_next)(system, ping, std::ptr::null_mut()) as u32, Ordering::SeqCst);
                let mut value = 0u32;
                if (api.event_next)(system, ping, (&raw mut value).cast()) == 1 {
                    SAW.store(value, Ordering::SeqCst);
                }
            }
            _ => {}
        }
    }

    pub unsafe extern "C" fn load(api: *const MiraApi, app: *mut MiraApp) -> i32 {
        API.store(api.cast_mut(), Ordering::SeqCst);
        let name = "probe.Ping";
        PING.store(((*api).event_register)(app, name.as_ptr(), name.len(), 4), Ordering::SeqCst);
        let desc = MiraSystemDesc {
            name: "probe".as_ptr(),
            name_len: 5,
            stage: sys::MIRA_STAGE_UPDATE,
            reserved: 0,
            run: Some(run),
            user: std::ptr::null_mut(),
            terms: std::ptr::null(),
            term_count: 0,
        };
        ((*api).system_add)(app, &desc)
    }
}

#[test]
fn asking_for_an_event_with_nowhere_to_put_it_does_not_take_it() {
    use std::sync::atomic::Ordering;

    use crate::plugin::LinkedPlugin;
    let mut app = app();
    app.init_resource::<crate::assets::Assets<crate::render::Image>>();
    app.load_linked_plugin("prober", LinkedPlugin { abi_version: linked::abi_version, load: prober::load, flags: None })
        .unwrap();
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(prober::SAID_THERE_WAS.load(Ordering::SeqCst), 0);
    assert_eq!(prober::SAW.load(Ordering::SeqCst), 7, "the event was still there to be taken");
    // And no picture longer than any graphics card takes.
    assert_eq!(prober::HUGE_PICTURE.load(Ordering::SeqCst), 0);
}

/// Game files keep to plain names, out of the saved games' way and off Windows' device names;
/// a length no slice can have is refused, not trusted.
#[test]
fn game_files_keep_to_plain_names_and_lengths_are_checked() {
    use super::api::API;
    let game = format!("mira-test-files-{}", std::process::id());
    for name in ["slot.save.json", "a.writing", "CON", "nul.txt", "Com1", "dot.", "space ", ".hidden", "a/b", "../x", "c:d"] {
        let written = unsafe {
            (API.file_write)(std::ptr::null_mut(), game.as_ptr(), game.len(), name.as_ptr(), name.len(), b"x".as_ptr(), 1)
        };
        assert_eq!(written, -1, "{name}");
    }
    for name in ["best.txt", "best-1.txt", "high scores"] {
        let written = unsafe {
            (API.file_write)(std::ptr::null_mut(), game.as_ptr(), game.len(), name.as_ptr(), name.len(), b"x".as_ptr(), 1)
        };
        assert_eq!(written, 0, "{name}");
    }
    let folder = crate::save::SaveGames::for_game(&game).folder().to_owned();
    let left: Vec<String> = std::fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(!left.iter().any(|name| name.ends_with(".writing")), "{left:?}");
    let _ = std::fs::remove_dir_all(&folder);
    // A C caller's -1 for a length.
    unsafe { (API.log)(mira_plugin::sys::MIRA_LOG_INFO, b"x".as_ptr(), usize::MAX) };
}

/// A plugin is told when the app ends, as it is when it is reloaded.
#[test]
fn a_plugin_is_unloaded_when_the_app_ends() {
    let workspace = Workspace::new("unload-at-end");
    let marker = workspace.dir.join("unloaded.txt");
    let marker_c = marker.display().to_string().replace('\\', "/");
    let library = workspace.compile(
        "farewell",
        &format!(
            r#"
#include <stdio.h>
MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *engine, MiraApp *app) {{ api = engine; return 0; }}
MIRA_EXPORT void mira_plugin_unload(void) {{
    FILE *f = fopen("{marker_c}", "w");
    if (f) {{ fputs("bye", f); fclose(f); }}
}}
"#
        ),
        // Windows' C library calls `fopen` unsafe; it is the one every system has.
        &["ABI=MIRA_ABI_VERSION", "_CRT_SECURE_NO_WARNINGS"],
    );
    let mut app = app();
    app.load_native_plugin(&library).unwrap();
    app.update();
    assert!(!marker.exists());
    drop(app);
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "bye");
}

/// A plugin that sets components by their names as JSON, and reads one back.
mod valuer {
    use std::{
        ffi::c_void,
        sync::{
            atomic::{AtomicU32, Ordering},
            Mutex,
        },
    };

    use mira_plugin::sys::{self, MiraApi, MiraApp, MiraSystem, MiraSystemDesc};

    static API: std::sync::atomic::AtomicPtr<MiraApi> = std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
    static FRAME: AtomicU32 = AtomicU32::new(0);
    pub static READ: Mutex<String> = Mutex::new(String::new());
    pub static REFUSED: AtomicU32 = AtomicU32::new(0);
    pub static TARGET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    unsafe extern "C" fn run(system: *mut MiraSystem, _: *mut c_void) {
        let api = &*API.load(Ordering::SeqCst);
        let entity = TARGET.load(Ordering::SeqCst);
        let set = |name: &str, json: &str| (api.component_set_value)(system, entity, name.as_ptr(), name.len(), json.as_ptr(), json.len());
        match FRAME.fetch_add(1, Ordering::SeqCst) {
            0 => {
                assert_eq!(set("mira.Name", r#""Set by a plugin""#), 0);
                assert_eq!(set("mira.Transform", r#"{"translation": [1, 2, 3], "rotation": [0, 0, 0, 1], "scale": [1, 1, 1]}"#), 0);
                REFUSED.store((set("no.Such", "1") == -1) as u32 + (set("mira.Name", "{oops") == -1) as u32, Ordering::SeqCst);
            }
            1 => {
                let name = "mira.Transform";
                let mut small = [0u8; 4];
                let whole = (api.component_get_value)(system, entity, name.as_ptr(), name.len(), small.as_mut_ptr(), small.len());
                let mut out = vec![0u8; whole as usize];
                let again = (api.component_get_value)(system, entity, name.as_ptr(), name.len(), out.as_mut_ptr(), out.len());
                assert_eq!(again, whole);
                *READ.lock().unwrap() = String::from_utf8(out).unwrap();
            }
            _ => {}
        }
    }

    pub unsafe extern "C" fn load(api: *const MiraApi, app: *mut MiraApp) -> i32 {
        API.store(api.cast_mut(), Ordering::SeqCst);
        let desc = MiraSystemDesc {
            name: "values".as_ptr(),
            name_len: 6,
            stage: sys::MIRA_STAGE_UPDATE,
            reserved: 0,
            run: Some(run),
            user: std::ptr::null_mut(),
            terms: std::ptr::null(),
            term_count: 0,
        };
        ((*api).system_add)(app, &desc)
    }
}

/// A plugin sets any registered component by its name as JSON, as a scene file writes it, and
/// reads one back: what lets scripts use an animation graph, a light, anything registered.
#[test]
fn a_plugin_sets_and_reads_components_by_name_as_data() {
    use std::sync::atomic::Ordering;

    use crate::plugin::LinkedPlugin;
    let mut app = app();
    app.register_type::<crate::transform::Name>();
    let target = app.world.spawn(Transform::IDENTITY);
    valuer::TARGET.store(target.to_bits(), Ordering::SeqCst);
    app.load_linked_plugin("valuer", LinkedPlugin { abi_version: linked::abi_version, load: valuer::load, flags: None }).unwrap();
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(app.world.get::<crate::transform::Name>(target).map(|name| name.0.as_str()), Some("Set by a plugin"));
    assert_eq!(position(&app, target), Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(valuer::REFUSED.load(Ordering::SeqCst), 2, "an unknown component and text that is not JSON are refused");
    let read = valuer::READ.lock().unwrap().clone();
    let value = crate::reflect::json::parse(&read).expect("JSON");
    assert_eq!(value.get_path("translation.1").and_then(crate::reflect::Value::as_f64), Some(2.0), "{read}");
}

/// An Idyll script gives an entity an animation graph, as data, and reads it back.
#[test]
fn an_idyll_script_gives_an_entity_an_animation_graph() {
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("idyll-graph");
    std::fs::write(
        workspace.dir.join("Graph.idl"),
        r#"
use Mira as M
use Mira (Stage)
use Std.String as S

@export
mira_plugin_load : (api : Int) -> (app : Int) -> Int32 ! Process
mira_plugin_load api app = M.load api app (\p ->
  let given = M.addSystem p "give" Stage.Startup "graph_give" Nil in
  let read = M.addSystem p "read" Stage.Update "graph_read" Nil in
  if given + read == 0 then 0 else 0 - 1)

@export
graph_give : (s : Int) -> (user : Int) -> () ! Process
graph_give s user =
  let sys = M.system s user in
  let e = M.spawn sys in
  let _ = M.setSignalNumber sys "graph.entity" (toFloat (M.entityId e)) in
  let ok = M.setComponentValue sys e "mira.AnimationGraph" "{\"states\": [{\"name\": \"walk\", \"clip\": \"Walk\"}, {\"name\": \"run\", \"clip\": \"Run\"}], \"transitions\": [{\"from\": \"walk\", \"to\": \"run\", \"when\": \"fast\"}], \"state\": \"walk\"}" in
  M.setSignalNumber sys "graph.given" (if ok then 1.0 else 0.0)

-- How long the graph read back is.
readLength : Maybe String -> Float
readLength (Just text) = toFloat (S.charLength text)
readLength Nothing = 0.0

@export
graph_read : (s : Int) -> (user : Int) -> () ! Process
graph_read s user =
  let sys = M.system s user in
  let e = M.Entity.Entity (floor (M.signal sys "graph.entity")) in
  M.setSignalNumber sys "graph.read" (readLength (M.componentValue sys e "mira.AnimationGraph"))
"#,
    )
    .unwrap();
    let mut app = app();
    app.register_type::<crate::render::AnimationGraph>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    for _ in 0..3 {
        app.update();
    }
    let signals = app.world.resource::<crate::signal::Signals>();
    assert_eq!(signals.number("graph.given"), 1.0);
    assert!(signals.number("graph.read") > 50.0, "read {}", signals.number("graph.read"));
    let entity = Entity::from_bits(signals.number("graph.entity") as u64);
    let graph = app.world.get::<crate::render::AnimationGraph>(entity).expect("the graph was given");
    assert_eq!(graph.states.len(), 2);
    assert_eq!(graph.transitions[0].when, "fast");
}

/// State blocks are each plugin's own, and one handed out is never freed under its owner.
#[test]
fn a_state_block_is_never_freed_under_its_owner() {
    use super::api::{Registrar, StateBlock, API};
    type States = std::collections::HashMap<(String, String), StateBlock>;
    fn ask(world: &mut World, states: &mut States, plugin: &str, size: usize) -> *mut i32 {
        let mut registrar = Registrar {
            world,
            states,
            plugin,
            used_elsewhere: Default::default(),
            systems: Vec::new(),
            components: Vec::new(),
            orders: Vec::new(),
            required: Vec::new(),
            hooks: Vec::new(),
        };
        let at: *mut std::ffi::c_void = (&raw mut registrar).cast();
        super::api::while_loading(at, || unsafe { (API.state)(at.cast(), "score".as_ptr(), 5, size, 4).cast() })
    }
    let (mut world, mut states) = (World::new(), States::default());
    let a = ask(&mut world, &mut states, "a", 4);
    unsafe { *a = 42 };
    // Another plugin's `score` is its own.
    let b = ask(&mut world, &mut states, "b", 8);
    assert_ne!(a, b);
    assert_eq!(unsafe { *ask(&mut world, &mut states, "a", 4) }, 42);
    // The same plugin asking for another size gets a fresh block; the old one stays readable.
    let a8 = ask(&mut world, &mut states, "a", 8);
    assert_ne!(a, a8);
    assert_eq!(unsafe { *a }, 42);
}

#[test]
fn a_plugin_linked_into_the_program_is_loaded_and_never_reloaded() {
    use crate::plugin::LinkedPlugin;
    let entry = LinkedPlugin { abi_version: linked::abi_version, load: linked::load, flags: None };
    let mut app = app();
    app.load_linked_plugin("linked", entry).unwrap();
    assert_eq!(app.native_plugins().loaded().collect::<Vec<_>>(), [("linked", 1)]);
    assert!(app.world.named_component_id("linked.Marker").is_some(), "its load ran");
    // One of a name; nothing to reload it from; a plugin for another interface is refused.
    assert!(app.load_linked_plugin("linked", entry).is_err());
    assert_eq!(app.reload_native_plugins(), 0);
    app.update();
    assert!(app.load_linked_plugin("newer", LinkedPlugin { abi_version: linked::too_new, ..entry }).is_err());
    assert_eq!(app.native_plugins().loaded().count(), 1);
}

#[test]
fn a_bundled_plugin_is_opened_where_it_is_and_never_reloaded() {
    let workspace = Workspace::new("bundled");
    let library = workspace.compile("bundled", COUNTER, &["ABI=MIRA_ABI_VERSION", "STEP=1.0f"]);
    let mut app = app();
    let entity = app.world.spawn(Transform::IDENTITY);
    app.load_bundled_plugin(&library).unwrap();
    assert_eq!(app.native_plugins().loaded().collect::<Vec<_>>(), [("bundled", 1)]);
    app.update();
    assert_eq!(position(&app, entity).x, 1.0, "its systems run");
    // Opened where it is, not from a copy (Windows would not let it be written now), and
    // part of the app: nothing is reloaded.
    assert_eq!(app.reload_native_plugins(), 0);
    assert!(app.load_bundled_plugin(workspace.dir.join("no-such-plugin.dll")).is_err());
}

/// Live Wire's script loaded into an app with what it needs, its clock held where the first
/// map's seed is 42 (the recorded game's), a frame a thirtieth of a second, and its first
/// frame run.
fn live_wire(name: &str) -> (Workspace, App) {
    use crate::{
        assets::Assets,
        audio::SilentAudioPlugin,
        input::InputPlugin,
        render::{Image, Mesh},
        time::Time,
    };
    let workspace = Workspace::new(name);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/live_wire/LiveWire.idl");
    std::fs::copy(script, workspace.dir.join("LiveWire.idl")).unwrap();
    let mut app = app();
    app.add_plugins(InputPlugin).add_plugins(SilentAudioPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    // A new map's seed is 1 and the clock's milliseconds, to a million.
    app.world.insert_resource(super::WallClock { millis: 1_798_489_000_041, utc_offset_minutes: 0 });
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 30.0)));
    app.update();
    (workspace, app)
}

/// Live Wire keeps what it writes where a player's saved games are: the tests that write
/// there take turns, and put back what was there.
static LIVE_WIRE_SAVES: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct PutBackFile(PathBuf, Option<Vec<u8>>);

impl Drop for PutBackFile {
    fn drop(&mut self) {
        match &self.1 {
            Some(bytes) => drop(std::fs::write(&self.0, bytes)),
            None => drop(std::fs::remove_file(&self.0)),
        }
    }
}

fn kept_aside(game: &str, file: &str) -> PutBackFile {
    let path = crate::save::SaveGames::for_game(game).folder().join(file);
    let kept = PutBackFile(path.clone(), std::fs::read(&path).ok());
    let _ = std::fs::remove_file(&path);
    kept
}

/// A value of JSON, as much of it as the recorded game uses.
#[derive(Debug, PartialEq)]
enum Json {
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Fields(Vec<(String, Json)>),
}

/// Reads JSON: numbers, strings without escapes, lists and objects.
fn json(text: &str) -> Json {
    fn value(chars: &mut std::iter::Peekable<std::str::Chars>) -> Json {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        match chars.peek().copied() {
            Some('"') => {
                chars.next();
                Json::Text(chars.by_ref().take_while(|&c| c != '"').collect())
            }
            Some('[') => {
                chars.next();
                let mut items = Vec::new();
                loop {
                    while chars.peek().is_some_and(|c| c.is_whitespace() || *c == ',') {
                        chars.next();
                    }
                    if chars.peek() == Some(&']') {
                        chars.next();
                        return Json::List(items);
                    }
                    items.push(value(chars));
                }
            }
            Some('{') => {
                chars.next();
                let mut fields = Vec::new();
                loop {
                    while chars.peek().is_some_and(|c| c.is_whitespace() || *c == ',') {
                        chars.next();
                    }
                    if chars.peek() == Some(&'}') {
                        chars.next();
                        return Json::Fields(fields);
                    }
                    let Json::Text(name) = value(chars) else { panic!("a field's name is a string") };
                    while chars.peek().is_some_and(|c| c.is_whitespace() || *c == ':') {
                        chars.next();
                    }
                    fields.push((name, value(chars)));
                }
            }
            _ => {
                let mut number = String::new();
                while chars.peek().is_some_and(|c| c.is_ascii_digit() || "+-.eE".contains(*c)) {
                    number.push(chars.next().unwrap());
                }
                Json::Number(number.parse().unwrap_or_else(|_| panic!("not a number: {number:?}")))
            }
        }
    }
    value(&mut text.chars().peekable())
}

/// Says where two values of the recorded game differ: in shape, in words, in a whole
/// number, or in a fraction by more than its rounding (to four places) and a float's last
/// bits; or nothing, when they are the same.
fn differs(want: &Json, got: &Json, at: &str) -> Option<String> {
    match (want, got) {
        (Json::Number(a), Json::Number(b)) => ((a - b).abs() > 6e-5).then(|| format!("{at}: {a} recorded, {b} played")),
        (Json::Text(a), Json::Text(b)) => (a != b).then(|| format!("{at}: {a:?} recorded, {b:?} played")),
        (Json::List(a), Json::List(b)) if a.len() == b.len() => a.iter().zip(b).enumerate().find_map(|(i, (x, y))| differs(x, y, &format!("{at}[{i}]"))),
        (Json::Fields(a), Json::Fields(b)) if a.iter().map(|f| &f.0).eq(b.iter().map(|f| &f.0)) => {
            a.iter().zip(b).find_map(|((name, x), (_, y))| differs(x, y, &format!("{at}.{name}")))
        }
        _ => Some(format!("{at}: {want:?} recorded, {got:?} played")),
    }
}

/// Live Wire's rules, ported from the web demo, play the game the demo recorded
/// (`golden.json`: seed 42, a sixtieth of a second a step, five waves of the cheapest wires,
/// one cut in the fourth) as it played it: every wire's cost, every bug's place and health
/// at every checkpoint, every kill and every coin.
#[test]
fn live_wire_plays_the_recorded_game() {
    use crate::signal::Signals;
    if !have_idyll() {
        return;
    }
    let _turn = LIVE_WIRE_SAVES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _kept = (kept_aside("LiveWire", "check.json"), kept_aside("LiveWire", "best.txt"));
    let (_workspace, mut app) = live_wire("live-wire-check");
    app.world.resource_mut::<Signals>().set("livewire.check", 1.0);
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(app.world.resource::<Signals>().number("livewire.checked"), 1.0, "the recorded game was played");
    let played = std::fs::read_to_string(crate::save::SaveGames::for_game("LiveWire").folder().join("check.json")).expect("and written down");
    let recorded = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/live_wire/golden.json")).unwrap();
    let Json::Fields(recorded) = json(&recorded) else { panic!("golden.json is an object") };
    let Some((_, Json::List(log))) = recorded.iter().find(|(name, _)| name == "log") else { panic!("golden.json has its log") };
    let lines: Vec<Json> = played.lines().filter(|line| !line.trim().is_empty()).map(json).collect();
    assert_eq!(lines.len(), log.len(), "as many entries as were recorded");
    for (i, (want, got)) in log.iter().zip(&lines).enumerate() {
        if let Some(why) = differs(want, got, &format!("entry {i}")) {
            panic!("{why}");
        }
    }
}

/// Live Wire plays itself to the end of a game (the cheapest wires, three lines at most,
/// a wave as soon as one may start): bugs are killed, wire is earned, and the furthest wave
/// reached is kept.
#[test]
fn live_wire_plays_a_game_from_its_script() {
    use crate::signal::Signals;
    if !have_idyll() {
        return;
    }
    let _turn = LIVE_WIRE_SAVES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _kept = kept_aside("LiveWire", "best.txt");
    let (_workspace, mut app) = live_wire("live-wire-autoplay");
    app.world.resource_mut::<Signals>().set("livewire.autoplay", 1.0);
    let said = |app: &App, what: &str| app.world.resource::<Signals>().number(&format!("livewire.{what}"));
    let (mut frames, mut most) = (0, (0.0f64, 0.0f64));
    let mut phases = std::collections::BTreeSet::new();
    while said(&app, "games") < 1.0 {
        assert!(frames < 30_000, "no game was over in {frames} frames: wave {}, kills {}", said(&app, "wave"), said(&app, "kills"));
        app.update();
        frames += 1;
        phases.insert(said(&app, "phase") as i32);
        most = (most.0.max(said(&app, "kills")), most.1.max(said(&app, "wave")));
    }
    assert!(phases.contains(&0) && phases.contains(&1), "built and fought: {phases:?}");
    assert!(most.0 > 20.0, "bugs were zapped: {most:?}");
    assert!(most.1 >= 3.0, "waves were held: {most:?}");
    let best: f64 = std::fs::read_to_string(crate::save::SaveGames::for_game("LiveWire").folder().join("best.txt")).expect("the best is kept").trim().parse().unwrap();
    assert_eq!(best, said(&app, "best"));
    assert!(best >= 3.0, "{best}");
}

/// A wire is run in Live Wire with the mouse: held down on the bulb, drawn to a turret and
/// let go there, it powers the turret and costs its length; let go on empty board, nothing.
#[test]
fn live_wire_runs_a_wire_with_the_mouse() {
    use crate::{
        input::{InjectedInput, MouseButton, Played},
        render::PointerSight,
        signal::Signals,
    };
    if !have_idyll() {
        return;
    }
    let _turn = LIVE_WIRE_SAVES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _kept = kept_aside("LiveWire", "best.txt");
    let (_workspace, mut app) = live_wire("live-wire-mouse");
    let said = |app: &App, what: &str| app.world.resource::<Signals>().number(&format!("livewire.{what}"));
    app.update();
    assert_eq!(said(&app, "seed"), 42.0, "the recorded game's map");
    // The board is 100 by 116, with the bulb at (50, 58) the middle of the world.
    let point = |app: &mut App, x: f32, y: f32| app.world.insert_resource(PointerSight(Some((Vec3::new(x - 50.0, 20.0, y - 58.0), Vec3::NEG_Y))));
    let drawn = |app: &mut App, from: (f32, f32), to: (f32, f32)| {
        point(app, from.0, from.1);
        app.update();
        app.world.resource_mut::<InjectedInput>().play(Played::Button(MouseButton::Left, true));
        app.update();
        for step in 1..=6 {
            let t = step as f32 / 6.0;
            point(app, from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            app.update();
        }
        app.world.resource_mut::<InjectedInput>().play(Played::Button(MouseButton::Left, false));
        app.update();
        app.update();
    };
    // From the bulb to empty board: no wire.
    drawn(&mut app, (50.0, 58.0), (50.0, 75.0));
    assert_eq!((said(&app, "wires"), said(&app, "wire")), (0.0, 70.0));
    // From the bulb to the zapper at (23, 61), 27 away: the recorded game's first wire.
    drawn(&mut app, (50.0, 58.0), (23.0, 61.0));
    assert_eq!((said(&app, "wires"), said(&app, "wire")), (1.0, 43.0));
}

/// RetroDunk's script loaded into an app with what it needs, a frame a thirtieth of a second,
/// and its first frame run.
fn retro_dunk(name: &str) -> (Workspace, App) {
    use crate::{
        assets::Assets,
        audio::SilentAudioPlugin,
        input::InputPlugin,
        render::{Image, Mesh},
        time::Time,
    };
    let workspace = Workspace::new(name);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/retro_dunk/Dunk.idl");
    std::fs::copy(script, workspace.dir.join("Dunk.idl")).unwrap();
    let mut app = app();
    app.add_plugins(InputPlugin).add_plugins(SilentAudioPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 30.0)));
    app.update();
    (workspace, app)
}

/// Where a RetroDunk player is: of a team, at a place in it.
fn dunk_player(world: &World, team: f32, place: f32) -> Vec3 {
    let id = world.named_component_id("dunk.Player").expect("the players' component");
    let storage = world.erased_storage(world.named_component(id).unwrap().key).unwrap();
    let found = storage.entities().iter().copied().find(|&entity| {
        // SAFETY: nothing else is using the world, and the component is four floats.
        let player = unsafe { *storage.value_ptr(entity).unwrap().cast::<[f32; 4]>() };
        (player[0], player[1]) == (team, place)
    });
    world.get::<Transform>(found.expect("the player")).unwrap().translation
}

/// RetroDunk keeps its record where a player's is, one file: the tests that use it take turns.
static DUNK_RECORD: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// RetroDunk reads back the record it kept: it was written and never read, as the words of
/// it were split the wrong way round.
#[test]
fn retro_dunk_reads_back_its_record() {
    use crate::{save::SaveGames, signal::Signals};
    if !have_idyll() {
        return;
    }
    struct PutBack(PathBuf, Option<Vec<u8>>);
    impl Drop for PutBack {
        fn drop(&mut self) {
            match &self.1 {
                Some(bytes) => { let _ = std::fs::write(&self.0, bytes); }
                None => { let _ = std::fs::remove_file(&self.0); }
            }
        }
    }
    let _turn = DUNK_RECORD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let record = SaveGames::for_game("RetroDunk").folder().join("record.txt");
    let _kept = PutBack(record.clone(), std::fs::read(&record).ok());
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    std::fs::write(&record, "7 3").unwrap();
    let (_workspace, mut app) = retro_dunk("dunk-record");
    for _ in 0..3 {
        app.update();
    }
    let signals = app.world.resource::<Signals>();
    assert_eq!((signals.number("dunk.wins"), signals.number("dunk.losses")), (7.0, 3.0));
}

/// A script built again with nothing changed is found up to date, and its library is
/// the one there from before: loading a game a second time used to fail to build.
#[test]
fn a_script_unchanged_builds_again() {
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("idyll-again");
    let source = workspace.dir.join("Counter.idl");
    std::fs::write(&source, IDYLL_COUNTER.replace("STEP", "1.0")).unwrap();
    let out = workspace.dir.join(".mira").join("build");
    let first = super::scripts::build_idyll("counter", &source, &out).expect("built");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let again = super::scripts::build_idyll("counter", &source, &out).expect("built again, unchanged");
    assert_eq!(first, again);
    assert!(again.exists());
}

/// RetroDunk plays itself from its script: possessions go back and forth, baskets are
/// scored, a game is won or lost, and the record of it is kept.
#[test]
fn retro_dunk_plays_a_game_from_its_script() {
    use crate::{save::SaveGames, signal::Signals};
    if !have_idyll() {
        return;
    }
    // The game keeps its record where a player's is kept: what was there is put back after.
    struct PutBack(PathBuf, Option<Vec<u8>>);
    impl Drop for PutBack {
        fn drop(&mut self) {
            match &self.1 {
                Some(bytes) => drop(std::fs::write(&self.0, bytes)),
                None => drop(std::fs::remove_file(&self.0)),
            }
        }
    }
    let _turn = DUNK_RECORD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let record = SaveGames::for_game("RetroDunk").folder().join("record.txt");
    let kept = PutBack(record.clone(), std::fs::read(&record).ok());
    let _ = std::fs::remove_file(&record);

    let (_workspace, mut app) = retro_dunk("retro-dunk");
    app.world.resource_mut::<Signals>().set("dunk.autoplay", 1.0);

    let said = |app: &App, what: &str| app.world.resource::<Signals>().number(what);
    let (mut phases, mut most) = (std::collections::BTreeSet::new(), (0.0, 0.0));
    let mut frames = 0;
    while said(&app, "dunk.games") < 1.0 {
        assert!(frames < 40_000, "no game was finished in {frames} frames: {most:?}");
        app.update();
        frames += 1;
        phases.insert(said(&app, "dunk.phase") as i32);
        let (ours, theirs) = (said(&app, "dunk.ours"), said(&app, "dunk.theirs"));
        assert!(ours >= most.0 && theirs >= most.1, "a score went down: {ours} {theirs} after {most:?}");
        most = (ours, theirs);
    }
    // Both sides scored on the way, and one reached 21.
    assert!(most.0 > 0.0 && most.1 > 0.0, "{most:?}");
    assert!(most.0 >= 21.0 || most.1 >= 21.0, "{most:?}");
    // Every phase was gone through: ready, live, a shot, a result, theirs, over.
    for phase in [0, 1, 2, 3, 4, 5] {
        assert!(phases.contains(&phase), "phase {phase} never came: {phases:?}");
    }
    let saved = std::fs::read_to_string(&record).expect("the record is kept");
    let won = most.0 >= 21.0;
    assert_eq!(saved, if won { "1 0" } else { "0 1" });
    drop(kept);
}

/// RetroDunk aimed with the mouse: held on empty floor and let go, nothing is thrown; on a
/// teammate, the ball is passed to them; on the rim, it is a shot.
#[test]
fn retro_dunk_is_aimed_with_the_mouse() {
    use crate::{
        input::{InjectedInput, MouseButton, Played},
        render::PointerSight,
        signal::Signals,
    };
    if !have_idyll() {
        return;
    }
    let (_workspace, mut app) = retro_dunk("retro-dunk-aim");
    let said = |app: &App, what: &str| app.world.resource::<Signals>().number(what);
    // The button held for two thirds of a second, the pointer straight down onto the floor
    // wherever `at` says as it is held, and let go.
    let throw = |app: &mut App, at: &dyn Fn(&World) -> (f32, f32)| {
        app.world.resource_mut::<InjectedInput>().play(Played::Button(MouseButton::Left, true));
        for _ in 0..20 {
            let (x, z) = at(&app.world);
            app.world.insert_resource(PointerSight(Some((Vec3::new(x, 20.0, z), Vec3::NEG_Y))));
            app.update();
        }
        app.world.resource_mut::<InjectedInput>().play(Played::Button(MouseButton::Left, false));
        app.update();
        app.update();
    };
    for _ in 0..4 {
        app.update();
    }
    assert_eq!(said(&app, "dunk.phase"), 1.0, "the ball is yours to play");

    throw(&mut app, &|_| (6.5, 6.0));
    assert_eq!((said(&app, "dunk.phase"), said(&app, "dunk.handler")), (1.0, 0.0), "nothing is thrown at nothing");

    throw(&mut app, &|world| {
        let mate = dunk_player(world, 0.0, 2.0);
        (mate.x, mate.z)
    });
    assert_eq!(said(&app, "dunk.phase"), 6.0, "a pass");
    for _ in 0..20 {
        app.update();
    }
    assert_eq!((said(&app, "dunk.phase"), said(&app, "dunk.handler")), (1.0, 2.0), "caught, and played on as them");

    throw(&mut app, &|_| (0.0, -5.4));
    assert_eq!(said(&app, "dunk.phase"), 2.0, "a shot");
}

/// Tail Lights' script loaded into an app with what it needs, a frame a thirtieth of a
/// second, and its first frame run.
fn tail_lights(name: &str) -> (Workspace, App) {
    use crate::{
        assets::Assets,
        audio::SilentAudioPlugin,
        input::InputPlugin,
        render::{Image, Mesh},
        time::Time,
    };
    let workspace = Workspace::new(name);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/tail_lights_script/TailLights.idl");
    std::fs::copy(script, workspace.dir.join("TailLights.idl")).unwrap();
    let mut app = app();
    app.add_plugins(InputPlugin).add_plugins(SilentAudioPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 30.0)));
    app.update();
    (workspace, app)
}

/// Tail Lights played from its script: a road is looked at before it may be crossed, a hop
/// moves the squirrel a square (and not off the near verge), playing itself it reaches the
/// far verge and goes on to the next road, a car ends the run, and the best is kept.
#[test]
fn tail_lights_is_played_from_its_script() {
    use crate::{
        input::{InjectedInput, KeyCode},
        save::SaveGames,
        signal::Signals,
    };
    if !have_idyll() {
        return;
    }
    // The game keeps its best where a player's is kept: what was there is put back after.
    struct PutBack(PathBuf, Option<Vec<u8>>);
    impl Drop for PutBack {
        fn drop(&mut self) {
            match &self.1 {
                Some(bytes) => drop(std::fs::write(&self.0, bytes)),
                None => drop(std::fs::remove_file(&self.0)),
            }
        }
    }
    let best = SaveGames::for_game("Tail Lights").folder().join("best.txt");
    let kept = PutBack(best.clone(), std::fs::read(&best).ok());
    let _ = std::fs::remove_file(&best);

    let (_workspace, mut app) = tail_lights("tail-lights");
    let said = |app: &App, what: &str| app.world.resource::<Signals>().number(what);
    let at = |app: &App| (said(app, "tail.column"), said(app, "tail.row"));
    let run = |app: &mut App, frames: u32| (0..frames).for_each(|_| app.update());
    // Runs frames until `done`, at most so many.
    let until = |app: &mut App, most: u32, done: &dyn Fn(&App) -> bool| {
        for _ in 0..most {
            if done(app) {
                return true;
            }
            app.update();
        }
        done(app)
    };
    let hop = |app: &mut App, key: KeyCode| {
        app.world.resource_mut::<InjectedInput>().tap(key, 1);
        run(app, 8);
    };

    // The first road, three lanes, is looked at first: a key pressed then does nothing.
    run(&mut app, 2);
    assert_eq!((said(&app, "tail.level"), said(&app, "tail.lanes"), said(&app, "tail.score")), (1.0, 3.0, 0.0));
    assert_eq!(said(&app, "tail.waiting"), 1.0);
    hop(&mut app, KeyCode::KeyW);
    assert_eq!(at(&app), (0.0, 0.0), "no hop while the road is looked at");
    assert!(until(&mut app, 60, &|app| said(app, "tail.waiting") == 0.0), "the wait never ended");

    // A hop is a square; along the verge it scores nothing; back onto the near verge once,
    // but not past it.
    hop(&mut app, KeyCode::KeyD);
    assert_eq!(at(&app), (1.0, 0.0));
    hop(&mut app, KeyCode::ArrowLeft);
    assert_eq!(at(&app), (0.0, 0.0));
    hop(&mut app, KeyCode::KeyS);
    hop(&mut app, KeyCode::KeyS);
    assert_eq!(at(&app), (0.0, -1.0), "not back past the verge it started on");
    hop(&mut app, KeyCode::KeyW);
    assert_eq!(at(&app), (0.0, 0.0));
    assert_eq!(said(&app, "tail.score"), 0.0);

    // Playing itself, it crosses: ten for each row further, fifty for the road, and the next
    // road, looked at first from the near verge.
    app.world.resource_mut::<Signals>().set("tail.watch", 1.0);
    assert!(until(&mut app, 6000, &|app| said(app, "tail.level") == 2.0), "the first road was never crossed");
    app.world.resource_mut::<Signals>().set("tail.watch", 0.0);
    assert_eq!((said(&app, "tail.score"), said(&app, "tail.lanes")), (90.0, 3.0));
    assert_eq!(at(&app), (0.0, 0.0));
    run(&mut app, 2);
    assert_eq!(said(&app, "tail.waiting"), 1.0);
    assert_eq!(std::fs::read_to_string(&best).unwrap(), "2 90", "the best is kept");

    // Into the first lane, to stay there: a car comes, and that is the end of the run.
    assert!(until(&mut app, 60, &|app| said(app, "tail.waiting") == 0.0));
    let ended = said(&app, "tail.runs_ended");
    app.world.resource_mut::<InjectedInput>().tap(KeyCode::KeyW, 1);
    assert!(until(&mut app, 900, &|app| said(app, "tail.dead") == 1.0), "no car came");
    assert_eq!(said(&app, "tail.runs_ended"), ended + 1.0);
    assert_eq!(said(&app, "tail.level"), 2.0, "it lies there a moment first");
    // Back to the first road, with nothing; the best stays.
    run(&mut app, 50);
    assert_eq!((said(&app, "tail.dead"), said(&app, "tail.level"), said(&app, "tail.score")), (0.0, 1.0, 0.0));
    assert_eq!(at(&app), (0.0, 0.0));
    assert!(said(&app, "tail.best") >= 90.0 && said(&app, "tail.best_road") == 2.0);
    assert!(std::fs::read_to_string(&best).unwrap().starts_with("2 "));
    drop(kept);
}

/// Nine Greens' script loaded into an app with what it needs, a frame a thirtieth of a
/// second, and its first frame run.
fn nine_greens(name: &str) -> (Workspace, App) {
    use crate::{
        assets::Assets,
        audio::SilentAudioPlugin,
        input::InputPlugin,
        render::{Image, Mesh},
        time::Time,
    };
    let workspace = Workspace::new(name);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/nine_greens/Greens.idl");
    std::fs::copy(script, workspace.dir.join("Greens.idl")).unwrap();
    let mut app = app();
    app.add_plugins(InputPlugin).add_plugins(SilentAudioPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 30.0)));
    app.update();
    (workspace, app)
}

/// Nine Greens plays a round of nine holes by itself, two players taking turns, on each of
/// its courses: the course asked for is the one played, every hole is played, every player
/// holes out or picks up on each, and the card is kept.
#[test]
fn nine_greens_plays_a_round_of_the_meadow() {
    nine_greens_plays_a_round(0);
}

#[test]
fn nine_greens_plays_a_round_of_the_dunes() {
    nine_greens_plays_a_round(1);
}

#[test]
fn nine_greens_plays_a_round_of_the_lagoon() {
    nine_greens_plays_a_round(2);
}

#[test]
fn nine_greens_plays_a_round_of_the_cliffs() {
    nine_greens_plays_a_round(3);
}

fn nine_greens_plays_a_round(course: u8) {
    use crate::signal::Signals;
    if !have_idyll() {
        return;
    }
    let (_workspace, mut app) = nine_greens(&format!("nine-greens-{course}"));
    app.world.resource_mut::<Signals>().set("greens.autoplay", 1.0);
    app.world.resource_mut::<Signals>().set("greens.course", f64::from(course));
    let said = |app: &App, what: &str| app.world.resource::<Signals>().number(what);
    let mut played = std::collections::BTreeSet::new();
    let (mut phases, mut holes, mut turns) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
    let mut frames = 0;
    let mut totals = (0.0, 0.0);
    while said(&app, "greens.rounds") < 1.0 {
        assert!(frames < 60_000, "no round was finished in {frames} frames: holes {holes:?}, phases {phases:?}");
        app.update();
        frames += 1;
        phases.insert(said(&app, "greens.phase") as i32);
        if (1.0..=5.0).contains(&said(&app, "greens.phase")) {
            played.insert(said(&app, "greens.course.playing") as i32);
            holes.insert(said(&app, "greens.hole") as i32);
            turns.insert(said(&app, "greens.turn") as i32);
            let now = (said(&app, "greens.total.0"), said(&app, "greens.total.1"));
            assert!(now.0 >= totals.0 && now.1 >= totals.1, "a total went down: {now:?} after {totals:?}");
            totals = now;
        }
    }
    assert_eq!(said(&app, "greens.players"), 2.0);
    assert_eq!(played, [i32::from(course)].into(), "the course asked for was played");
    assert_eq!(holes, (1..=9).collect(), "every hole was played");
    assert_eq!(turns, [0, 1].into(), "both players had turns");
    for phase in [1, 2, 3, 4, 5, 6] {
        assert!(phases.contains(&phase), "phase {phase} never came: {phases:?}");
    }
    // At least a stroke a hole, and at most seven.
    for total in [totals.0, totals.1] {
        assert!((9.0..=63.0).contains(&total), "{totals:?}");
    }
}

/// Nine Greens putted with the mouse, alone: a drag that begins off the ball turns the view
/// and hits nothing, and one with the right button tilts it; held on the ball, the aim
/// sways; let go where the drag began, nothing is hit; held still (as a test may hold it),
/// a drag back from the ball sends it the other way, as hard as the drag is long on the
/// screen; and a putt of the right length at the cup drops, and the hole is done.
#[test]
fn nine_greens_is_putted_with_the_mouse() {
    use crate::{
        input::{InjectedInput, KeyCode, MouseButton, Played},
        render::{Camera, PointerSight},
        signal::Signals,
        transform::Transform,
    };
    if !have_idyll() {
        return;
    }
    let (_workspace, mut app) = nine_greens("nine-greens-putt");
    let said = |app: &App, what: &str| app.world.resource::<Signals>().number(what);
    let eye = |app: &mut App| *app.world.query::<(&Camera, &Transform)>().iter().next().expect("the game has a camera").1;
    let ball = |app: &App| (said(app, "greens.ball.x") as f32, said(app, "greens.ball.z") as f32);
    // The pointer over a spot on the green, as the camera sees it.
    let point = |app: &mut App, (x, z): (f32, f32)| {
        let from = eye(app).translation;
        app.world.insert_resource(PointerSight(Some((from, (Vec3::new(x, 0.1, z) - from).normalize()))));
    };
    // Where a spot on the green is on the screen: across and up, in half its height.
    let on_screen = |app: &mut App, (x, z): (f32, f32)| {
        let seen = eye(app);
        let local = seen.rotation.inverse() * (Vec3::new(x, 0.1, z) - seen.translation);
        glam::Vec2::new(local.x, local.y) / (-local.z * (0.9f32 / 2.0).tan())
    };
    // The button pressed with the pointer at `from`, moved to `to` and let go there.
    let drag = |app: &mut App, from: (f32, f32), to: (f32, f32)| {
        point(app, from);
        app.world.resource_mut::<InjectedInput>().play(Played::Button(MouseButton::Left, true));
        app.update();
        for step in 1..=10 {
            let t = step as f32 / 10.0;
            point(app, (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
            app.update();
        }
        app.world.resource_mut::<InjectedInput>().play(Played::Button(MouseButton::Left, false));
        app.update();
        app.update();
    };
    // From the ball, back along (dx, dz) as far as is so hard (of the hardest) on the screen.
    let pull = |app: &mut App, (dx, dz): (f32, f32), power: f32| {
        let at = ball(app);
        let screen = on_screen(app, at);
        let (mut near, mut far) = (0.0f32, 20.0f32);
        for _ in 0..40 {
            let mid = (near + far) / 2.0;
            if (on_screen(app, (at.0 + dx * mid, at.1 + dz * mid)) - screen).length() < power * 0.5 {
                near = mid;
            } else {
                far = mid;
            }
        }
        drag(app, at, (at.0 + dx * near, at.1 + dz * near));
    };
    let wait = |app: &mut App, frames: usize| {
        for _ in 0..frames {
            app.update();
        }
    };
    let settle = |app: &mut App| {
        for _ in 0..600 {
            if said(app, "greens.phase") == 1.0 || said(app, "greens.phase") >= 4.0 {
                return;
            }
            app.update();
        }
        panic!("the ball never came to rest");
    };

    // One player, then the first course.
    for _ in 0..2 {
        app.world.resource_mut::<InjectedInput>().play(Played::Key(KeyCode::Digit1, true));
        app.update();
        app.world.resource_mut::<InjectedInput>().play(Played::Key(KeyCode::Digit1, false));
        app.update();
        app.update();
    }
    wait(&mut app, 120);
    assert_eq!((said(&app, "greens.phase"), said(&app, "greens.players"), said(&app, "greens.hole")), (1.0, 1.0, 1.0), "one player, on the first hole");
    let tee = ball(&app);

    // Off the ball and across: the view turns round the hole, and nothing is hit.
    let before = eye(&mut app).translation;
    drag(&mut app, (tee.0 + 1.5, tee.1 - 1.5), (tee.0 - 1.5, tee.1 - 1.5));
    let after = eye(&mut app).translation;
    assert_eq!((said(&app, "greens.phase"), said(&app, "greens.strokes")), (1.0, 0.0), "a drag off the ball hits nothing");
    assert!((after.x - before.x).abs() > 1.0, "the view turned: {before} to {after}");
    wait(&mut app, 30);

    // With the right button, up the screen: the view tilts, lower, and nothing is hit.
    let before = eye(&mut app).translation;
    point(&mut app, (tee.0, tee.1 - 1.0));
    app.world.resource_mut::<InjectedInput>().play(Played::Button(MouseButton::Right, true));
    app.update();
    for step in 1..=10 {
        point(&mut app, (tee.0, tee.1 - 1.0 - 0.3 * step as f32));
        app.update();
    }
    app.world.resource_mut::<InjectedInput>().play(Played::Button(MouseButton::Right, false));
    app.update();
    app.update();
    let after = eye(&mut app).translation;
    assert_eq!((said(&app, "greens.phase"), said(&app, "greens.strokes")), (1.0, 0.0), "a drag with the right button hits nothing");
    assert!(after.y < before.y - 0.5, "the view tilted lower: {before} to {after}");
    wait(&mut app, 30);

    // Held on the ball and drawn back, the aim sways while it is held; brought back to where
    // it began and let go, nothing is hit.
    point(&mut app, tee);
    app.world.resource_mut::<InjectedInput>().play(Played::Button(MouseButton::Left, true));
    app.update();
    point(&mut app, (tee.0, tee.1 + 0.5));
    let mut sways = Vec::new();
    for _ in 0..60 {
        app.update();
        sways.push(said(&app, "greens.sway"));
    }
    point(&mut app, tee);
    app.update();
    app.world.resource_mut::<InjectedInput>().play(Played::Button(MouseButton::Left, false));
    app.update();
    app.update();
    let (least, most) = sways.iter().fold((f64::MAX, f64::MIN), |(l, m), &s| (l.min(s), m.max(s)));
    assert!(most - least > 0.02, "the aim swayed: {least} to {most}");
    assert_eq!((said(&app, "greens.phase"), said(&app, "greens.strokes")), (1.0, 0.0), "let go where it began, nothing is hit");
    app.world.resource_mut::<Signals>().set("greens.steady", 1.0);

    drag(&mut app, tee, (tee.0 + 0.02, tee.1 + 0.01));
    assert_eq!((said(&app, "greens.phase"), said(&app, "greens.strokes")), (1.0, 0.0), "let go where it began, nothing is hit");

    // Drawn back toward the tee's end: up the hole, half as hard as can be.
    pull(&mut app, (0.0, 1.0), 0.5);
    assert_eq!((said(&app, "greens.phase"), said(&app, "greens.strokes")), (2.0, 1.0), "a putt");
    settle(&mut app);
    let (x, z) = ball(&app);
    assert!(x.abs() < 0.05 && f64::from(z) < tee.1 as f64 - 4.0, "it went up the hole: {x}, {z} from {tee:?}");
    wait(&mut app, 120);

    // At the cup, as hard as gets it half a metre past: in.
    let cup = (0.0f32, -4.4f32);
    let (dx, dz) = (cup.0 - x, cup.1 - z);
    let reach = (dx * dx + dz * dz).sqrt();
    let speed = (2.0 * 1.1 * (reach + 0.5)).sqrt();
    pull(&mut app, (-dx / reach, -dz / reach), (speed - 0.3) / 6.7);
    settle(&mut app);
    assert_eq!(said(&app, "greens.total.0"), 2.0, "in, in two");
    assert_eq!(said(&app, "greens.phase"), 4.0, "the card, everyone being in");
}

/// A plugin's queries may take a component where it is (a pointer, or null where it isn't,
/// keeping no entity out), and only what was added, or added or changed, since the system
/// last ran.
#[test]
fn a_plugin_queries_what_may_be_there_and_what_is_new() {
    let workspace = Workspace::new("news");
    let library = workspace.compile("news", NEWS, &["ABI=MIRA_ABI_VERSION"]);
    let mut app = app();
    let at = |x: f32| Transform::from_xyz(x, 0.0, 0.0);
    let entities: Vec<Entity> = (1..=4).map(|x| app.world.spawn(at(x as f32))).collect();
    app.load_native_plugin(&library).unwrap();
    for _ in 0..10 {
        app.update();
    }
    let scale = |entity: Entity| app.world.get::<Transform>(entity).unwrap().scale;
    // Each tag as `look` read it (after `poke` added 100), or -1 for the one never tagged.
    let tags: Vec<f32> = entities.iter().map(|entity| position(&app, *entity).y).collect();
    assert_eq!(tags, [101.0, 102.0, 103.0, -1.0], "tags as read, or none");
    // Added once each (the untagged one never), whenever it was added.
    let added: Vec<f32> = entities.iter().map(|entity| scale(*entity).x - 1.0).collect();
    assert_eq!(added, [1.0, 1.0, 1.0, 0.0], "added");
    // Added, then changed once by `poke`: twice each.
    let new: Vec<f32> = entities.iter().map(|entity| scale(*entity).y - 1.0).collect();
    assert_eq!(new, [2.0, 2.0, 2.0, 0.0], "added or changed");
}

/// A plugin's hooks are called the moment its component arrives on an entity and is about to
/// leave one (despawned); built again, only the new version's are called, and never the old
/// one's once it is gone.
#[test]
fn a_plugin_hears_its_component_arrive_and_leave_and_a_reload_replaces_its_hooks() {
    use crate::signal::{Signal, Signals};
    let workspace = Workspace::new("hooked");
    let library = workspace.compile("hooked", HOOKED, &["ABI=MIRA_ABI_VERSION", "MARK=5"]);
    let mut app = app();
    let first = app.world.spawn(Transform::from_xyz(1.0, 0.0, 0.0));
    app.load_native_plugin(&library).unwrap();
    app.update();
    app.update();
    assert_eq!(position(&app, first).y, 5.0, "told of its tag's arrival");
    app.world.despawn(first);
    app.update();
    assert_eq!(app.world.resource::<Signals>().get("hooks.gone"), Some(Signal::Number(5.0)), "told of its leaving");
    // Built again: the old version's hooks go with it.
    workspace.compile("hooked", HOOKED, &["ABI=MIRA_ABI_VERSION", "MARK=7"]);
    assert_eq!(app.reload_native_plugins(), 1);
    let second = app.world.spawn(Transform::from_xyz(2.0, 0.0, 0.0));
    app.update();
    app.update();
    assert_eq!(position(&app, second).y, 7.0, "the new version's hook");
    app.world.despawn(second);
    app.update();
    assert_eq!(app.world.resource::<Signals>().get("hooks.gone"), Some(Signal::Number(12.0)), "told once, by the new version");
}

/// A plugin loaded after the game has begun hears what its own startup adds; a component set
/// by name (the registry of types lent out as it is) is heard once the registry is back, and
/// can be read by name then; and a hook that adds what it hears of, over and over, is stopped
/// some way down rather than taking the program with it.
#[test]
fn hooks_hear_a_late_startup_and_what_is_set_by_name_and_go_only_so_deep() {
    use crate::signal::Signals;
    let workspace = Workspace::new("edges");
    let library = workspace.compile("edges", EDGES, &["ABI=MIRA_ABI_VERSION"]);
    let mut app = app();
    app.update();
    app.load_native_plugin(&library).unwrap();
    app.update();
    assert!(app.world.resource::<Signals>().is_true("edge.seen"), "its late startup's transform was heard");
    for _ in 0..3 {
        app.update();
    }
    assert!(app.world.resource::<Signals>().is_true("edge.read"), "the transform set by name was heard, and read by name");

    let runaway = workspace.compile("runaway", EDGES, &["ABI=MIRA_ABI_VERSION", "RUNAWAY"]);
    let mut wild = self::app();
    wild.load_native_plugin(&runaway).unwrap();
    wild.update();
    wild.update();
    let id = wild.world.named_component_id("test.Edge").unwrap();
    let edges = wild.world.erased_storage(wild.world.named_component(id).unwrap().key).map_or(0, |storage| storage.entities().len());
    assert!((2..=70).contains(&edges), "{edges} edges: stopped some way down");
}


/// A plugin written with the Rust bindings: hooks on its tag (`on_add`, `on_remove`), and one
/// on its mark that panics after asking for the entity to be despawned.
mod rust_hooks {
    use std::sync::OnceLock;

    use mira_plugin::{sys, App, Component, Entity, Error, Stage, System, Transform};

    static TAG: OnceLock<Component<i32>> = OnceLock::new();
    static MARK: OnceLock<Component<i32>> = OnceLock::new();

    fn setup(app: &mut App) -> Result<(), Error> {
        let transform = app.lookup::<Transform>("mira.Transform")?;
        let tag = app.register::<i32>("rshook.Tag")?;
        let mark = app.register::<i32>("rshook.Mark")?;
        let _ = TAG.set(tag);
        let _ = MARK.set(mark);
        app.on_add(tag, arrived)?;
        app.on_remove(tag, leaving)?;
        app.on_add(mark, panics)?;
        app.add_system("tagger", Stage::Update, &[transform.read(), tag.without()], tagger)
    }

    fn tagger(system: &mut System) {
        let tag = *TAG.get().expect("set in load");
        while let Some((entity, _)) = system.next::<1>() {
            system.insert(entity, tag, &7);
        }
    }

    fn bump(system: &mut System, name: &str) {
        let was = system.signal(name).unwrap_or(0.0);
        system.set_signal_number(name, was + 1.0);
    }

    fn arrived(system: &mut System, entity: Entity) {
        // The entity is there to be read by name.
        if system.value(entity, "mira.Transform").is_some() {
            bump(system, "rshook.arrived");
        }
        system.insert(entity, *MARK.get().expect("set in load"), &1);
    }

    fn leaving(system: &mut System, _: Entity) {
        bump(system, "rshook.left");
    }

    fn panics(system: &mut System, entity: Entity) {
        system.despawn(entity);
        panic!("a hook went wrong");
    }

    pub unsafe extern "C" fn load(api: *const sys::MiraApi, app: *mut sys::MiraApp) -> i32 {
        mira_plugin::__load(api, app, setup)
    }
}

/// The Rust bindings' hooks are called as the engine's are, and one that panics is caught
/// (not unwound into the engine) and its work undone.
#[test]
fn the_rust_bindings_hear_a_component_arrive_and_leave() {
    use crate::{
        plugin::LinkedPlugin,
        signal::{Signal, Signals},
    };
    let mut app = app();
    let entity = app.world.spawn(Transform::from_xyz(1.0, 0.0, 0.0));
    app.load_linked_plugin("rshook", LinkedPlugin { abi_version: linked::abi_version, load: rust_hooks::load, flags: None }).unwrap();
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(app.world.resource::<Signals>().get("rshook.arrived"), Some(Signal::Number(1.0)), "told of its tag's arrival, once");
    let mark = app.world.named_component_id("rshook.Mark").unwrap();
    let key = app.world.named_component(mark).unwrap().key;
    assert!(app.world.erased_storage(key).unwrap().contains(entity), "the first hook's work is done");
    assert!(app.world.contains_entity(entity), "the hook that panicked has its work undone");
    app.world.despawn(entity);
    app.update();
    assert_eq!(app.world.resource::<Signals>().get("rshook.left"), Some(Signal::Number(1.0)), "told of its leaving");
}

/// The Idyll bindings' hooks (`onAdd`, `onRemove`) are called the moment the tag arrives and
/// leaves; one naming a function the script doesn't export is refused.
#[test]
fn an_idyll_script_hears_its_component_arrive_and_leave() {
    use crate::signal::{Signal, Signals};
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("idyll-hooks");
    std::fs::write(
        workspace.dir.join("Hooks.idl"),
        r#"
use Mira as M
use Mira (Stage, Term)

@export
mira_plugin_load : (api : Int) -> (app : Int) -> Int32 ! Process
mira_plugin_load api app = M.load api app (\p ->
  let transform = M.lookupComponent p "mira.Transform" in
  let tag = M.registerComponent p "idlhook.Tag" 4 4 in
  let _ = M.keep p #[M.componentId tag] in
  let added = M.onAdd p tag "arrived" in
  let removed = M.onRemove p tag "leaving" in
  let missing = M.onAdd p tag "no_such_function" in
  if added != 0 or removed != 0 or missing == 0 then 1
  else M.addSystem p "tagger" Stage.Update "tagger" #[Term.Reads transform, Term.Lacking tag])

@export
tagger : (s : Int) -> (user : Int) -> () ! Process
tagger s user =
  let sys = M.system s user in
  M.forEach sys 1 (\entity parts -> M.insertInt32 sys entity (M.keptComponent sys 0) 7)

bump : M.System -> String -> () ! Process
bump sys name = M.setSignalNumber sys name (M.signal sys name + 1.0)

@export
arrived : (s : Int) -> (entity : Int) -> (user : Int) -> () ! Process
arrived s entity user = bump (M.system s user) "idlhook.arrived"

@export
leaving : (s : Int) -> (entity : Int) -> (user : Int) -> () ! Process
leaving s entity user = bump (M.system s user) "idlhook.left"
"#,
    )
    .unwrap();
    let mut app = app();
    let entity = app.world.spawn(Transform::from_xyz(1.0, 0.0, 0.0));
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(app.world.resource::<Signals>().get("idlhook.arrived"), Some(Signal::Number(1.0)), "told of its tag's arrival, once");
    app.world.despawn(entity);
    app.update();
    assert_eq!(app.world.resource::<Signals>().get("idlhook.left"), Some(Signal::Number(1.0)), "told of its leaving");
}

/// A plugin that saves the game, lists its saves, finds a way, and loads the game again.
const KEEPER: &str = r#"
#include <string.h>

static MiraComponent transform_c;
static int32_t *frame;

static void say(MiraSystem *s, const char *name, size_t len, double value) {
    api->signal_set(s, name, len, value, 1);
}

#define GAME "mira plugin test keeper"

static void play(MiraSystem *s, void *user) {
    *frame += 1;
    if (*frame == 1) {
        say(s, MIRA_STR("keeper.saved"), api->save_game(s, MIRA_STR(GAME), MIRA_STR("start"), MIRA_STR("the beginning")) == 0);
        say(s, MIRA_STR("keeper.bad_slot"), api->save_game(s, MIRA_STR(GAME), MIRA_STR("../start"), MIRA_STR("")) == -1);
        say(s, MIRA_STR("keeper.bad_game"), api->save_game(s, MIRA_STR("a/b"), MIRA_STR("start"), MIRA_STR("")) == -1);
        say(s, MIRA_STR("keeper.no_save"), api->load_game(s, MIRA_STR(GAME), MIRA_STR("nowhere")) == -1);
        float from[3] = {1.5f, 0.0f, 1.5f}, to[3] = {8.5f, 0.0f, 8.5f}, off[3] = {500.0f, 0.0f, 500.0f};
        float way[3 * 64];
        int64_t points = api->nav_path(s, from, to, way, 64);
        say(s, MIRA_STR("keeper.way_points"), (double)points);
        say(s, MIRA_STR("keeper.way_end_x"), points > 0 ? way[3 * (points - 1)] : -1.0);
        say(s, MIRA_STR("keeper.way_end_z"), points > 0 ? way[3 * (points - 1) + 2] : -1.0);
        say(s, MIRA_STR("keeper.way_counted"), api->nav_path(s, from, to, NULL, 0) == points);
        say(s, MIRA_STR("keeper.no_way"), api->nav_path(s, from, off, way, 64) == -1);
    } else if (*frame == 2) {
        char list[512] = {0};
        int64_t length = api->saved_games(s, MIRA_STR(GAME), list, sizeof list - 1);
        say(s, MIRA_STR("keeper.listed"), length > 0 && length < 511 && strstr(list, "start") != NULL && strstr(list, "the beginning") != NULL);
        say(s, MIRA_STR("keeper.list_length"), api->saved_games(s, MIRA_STR(GAME), NULL, 0) == length);
        say(s, MIRA_STR("keeper.none_listed"), api->saved_games(s, MIRA_STR("mira plugin test no saves"), list, 2) == 2 && list[0] == '[' && list[1] == ']');
        /* Something new since the save, which loading takes away. */
        MiraTransform here = {{4, 0, 4}, 0, {0, 0, 0, 1}, {1, 1, 1}, 0};
        MiraEntity late = api->spawn(s);
        api->insert(s, late, transform_c, &here);
    } else if (*frame == 3) {
        api->load_game(s, MIRA_STR(GAME), MIRA_STR("start"));
    }
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    transform_c = api->component_lookup(app, MIRA_STR("mira.Transform"), NULL, NULL);
    frame = api->state(app, MIRA_STR("keeper.frame"), sizeof(int32_t), _Alignof(int32_t));
    MiraSystemDesc play_desc = {MIRA_STR("play"), MIRA_STAGE_UPDATE, 0, play, NULL, NULL, 0};
    return api->system_add(app, &play_desc);
}
"#;

#[test]
fn a_plugin_saves_and_loads_the_game_and_finds_its_way() {
    use crate::{nav::NavGrid, save::SaveGames, transform::Transform};
    let workspace = Workspace::new("keeper");
    let library = workspace.compile("keeper", KEEPER, &["ABI=MIRA_ABI_VERSION"]);
    let kept = SaveGames::for_game("mira plugin test keeper").folder().to_path_buf();
    let _ = std::fs::remove_dir_all(&kept);
    let mut app = app();
    app.register_type::<Transform>().insert_resource(NavGrid::flat(glam::Vec2::ZERO, 1.0, 20, 20, 0.0));
    app.world.spawn(Transform::from_xyz(1.0, 0.0, 1.0));
    app.load_native_plugin(&library).unwrap();
    let placed = |app: &mut App| app.world.query::<&Transform>().iter().count();

    // It saves, then makes something new, then loads the save: what came after it is gone.
    app.update();
    app.update();
    assert_eq!(placed(&mut app), 2, "the one placed here, and the one it made after saving");
    app.update();
    assert_eq!(placed(&mut app), 1, "the one made after the save is gone once it is loaded");
    let said = |app: &App, what: &str| app.world.resource::<crate::signal::Signals>().number(what);
    for what in ["keeper.saved", "keeper.bad_slot", "keeper.bad_game", "keeper.no_save", "keeper.way_counted", "keeper.no_way", "keeper.listed", "keeper.list_length", "keeper.none_listed"] {
        assert_eq!(said(&app, what), 1.0, "{what}");
    }
    assert!(said(&app, "keeper.way_points") >= 1.0);
    assert_eq!((said(&app, "keeper.way_end_x"), said(&app, "keeper.way_end_z")), (8.5, 8.5), "the way ends at the goal");
    assert!(SaveGames::for_game("mira plugin test keeper").exists("start"));
    assert!(!kept.parent().unwrap().join("start.save.json").exists(), "nothing saved outside the game's folder");

    let _ = std::fs::remove_dir_all(&kept);
}

/// A plugin that puts down a car and one of nothing there is, and drives the car.
const VALET: &str = r#"
static MiraEntity *car;

static void park(MiraSystem *s, void *user) {
    MiraTransform here = {{4, 0, 6}, 0, {0, 0, 0, 1}, {1, 1, 1}, 0};
    *car = api->feature_place(s, MIRA_STR("Car"), &here);
    api->signal_set(s, MIRA_STR("valet.parked"), *car != MIRA_ENTITY_NONE, 1);
    MiraEntity dragon = api->feature_place(s, MIRA_STR("Dragon"), &here);
    api->signal_set(s, MIRA_STR("valet.no_dragon"), dragon == MIRA_ENTITY_NONE, 1);
}

MIRA_EXPORT int32_t mira_plugin_load(const MiraApi *a, MiraApp *app) {
    api = a;
    car = api->state(app, MIRA_STR("valet.car"), sizeof(MiraEntity), _Alignof(MiraEntity));
    MiraSystemDesc park_desc = {MIRA_STR("park"), MIRA_STAGE_STARTUP, 0, park, NULL, NULL, 0};
    return api->system_add(app, &park_desc);
}
"#;

#[test]
fn a_plugin_puts_down_a_feature() {
    use crate::{physics::{vehicle::Vehicle, PhysicsPlugin}, transform::Transform};
    let workspace = Workspace::new("valet");
    let library = workspace.compile("valet", VALET, &["ABI=MIRA_ABI_VERSION"]);
    let mut app = app();
    app.add_plugins(PhysicsPlugin);
    app.load_native_plugin(&library).unwrap();
    app.update();
    let said = |app: &App, what: &str| app.world.resource::<crate::signal::Signals>().number(what);
    assert_eq!((said(&app, "valet.parked"), said(&app, "valet.no_dragon")), (1.0, 1.0));
    let query = app.world.query::<(&Transform, &Vehicle)>();
    let (at, _) = query.iter().next().expect("the car");
    assert!((at.translation.x, at.translation.z) == (4.0, 6.0) && at.translation.y > 0.3, "it stands on the ground it was given: {}", at.translation);
}

/// The walking sample: the player's person goes when W is held, with the camera behind them, and
/// the other goes round by themselves, up the stair and down the slope.
#[test]
fn the_walking_sample_is_walked_from_its_script() {
    use crate::{
        assets::Assets,
        input::{InjectedInput, InputPlugin, KeyCode, Played},
        physics::{walker::{PlayerWalker, Walker, WalkerState}, PhysicsPlugin},
        render::{Camera, Image, Mesh},
        time::Time,
        transform::Transform,
    };
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("walk");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/walk/Walk.idl");
    std::fs::copy(script, workspace.dir.join("Walk.idl")).unwrap();
    let mut app = app();
    app.add_plugins(InputPlugin).add_plugins(PhysicsPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
    let people = |app: &mut App| app.world.query::<(crate::ecs::Entity, &Walker)>().iter().map(|(entity, _)| entity).collect::<Vec<_>>();
    (0..60).for_each(|_| app.update());
    let (players, others): (Vec<_>, Vec<_>) = people(&mut app).into_iter().partition(|entity| app.world.has::<PlayerWalker>(*entity));
    let (&[player], &[other]) = (&players[..], &others[..]) else {
        panic!("one the player's and one that goes by itself: {players:?} {others:?}");
    };
    let at = |app: &App, entity| app.world.get::<Transform>(entity).unwrap().translation;
    let first = at(&app, player);
    app.world.resource_mut::<InjectedInput>().play(Played::Key(KeyCode::KeyW, true));
    (0..120).for_each(|_| app.update());
    assert!(at(&app, player).distance(first) > 2.0, "walked to {}", at(&app, player));
    let eye = app.world.query::<(&Transform, &Camera)>().iter().map(|(at, _)| at.translation).next().expect("the camera");
    assert!((2.5..5.5).contains(&eye.distance(at(&app, player))), "{eye}");
    // Round once: over the platform, along the wall, and back to the foot of the stair.
    let (mut highest, mut furthest, mut across) = (0.0f32, 0.0f32, 9.0f32);
    for _ in 0..60 * 45 {
        app.update();
        let now = at(&app, other);
        (highest, furthest, across) = (highest.max(now.y), furthest.min(now.z), across.min(now.x));
    }
    assert!((highest - 1.5 - 0.84).abs() < 0.03 && furthest < -15.0 && across < 1.2, "as high as {highest}, as far as {furthest}, as near as {across}");
    let state = app.world.get::<WalkerState>(other).unwrap();
    assert!(state.afoot && state.left.falls > 30, "{state:?}");
}

/// The driving sample: the player's car goes when W is held and the van drives itself round
/// and round, both the right way up.
#[test]
fn the_driving_sample_is_driven_from_its_script() {
    use crate::{
        assets::Assets,
        input::{InjectedInput, InputPlugin, KeyCode, Played},
        physics::{vehicle::{PlayerDriver, Vehicle}, PhysicsPlugin},
        render::{Camera, Image, Mesh},
        time::Time,
        transform::Transform,
    };
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("drive");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/drive/Drive.idl");
    std::fs::copy(script, workspace.dir.join("Drive.idl")).unwrap();
    let mut app = app();
    app.add_plugins(InputPlugin).add_plugins(PhysicsPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
    let run = |app: &mut App, frames: u32| (0..frames).for_each(|_| app.update());
    run(&mut app, 60);
    let vehicles: Vec<_> = app.world.query::<(crate::ecs::Entity, &Vehicle)>().iter().map(|(entity, _)| entity).collect();
    let (players, others): (Vec<_>, Vec<_>) = vehicles.into_iter().partition(|entity| app.world.has::<PlayerDriver>(*entity));
    let (&[car], &[van]) = (&players[..], &others[..]) else {
        panic!("one car of the player's and one van: {players:?} {others:?}");
    };
    let at = |app: &App, entity| *app.world.get::<Transform>(entity).unwrap();
    let (car_first, van_first) = (at(&app, car), at(&app, van));
    app.world.resource_mut::<InjectedInput>().play(Played::Key(KeyCode::KeyW, true));
    run(&mut app, 180);
    let (car_now, van_now) = (at(&app, car), at(&app, van));
    assert!(car_now.translation.z < car_first.translation.z - 15.0, "driven up the road: {}", car_now.translation);
    assert!(van_now.translation.distance(van_first.translation) > 3.0, "the van goes by itself: {}", van_now.translation);
    assert!(van_now.forward().angle_between(van_first.forward()) > 0.5, "and turns");
    for upright in [car_now, van_now] {
        assert!(upright.up().y > 0.9, "the right way up");
    }
    // The camera has come along behind.
    let eye = app.world.query::<(&Transform, &Camera)>().iter().map(|(at, _)| at.translation).next().expect("the camera");
    let behind = eye - car_now.translation;
    assert!(behind.z > 2.0 && behind.length() < 25.0, "{behind}");
}

/// The land sample: hills as its script has them, a car driven over them a long way, and a camera
/// that comes along and stays above the ground.
#[test]
fn the_land_sample_is_driven_over_without_end() {
    use crate::{
        assets::Assets,
        ground,
        input::{InjectedInput, InputPlugin, KeyCode, Played},
        land::Land,
        physics::{vehicle::Vehicle, PhysicsPlugin},
        render::{Camera, Image, Mesh},
        time::Time,
        transform::Transform,
    };
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("land");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/land/Land.idl");
    std::fs::copy(script, workspace.dir.join("Land.idl")).unwrap();
    let mut app = app();
    app.add_plugins(InputPlugin).add_plugins(PhysicsPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
    (0..60).for_each(|_| app.update());
    let land = app.world.query::<&Land>().iter().next().cloned().expect("the land");
    assert_eq!(land, Land { seed: 3, ..Land::new("hills") }, "as its settings say, and the rest as they come");
    let car = app.world.query::<(crate::ecs::Entity, &Vehicle)>().iter().map(|(entity, _)| entity).next().expect("the car");
    app.world.resource_mut::<InjectedInput>().play(Played::Key(KeyCode::KeyW, true));
    for _ in 0..60 * 20 {
        app.update();
        let at = app.world.get::<Transform>(car).unwrap().translation;
        let eye = app.world.query::<(&Transform, &Camera)>().iter().map(|(at, _)| at.translation).next().expect("the camera");
        for (at, least) in [(at, 0.1), (eye, 0.9)] {
            let ground = ground::at(&app.world, glam::Vec2::new(at.x, at.z)).unwrap().height;
            assert!(at.y > ground + least, "{at} is over ground at {ground}");
        }
        assert!(eye.distance(at) < 40.0, "the camera comes along: {eye} {at}");
    }
    assert!(app.world.get::<Transform>(car).unwrap().translation.length() > 150.0);
}

/// The meadow sample: grass over its hills as its script has it, and someone who leaves a track in
/// it as they walk.
#[test]
fn the_meadow_sample_is_walked_through() {
    use crate::{
        assets::Assets,
        grass::{Grass, GrassState, Trodden},
        input::{InjectedInput, InputPlugin, KeyCode, Played},
        land::Land,
        physics::{walker::Walker, PhysicsPlugin},
        render::{Image, Mesh, Sky, SkyPlugin},
        time::Time,
        transform::Transform,
    };
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("meadow");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/meadow/Meadow.idl");
    std::fs::copy(script, workspace.dir.join("Meadow.idl")).unwrap();
    let mut app = app();
    app.add_plugins(InputPlugin).add_plugins(PhysicsPlugin).add_plugins(SkyPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
    (0..30).for_each(|_| app.update());
    let grass = app.world.query::<(crate::ecs::Entity, &Grass)>().iter().map(|(entity, grass)| (entity, grass.clone())).next().expect("the grass");
    assert_eq!(grass.1, Grass { tall: 0.55, rises: 40.0, ..Default::default() }, "as its settings say, and the rest as they come");
    assert!(app.world.query::<&Land>().iter().next().is_some_and(|land| land.seed == 3) && app.world.query::<&Sky>().iter().next().is_some_and(|sky| sky.wind == 7.0));
    let since = std::time::Instant::now();
    while !app.world.get::<GrassState>(grass.0).unwrap().ready {
        assert!(since.elapsed().as_secs() < 300, "never ready");
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let one = app.world.query::<(crate::ecs::Entity, &Walker)>().iter().map(|(entity, _)| entity).next().expect("someone");
    let at = |app: &App| app.world.get::<Transform>(one).unwrap().translation;
    let first = at(&app);
    app.world.resource_mut::<InjectedInput>().play(Played::Key(KeyCode::KeyW, true));
    (0..240).for_each(|_| app.update());
    let now = at(&app);
    assert!(now.distance(first) > 4.0, "walked to {now}");
    let middle = glam::Vec2::new(first.x + now.x, first.z + now.z) * 0.5;
    let lies = app.world.resource::<Trodden>().at(middle);
    assert!(lies.length() > 0.4 && lies.dot(glam::Vec2::new(now.x - first.x, now.z - first.z)) > 0.0, "it lies the way they went: {lies}");
}

/// The lake sample: someone wades out into it, its crates and buoys float, and its car goes round
/// through the water and out of it again.
#[test]
fn the_lake_sample_is_waded_into_and_driven_through() {
    use crate::{
        assets::Assets,
        ecs::Entity,
        input::{InjectedInput, InputPlugin, KeyCode, Played},
        physics::{vehicle::Vehicle, walker::Walker, PhysicsPlugin, RigidBody},
        render::{Image, Mesh, SkyPlugin},
        time::Time,
        transform::Transform,
        water::{InWater, Lake, LakeState},
    };
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("lake");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/lake/Lake.idl");
    std::fs::copy(script, workspace.dir.join("Lake.idl")).unwrap();
    let mut app = app();
    app.add_plugins(InputPlugin).add_plugins(PhysicsPlugin).add_plugins(SkyPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
    let since = std::time::Instant::now();
    let lake = loop {
        app.update();
        if let Some((entity, set, _)) = app.world.query::<(Entity, &Lake, &LakeState)>().iter().next().filter(|(.., state)| state.ready) {
            assert_eq!(*set, Lake { across: 40.0, deep: 1.0, ..Default::default() });
            break entity;
        }
        assert!(since.elapsed().as_secs() < 300, "never ready");
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    let level = app.world.get::<LakeState>(lake).unwrap().level;
    let one = app.world.query::<(Entity, &Walker)>().iter().map(|(entity, _)| entity).next().expect("someone");
    let car = app.world.query::<(Entity, &Vehicle)>().iter().map(|(entity, _)| entity).next().expect("a car");
    app.world.resource_mut::<InjectedInput>().play(Played::Key(KeyCode::KeyW, true));
    let (mut wet, mut dry, mut turns, mut last) = (0, 0, 0.0f32, None);
    for _ in 0..60 * 30 {
        app.update();
        let at = *app.world.get::<Transform>(car).unwrap();
        assert!(at.up().y > 0.7, "the car stays on its wheels: {at:?}");
        if app.world.get::<InWater>(car).is_some_and(|water| water.deep > 0.3) { wet += 1 } else { dry += 1 }
        let angle = (at.translation.z + 27.0).atan2(at.translation.x - 20.0);
        turns += last.map_or(0.0, |last: f32| (angle - last + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI);
        last = Some(angle);
    }
    println!("in the water {wet}, out of it {dry}, {turns} round");
    assert!(wet > 200 && dry > 200 && turns.abs() > 5.0, "in the water {wet}, out of it {dry}, {turns} round");
    let at = app.world.get::<Transform>(one).unwrap().translation;
    assert!(app.world.get::<InWater>(one).is_some_and(|water| water.deep > 0.7) && at.z < -14.0, "waded to {at}");
    let floats: Vec<f32> = app.world.query::<(Entity, &Transform, &RigidBody, &InWater)>().iter().filter(|(entity, ..)| *entity != car && *entity != one).map(|(_, at, ..)| at.translation.y - level).collect();
    assert!(floats.len() == 11 && floats.iter().all(|high| (0.0..0.45).contains(high)), "{floats:?}");
}

/// The surfaces sample: every kind it names is one there is, and each piece is made of its own.
#[test]
fn the_surfaces_sample_has_a_piece_of_everything() {
    use crate::{
        asset_server::AssetServer,
        assets::Assets,
        render::{surfaces::MadeOf, Image, Material, Mesh},
    };
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("surfaces");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/surfaces/Surfaces.idl");
    std::fs::copy(script, workspace.dir.join("Surfaces.idl")).unwrap();
    let mut app = app();
    app.add_plugins(crate::physics::PhysicsPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>().init_resource::<AssetServer>();
    app.add_plugins(crate::render::surfaces::SurfacesPlugin);
    app.world.resource_mut::<AssetServer>().cache = false;
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    (0..3).for_each(|_| app.update());
    let mut named: Vec<String> = app.world.query::<&MadeOf>().iter().map(|made| made.what.clone()).collect();
    assert_eq!(named.len(), 19);
    named.sort();
    named.dedup();
    let there: Vec<String> = app.world.resource::<AssetServer>().surfaces().map(str::to_owned).collect();
    assert_eq!(named, there, "a piece of everything there is");
    assert_eq!(app.world.query::<(&MadeOf, &Material)>().iter().count(), 19);
}

/// The day sample: its sky goes from the morning to the night by itself, and its lamps come on
/// with the dark and go out with the day.
#[test]
fn the_day_sample_goes_from_morning_to_night_and_lights_its_lamps() {
    use crate::{
        assets::Assets,
        physics::{vehicle::Vehicle, PhysicsPlugin},
        render::{Image, Material, Mesh, PointLight, Sky, SkyPlugin, SkyState},
        time::Time,
        transform::Transform,
    };
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("day");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/day/Day.idl");
    std::fs::copy(script, workspace.dir.join("Day.idl")).unwrap();
    let mut app = app();
    app.add_plugins(PhysicsPlugin).add_plugins(SkyPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    app.register_type::<PointLight>().register_type::<Material>();
    app.load_scripts(&workspace.dir).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 30.0)));
    let run = |app: &mut App, seconds: u32| (0..seconds * 30).for_each(|_| app.update());
    run(&mut app, 2);
    let car = app.world.query::<(crate::ecs::Entity, &Vehicle)>().iter().map(|(entity, _)| entity).next().expect("a car");
    let at = |app: &App| app.world.get::<Transform>(car).unwrap().translation;
    let (first, sky) = (at(&app), app.world.query::<&Sky>().single().clone());
    assert!(sky.day_minutes == 2.0 && (9.3..9.5).contains(&sky.hour), "{}", sky.hour);
    let lamps = |app: &mut App| app.world.query::<&PointLight>().iter().map(|lamp| lamp.intensity).collect::<Vec<_>>();
    let by_day = lamps(&mut app);
    assert!(by_day.len() == 6 && by_day.iter().all(|light| *light < 0.1), "{by_day:?}");
    // Late in the evening.
    let day = app.world.query::<(crate::ecs::Entity, &Sky)>().iter().map(|(entity, _)| entity).next().unwrap();
    app.world.get_mut::<Sky>(day).unwrap().hour = 20.0;
    run(&mut app, 2);
    let state = app.world.query::<&SkyState>().single().clone();
    assert!(state.sun_height < -10.0 && state.daylight == 0.0, "{state:?}");
    assert!(lamps(&mut app).iter().all(|light| *light > 3.0));
    let now = at(&app);
    assert!(now.distance(first) > 2.0 && now.length() < 25.0 && now.y < 1.5, "the car goes round and has not gone off: {now}");
}

/// What an Idyll script does with words, the clock on the wall and the screen, through mira's
/// bindings: two lines in the bindings' font, today's date where the game is played, and no
/// screen with no window. What it found it says as signals.
const IDYLL_WORDS: &str = r#"
use Mira as M
use Mira (Stage, Term, Vec3, Align)

@export
mira_plugin_load : (api : Int) -> (app : Int) -> Int32 ! Process
mira_plugin_load api app =
  M.load api app (\p ->
    let transform = M.lookupComponent p "mira.Transform"
        kept = M.keep p #[M.componentId transform]
        setup = M.addSystem p "setup" Stage.Startup "words_setup" Nil
    in if setup == 0 then 0 else 0 - 4)

say : M.System -> String -> Bool -> () ! Process
say sys name so = M.setSignalNumber sys name (if so then 1.0 else 0.0)

none : Maybe M.Screen -> Bool
none Nothing = True
none (Just screen) = False

@export
words_setup : (s : Int) -> (user : Int) -> () ! Process
words_setup s user =
  let sys = M.system s user
      transform = M.keptComponent sys 0
      look = M.textLook 7.0 (M.rgb 1.0 0.5 0.0)
      words = M.writeText sys transform (M.aligned Align.Centre look) (Vec3.Vec3 1.0 2.0 3.0) "Hi!\nok"
      wide = say sys "words.wide" (M.textWidth look "Hi!\nok" == 17.0)
      tall = say sys "words.tall" (M.textHeight look "Hi!\nok" == 18.0)
      wrapped = say sys "words.wrapped" (M.wrapText 9 "the way you go is wall" == #["the way", "you go is", "wall"])
      kept = M.setSignalNumber sys "words.root" (if M.entityId words == M.entityId M.noEntity then 0.0 else 1.0)
      clock = M.wallClock sys
      millis = (case clock of M.WallClock.WallClock ms offset -> say sys "clock.millis" (ms == 1798511400000))
      offset = (case clock of M.WallClock.WallClock ms minutes -> M.setSignalNumber sys "clock.offset" (toFloat minutes))
      today = M.localTime sys
      date = M.setSignalNumber sys "clock.date" (toFloat (today.year * 10000 + today.month * 100 + today.day))
      hour = M.setSignalNumber sys "clock.hour" (toFloat today.hour)
      weekday = M.setSignalNumber sys "clock.weekday" (toFloat today.weekday)
      day = M.setSignalNumber sys "clock.day" (toFloat (M.dayNumber sys))
      text = say sys "clock.text" (M.dateText sys == "2026-12-28")
      screen = say sys "screen.none" (none (M.screenSize sys))
  in say sys "screen.aspect" (M.screenAspect sys == 16.0 / 9.0)
"#;

#[test]
fn an_idyll_script_writes_words_and_reads_the_clock_on_the_wall_and_the_screen() {
    use crate::{
        assets::Assets,
        render::{Image, Material, Mesh},
        transform::Transform,
    };
    if !have_idyll() {
        return;
    }
    let workspace = Workspace::new("idyll-words");
    let scripts = workspace.dir.join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join("Words.idl"), IDYLL_WORDS).unwrap();
    let mut app = app();
    app.init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
    // Half past two in the morning of 29 December in UTC, which in New York is the evening
    // of Monday the 28th.
    app.world.insert_resource(super::WallClock { millis: 1_798_511_400_000, utc_offset_minutes: -300 });
    app.load_scripts(&scripts).unwrap();
    assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
    app.update();
    app.update();
    let said = |what: &str| app.world.resource::<crate::signal::Signals>().number(what);
    for what in ["words.wide", "words.tall", "words.wrapped", "words.root", "clock.millis", "clock.text", "screen.none", "screen.aspect"] {
        assert_eq!(said(what), 1.0, "{what}");
    }
    assert_eq!((said("clock.offset"), said("clock.date"), said("clock.hour")), (-300.0, 20261228.0, 21.0));
    assert_eq!((said("clock.weekday"), said("clock.day")), (1.0, 20815.0), "a Monday, 20815 days after 1 January 1970");

    // Five letters, the spaces between lines being nothing: each a picture of the font's,
    // tinted, cut out where it is clear, lying under the words' own entity.
    let letters: Vec<(Material, Transform)> = app.world.query::<(&Material, &Transform)>().iter().map(|(m, t)| (*m, *t)).collect();
    assert_eq!(letters.len(), 5);
    let images = app.world.resource::<Assets<Image>>();
    for (material, _) in &letters {
        assert_eq!(material.alpha_cutoff, Some(0.5));
        assert_eq!((material.color.r, material.color.g, material.color.b), (1.0, 0.5, 0.0));
        let image = images.get(material.base_color_texture.expect("a letter's picture")).unwrap();
        assert_eq!((image.width, image.height, image.pixelated), (24, 36, false), "5 by 8, 4 to a pixel, 2 clear all round");
    }
    // The H's top row, `#...#`, four of the picture's pixels to one of the font's, under
    // the clear edge: inked, clear, clear, clear, inked.
    let alpha = |image: &Image, x: usize, y: usize| image.data[(y * 24 + x) * 4 + 3];
    let h = letters.iter().map(|(m, _)| images.get(m.base_color_texture.unwrap()).unwrap()).any(|image| {
        let row: Vec<u8> = [2, 6, 10, 14, 18].iter().map(|&x| alpha(image, x, 3)).collect();
        row == [255, 0, 0, 0, 255] && (0..24).all(|x| alpha(image, x, 0) == 0 && alpha(image, x, 35) == 0)
    });
    assert!(h, "the H, as the font has it");
    // The first line, `Hi!`, centred on the words' point: 17 pixels of a metre wide, so its
    // first letter's middle is 8.5 - 2.5 to the left.
    let mut across: Vec<f32> = letters.iter().map(|(_, t)| t.translation.x).collect();
    across.sort_by(f32::total_cmp);
    assert!((across[0] + 6.0).abs() < 1e-5, "{across:?}");
}

/// Boxed In, a small puzzle written in Idyll, plays itself from its script: it goes through
/// rounds, boxes itself in, and keeps its best score; today's puzzle, seeded by the date where
/// it is played, has one try and is the same puzzle on another machine that day.
#[test]
fn boxed_in_plays_itself_from_its_script() {
    use crate::{
        assets::Assets,
        audio::SilentAudioPlugin,
        input::{InjectedInput, InputPlugin, KeyCode},
        render::{Image, Mesh},
        save::SaveGames,
        signal::Signals,
    };
    if !have_idyll() {
        return;
    }
    let kept = SaveGames::for_game("BoxedIn").folder().to_path_buf();
    let _ = std::fs::remove_dir_all(&kept);
    let workspace = Workspace::new("boxed-in");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/boxed_in/BoxedIn.idl");
    std::fs::copy(script, workspace.dir.join("BoxedIn.idl")).unwrap();
    let game = |clock: super::WallClock| {
        let mut app = app();
        app.add_plugins(InputPlugin).add_plugins(SilentAudioPlugin).init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
        app.world.insert_resource(clock);
        app.load_scripts(&workspace.dir).unwrap();
        assert!(app.script_problems().next().is_none(), "{:?}", app.script_problems().next());
        app.world.resource_mut::<crate::time::Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 30.0)));
        app.update();
        app
    };
    let said = |app: &App, what: &str| app.world.resource::<Signals>().number(what);
    let monday = super::WallClock { millis: 1_798_511_400_000, utc_offset_minutes: -300 };

    // By itself it begins, plays rounds and is boxed in at last.
    let mut app = game(monday);
    app.world.resource_mut::<Signals>().set("boxed.autoplay", 1.0);
    let (mut rounds, mut frames) = (0.0f64, 0);
    while said(&app, "boxed.games") < 1.0 {
        assert!(frames < 20_000, "no game was over in {frames} frames, at round {rounds}");
        app.update();
        frames += 1;
        rounds = rounds.max(said(&app, "boxed.round"));
    }
    assert!(rounds >= 2.0, "it got through {rounds} rounds");
    // Its camera is there still, though the board has been drawn again and again.
    assert_eq!(app.world.query::<&crate::render::Camera>().iter().count(), 1, "the camera");
    assert_eq!(said(&app, "boxed.phase"), 2.0);
    assert_eq!(said(&app, "boxed.best"), rounds);
    assert_eq!(std::fs::read_to_string(kept.join("best.txt")).unwrap(), format!("{rounds}"));
    assert_eq!(said(&app, "boxed.today"), 20815.0, "today, where it is played, is Monday the 28th");

    // Today's puzzle, played by hand with the keys: it begins, and its first round's squares
    // are the same on two machines that day.
    let today = |app: &mut App| {
        app.world.resource_mut::<Signals>().set("boxed.autoplay", 0.0);
        app.world.resource_mut::<InjectedInput>().tap(KeyCode::KeyT, 2);
        for _ in 0..4 {
            app.update();
        }
        assert_eq!((said(app, "boxed.phase"), said(app, "boxed.daily")), (1.0, 1.0));
    };
    let mut other = game(monday);
    today(&mut app);
    today(&mut other);
    let squares = |app: &App| ["boxed.start", "boxed.exit", "boxed.next_start", "boxed.next_exit"].map(|what| said(app, what));
    assert_eq!(squares(&app), squares(&other));
    assert!(squares(&app).iter().all(|&i| (0.0..63.0).contains(&i)), "{:?}", squares(&app));
    // And it has one try: once it is over, T begins nothing.
    app.world.resource_mut::<Signals>().set("boxed.autoplay", 1.0);
    while said(&app, "boxed.phase") == 1.0 {
        app.update();
    }
    app.world.resource_mut::<Signals>().set("boxed.autoplay", 0.0);
    let games = said(&app, "boxed.games");
    app.world.resource_mut::<InjectedInput>().tap(KeyCode::KeyT, 2);
    for _ in 0..4 {
        app.update();
    }
    assert_eq!((said(&app, "boxed.phase"), said(&app, "boxed.games")), (2.0, games), "today's is played once");
    let _ = std::fs::remove_dir_all(&kept);
}
