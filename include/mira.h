/*
 * mira native plugin interface, version 1.
 *
 * A plugin is a shared library (.dylib / .so / .dll) written in any language that can export
 * C functions. It exports three symbols:
 *
 *     uint32_t mira_plugin_abi_version(void);   // return MIRA_ABI_VERSION
 *     int32_t  mira_plugin_load(const MiraApi *api, MiraApp *app);   // 0 on success
 *     void     mira_plugin_unload(void);        // optional
 *     uint32_t mira_plugin_flags(void);         // optional; MIRA_PLUGIN_* flags
 *
 * `mira_plugin_load` is called when the plugin is first loaded and again every time it is
 * hot-reloaded. In it, register components and systems through `api`. Keep the `api` pointer:
 * it stays valid until `mira_plugin_unload` returns.
 *
 * What survives a reload: every component value, and every block handed out by `state`. What
 * does not: the plugin's own globals. Put anything that must persist in a component or state.
 *
 * Rules:
 *   - Functions taking a MiraApp* may only be called inside mira_plugin_load.
 *   - Functions taking a MiraSystem* may only be called inside that system's `run` callback.
 *   - Everything happens on the thread that called you. Do not keep MiraApp* or MiraSystem*.
 *   - Component pointers from a query are valid until the system returns.
 *   - Strings are UTF-8 with an explicit length; they need not be NUL-terminated.
 */
#ifndef MIRA_H
#define MIRA_H

#include <stddef.h>
#include <stdint.h>

/* Windows' own headers define `near` and `far` as nothing, left over from sixteen-bit
 * pointers. A camera here has a near and a far distance, so a plugin that has taken those
 * headers in gives the two words back. */
#ifdef near
#undef near
#endif
#ifdef far
#undef far
#endif

#ifdef __cplusplus
extern "C" {
#endif

#define MIRA_ABI_VERSION 1u

/* Returned by the optional mira_plugin_flags.
 *
 * KEEP_LOADED: never unmap this library, even after a newer version replaces it. For
 * languages whose runtime can't be unloaded (Go, say): their garbage collector keeps
 * pointers into every library it has run. Old versions are no longer called; they only cost
 * memory, once per reload. */
#define MIRA_PLUGIN_KEEP_LOADED 1u

/* An entity handle. Stays valid until the entity is despawned; never reused afterwards. */
typedef uint64_t MiraEntity;
#define MIRA_ENTITY_NONE UINT64_MAX

/* A component handle, from component_register or component_lookup. 0 is "no component". */
typedef uint32_t MiraComponent;

typedef struct MiraApp MiraApp;       /* opaque: the app being set up */
typedef struct MiraSystem MiraSystem; /* opaque: one run of one system */

/* When in the frame a system runs. */
enum {
    MIRA_STAGE_STARTUP = 0,      /* once, the first time the plugin is loaded */
    MIRA_STAGE_FIRST = 1,
    MIRA_STAGE_PRE_UPDATE = 2,
    MIRA_STAGE_FIXED_UPDATE = 3, /* fixed timestep; may run 0..n times per frame */
    MIRA_STAGE_UPDATE = 4,
    MIRA_STAGE_POST_UPDATE = 5,
    MIRA_STAGE_LAST = 6
};

/* How a system uses a component. READ, WRITE, MAYBE_READ and MAYBE_WRITE terms yield a
 * pointer per entity, in the order they are listed; the rest only filter. WRITE and
 * MAYBE_WRITE mark the value as changed.
 *   READ, WRITE    only entities that have it, and a pointer to it
 *   WITH, WITHOUT  only entities that have it, or that haven't
 *   MAYBE_READ, MAYBE_WRITE  keep no entity out: a pointer to it, or NULL where it isn't
 *   CHANGED        only entities whose value was added or changed since the system last ran
 *   ADDED          only entities whose value was added since the system last ran
 * A system's first run finds everything added and changed. */
enum {
    MIRA_READ = 0,
    MIRA_WRITE = 1,
    MIRA_WITH = 2,
    MIRA_WITHOUT = 3,
    MIRA_MAYBE_READ = 4,
    MIRA_MAYBE_WRITE = 5,
    MIRA_CHANGED = 6,
    MIRA_ADDED = 7
};

/* Keys, by position on a US keyboard (so WASD is the same four keys on every layout). */
enum {
    MIRA_KEY_A = 0, /* letters are consecutive: MIRA_KEY_A + ('w' - 'a') is W */
    MIRA_KEY_Z = 25,
    MIRA_KEY_0 = 26, /* the digit row, consecutive */
    MIRA_KEY_9 = 35,
    MIRA_KEY_SPACE = 36,
    MIRA_KEY_ENTER = 37,
    MIRA_KEY_ESCAPE = 38,
    MIRA_KEY_TAB = 39,
    MIRA_KEY_BACKSPACE = 40,
    MIRA_KEY_LEFT = 41,
    MIRA_KEY_RIGHT = 42,
    MIRA_KEY_UP = 43,
    MIRA_KEY_DOWN = 44,
    MIRA_KEY_LEFT_SHIFT = 45,
    MIRA_KEY_RIGHT_SHIFT = 46,
    MIRA_KEY_LEFT_CONTROL = 47,
    MIRA_KEY_RIGHT_CONTROL = 48,
    MIRA_KEY_LEFT_ALT = 49,
    MIRA_KEY_RIGHT_ALT = 50,
    MIRA_KEY_F1 = 51, /* F1 to F12, consecutive */
    MIRA_KEY_F12 = 62
};

enum {
    MIRA_MOUSE_LEFT = 0,
    MIRA_MOUSE_RIGHT = 1,
    MIRA_MOUSE_MIDDLE = 2
};

/* A mesh handle. 0 is "no mesh". */
typedef uint32_t MiraMesh;

enum {
    MIRA_SHAPE_CUBE = 0,   /* a: edge length */
    MIRA_SHAPE_SPHERE = 1, /* a: radius */
    MIRA_SHAPE_PLANE = 2   /* a: edge length; flat, facing up */
};

/* For `system_order`. */
enum { MIRA_BEFORE = 0, MIRA_AFTER = 1 };

/* For `image_create`: drawn with each pixel a crisp square however far it is enlarged (for
 * pixel art), and read as plain numbers rather than sRGB colour (for data, such as normals). */
enum { MIRA_IMAGE_PIXELATED = 1, MIRA_IMAGE_LINEAR = 2 };

/* For the setting `view_mode`. */
enum {
    MIRA_VIEW_LIT = 0,
    MIRA_VIEW_UNLIT = 1, /* each surface in its own colour, with no light or shadow on it */
    MIRA_VIEW_LIGHTING_ONLY = 2,
    MIRA_VIEW_NORMALS = 3,
    MIRA_VIEW_WIREFRAME = 4
};

/* What `action_state` says of an action. */
enum { MIRA_ACTION_DOWN = 1, MIRA_ACTION_PRESSED = 2, MIRA_ACTION_RELEASED = 4 };

/* How a signal is worked out from its inputs, for `signal_define`. */
enum {
    MIRA_SIGNAL_AND = 0,
    MIRA_SIGNAL_OR = 1,
    MIRA_SIGNAL_NOT = 2,
    MIRA_SIGNAL_COUNT = 3,            /* how many inputs are true */
    MIRA_SIGNAL_SUM = 4,
    MIRA_SIGNAL_SELECT = 5,           /* input 1 if input 0 is true, else input 2 */
    MIRA_SIGNAL_TIMER = 6,            /* seconds input 0 has been true; input 1 resets */
    MIRA_SIGNAL_HELD_FOR = 7,         /* true once input 0 has been true for `param` seconds */
    MIRA_SIGNAL_LESS = 8,             /* input 0 against input 1, and so on below */
    MIRA_SIGNAL_LESS_OR_EQUAL = 9,
    MIRA_SIGNAL_EQUAL = 10,
    MIRA_SIGNAL_GREATER_OR_EQUAL = 11,
    MIRA_SIGNAL_GREATER = 12,
    /* A setting: a value that stands until someone changes it, in the graph or in the
     * rules' text. No inputs; param is the number, or for a truth, 0 for false. */
    MIRA_SIGNAL_NUMBER = 13,
    MIRA_SIGNAL_TRUTH = 14
};

typedef struct MiraVertex {
    float position[3];
    float normal[3];
    float uv[2];
} MiraVertex;

/* How a surface looks. Colors are linear RGB(A). */
typedef struct MiraMaterial {
    float color[4];
    float emissive[3]; /* light the surface gives off itself */
    float roughness;   /* 0 mirror-smooth .. 1 matte */
    float metallic;    /* 0 or 1, usually */
} MiraMaterial;

/* What one field of a component holds, for component_describe. */
enum {
    MIRA_FIELD_F32 = 0,
    MIRA_FIELD_F64 = 1,
    MIRA_FIELD_I32 = 2,
    MIRA_FIELD_I64 = 3,
    MIRA_FIELD_U8 = 4,
    MIRA_FIELD_U32 = 5,
    MIRA_FIELD_BOOL = 6,  /* one byte; zero is false */
    MIRA_FIELD_ENTITY = 7 /* a MiraEntity; scenes keep it pointing at the right entity */
};

/* One field of a component: `count` values of one type (more than one for a vector or an
 * array), starting `offset` bytes into the component. */
typedef struct MiraField {
    const char *name;
    size_t name_len;
    uint32_t type;
    uint32_t count;
    size_t offset;
} MiraField;

/* An image handle, from image_load. 0 is "no image". */
typedef uint32_t MiraImage;

/* A sound, from sound_load or sound_tone. 0 is "no sound". */
typedef uint32_t MiraSound;
/* A sound that is playing, from sound_play. 0 is "none". */
typedef uint64_t MiraVoice;

/* A kind of block, from voxel_block: 0 is air. MIRA_BLOCK_UNKNOWN is no such kind, or a
 * place in the world not made yet. */
typedef uint32_t MiraBlock;
#define MIRA_BLOCK_UNKNOWN 0xFFFFFFFFu

/* What a ray through the blocks met. */
typedef struct MiraVoxelHit {
    int32_t block[3];  /* the solid block it met */
    int32_t normal[3]; /* the face it met, pointing out of the block; 0 0 0 if it began inside */
    float distance;
    MiraBlock kind;
} MiraVoxelHit;

/* An event type handle, from event_register. 0 is "no event". */
typedef uint32_t MiraEvent;

typedef struct MiraCamera {
    float fov_y;     /* vertical field of view, in radians */
    float near;      /* nearest distance drawn */
    uint32_t active; /* the first active camera is the one that is drawn */
} MiraCamera;

/* A sun-like light, shining along the forward direction (-Z) of the entity's transform. */
typedef struct MiraLight {
    float color[3];
    float intensity;
    uint32_t shadows;
} MiraLight;

enum {
    MIRA_COLLIDER_SPHERE = 0,  /* size[0]: radius */
    MIRA_COLLIDER_BOX = 1,     /* size: half extents along x, y, z */
    MIRA_COLLIDER_CAPSULE = 2, /* size[0]: radius, size[1]: height; upright */
    MIRA_COLLIDER_GROUND = 3   /* everything below the entity's position */
};

/* Makes an entity solid. Without a body it never moves. */
typedef struct MiraCollider {
    uint32_t shape;
    float size[3];
    float friction;
    float restitution; /* bounciness, 0 to 1 */
    uint32_t sensor;   /* nonzero: detects overlaps but blocks nothing */
} MiraCollider;

enum {
    MIRA_BODY_DYNAMIC = 0,   /* moved by gravity, forces and collisions */
    MIRA_BODY_KINEMATIC = 1, /* moved only by its velocity; pushes, is never pushed */
    MIRA_BODY_ANIMATED = 2   /* moved by setting its transform; pushes, is never pushed */
};

/* Makes an entity with a collider move. */
typedef struct MiraBody {
    uint32_t kind;
    float mass; /* kilograms; 0 to work it out from the collider's size */
    float velocity[3];
    uint32_t lock_rotation; /* nonzero keeps it upright */
} MiraBody;

typedef struct MiraRayHit {
    MiraEntity entity;
    float point[3];
    float normal[3];
    float distance;
} MiraRayHit;

/* The engine's "mira.Contact" event: two colliders touched during a physics step. */
typedef struct MiraContact {
    MiraEntity a;
    MiraEntity b;
    float point[3];
    float normal[3]; /* from a toward b */
    float impulse;   /* how hard, in newton-seconds */
} MiraContact;

enum {
    MIRA_LOG_ERROR = 1,
    MIRA_LOG_WARN = 2,
    MIRA_LOG_INFO = 3,
    MIRA_LOG_DEBUG = 4
};

typedef struct MiraTerm {
    MiraComponent component;
    uint32_t access; /* MIRA_READ, MIRA_WRITE, MIRA_WITH, MIRA_WITHOUT, MIRA_MAYBE_READ,
                        MIRA_MAYBE_WRITE, MIRA_CHANGED or MIRA_ADDED */
} MiraTerm;

typedef void (*MiraSystemFn)(MiraSystem *system, void *user);

/* A hook: called at a moment of a component's (see hook_add), with the entity it is about.
 * `system` is as a system's, with no query: it may queue work (applied when the hook
 * returns), set signals, read and set components by name, and fail. */
typedef void (*MiraHookFn)(MiraSystem *system, MiraEntity entity, void *user);

/* A hook's moment: a component arriving on an entity that hadn't one (not one replaced), or
 * about to leave an entity, by removal or because the entity is despawned (it is still there
 * to be read). */
enum {
    MIRA_HOOK_ADDED = 0,
    MIRA_HOOK_REMOVED = 1
};

typedef struct MiraSystemDesc {
    const char *name; /* unique within the plugin; a reloaded system replaces its namesake */
    size_t name_len;
    uint32_t stage;
    uint32_t reserved; /* set to 0 */
    MiraSystemFn run;
    void *user; /* passed back to `run` */
    const MiraTerm *terms; /* the entities the system visits; may be empty */
    size_t term_count;
} MiraSystemDesc;

/* ---- components the engine exports ---- */

/* "mira.Transform": position, rotation (a unit quaternion, x y z w) and scale, relative to the
 * entity's parent. 48 bytes, 16-byte aligned. */
typedef struct MiraTransform {
    float translation[3];
    float _pad0;
#if defined(__cplusplus)
    alignas(16) float rotation[4];
#else
    _Alignas(16) float rotation[4];
#endif
    float scale[3];
    float _pad1;
} MiraTransform;

/* The functions the engine provides. `size` is sizeof(MiraApi) as the engine sees it; a newer
 * engine may append functions, so check `size` before using one that is not in version 1. */
typedef struct MiraApi {
    uint32_t abi_version;
    uint32_t size;

    void (*log)(uint32_t level, const char *message, size_t len);

    /* ---- inside mira_plugin_load ---- */

    /* Defines a component, or finds the one this name already has. Values are plain bytes of
     * the given size and alignment. `drop`, if not NULL, is called on a value before it is
     * discarded. Returns 0 on failure. */
    MiraComponent (*component_register)(MiraApp *app, const char *name, size_t name_len,
                                        size_t size, size_t align, void (*drop)(void *value));

    /* Finds a component defined by the engine or another plugin, e.g. "mira.Transform".
     * Writes its size and alignment if the pointers are not NULL. Returns 0 if unknown. */
    MiraComponent (*component_lookup)(MiraApp *app, const char *name, size_t name_len,
                                      size_t *size, size_t *align);

    /* A zero-initialized block that lives as long as the app and survives reloads. Asking
     * again with the same name returns the same block (a fresh one if the size changed). */
    void *(*state)(MiraApp *app, const char *name, size_t name_len, size_t size, size_t align);

    /* Adds a system. Returns 0 on success. */
    int32_t (*system_add)(MiraApp *app, const MiraSystemDesc *desc);

    /* ---- inside a system ---- */

    float (*delta_seconds)(MiraSystem *system);    /* frame time, or the fixed timestep */
    double (*elapsed_seconds)(MiraSystem *system); /* since the app started */

    /* Advances to the next matching entity. Writes one pointer per READ, WRITE, MAYBE_READ
     * or MAYBE_WRITE term into `components`, in the order listed (NULL for a MAYBE term the
     * entity is without). Returns 0 when there are no more. */
    uint8_t (*query_next)(MiraSystem *system, MiraEntity *entity, void **components);

    /* Looks up one entity directly. Returns 0 if it does not match the system's terms. */
    uint8_t (*query_get)(MiraSystem *system, MiraEntity entity, void **components);

    /* These take effect when the system returns. */
    MiraEntity (*spawn)(MiraSystem *system);
    void (*despawn)(MiraSystem *system, MiraEntity entity);
    /* Copies `value` (the component's size in bytes) onto the entity, replacing any old one. */
    void (*insert)(MiraSystem *system, MiraEntity entity, MiraComponent component,
                   const void *value);
    void (*remove)(MiraSystem *system, MiraEntity entity, MiraComponent component);

    /* ---- more queries (inside mira_plugin_load, after the system is added) ---- */

    /* Gives a system another query, besides the one in its description (which is query 0).
     * Returns the new query's number (1, 2, ...) or a negative number on failure. Two queries
     * in one system may not both reach the same component unless one of them only reads, or
     * WITH/WITHOUT terms guarantee they never match the same entity. */
    int32_t (*system_add_query)(MiraApp *app, const char *system, size_t system_len,
                                const MiraTerm *terms, size_t term_count);

    /* ---- inside a system ---- */

    /* As query_next and query_get, for a numbered query. Each query keeps its own place. */
    uint8_t (*query_next_in)(MiraSystem *system, uint32_t query, MiraEntity *entity,
                             void **components);
    uint8_t (*query_get_in)(MiraSystem *system, uint32_t query, MiraEntity entity,
                            void **components);
    /* Starts a query again from its first entity. */
    void (*query_rewind)(MiraSystem *system, uint32_t query);

    /* Input. "down" is held now; "pressed" and "released" are true only on the frame the key
     * or button changed. */
    uint8_t (*key_down)(MiraSystem *system, uint32_t key);
    uint8_t (*key_pressed)(MiraSystem *system, uint32_t key);
    uint8_t (*key_released)(MiraSystem *system, uint32_t key);
    uint8_t (*mouse_down)(MiraSystem *system, uint32_t button);
    uint8_t (*mouse_pressed)(MiraSystem *system, uint32_t button);
    /* Writes how far the mouse moved this frame, in pixels, as x then y. */
    void (*mouse_motion)(MiraSystem *system, float *delta);

    /* Meshes. Create one once (in a STARTUP system, keeping the handle in state) and share it
     * between entities. Triangles wind counter-clockwise seen from the front. Returns 0 on
     * failure. */
    MiraMesh (*mesh_shape)(MiraSystem *system, uint32_t shape, float a);
    MiraMesh (*mesh_create)(MiraSystem *system, const MiraVertex *vertices, size_t vertex_count,
                            const uint32_t *indices, size_t index_count);

    /* Makes an entity visible: what it is drawn as, and with what surface. Like the other
     * changes, these take effect when the system returns. The entity also needs a
     * mira.Transform. */
    void (*set_mesh)(MiraSystem *system, MiraEntity entity, MiraMesh mesh);
    void (*set_material)(MiraSystem *system, MiraEntity entity, const MiraMaterial *material);

    /* ---- events (register inside mira_plugin_load) ---- */

    /* Defines an event type, or finds the one this name already has: `size` bytes each. Any
     * plugin that knows the name can send and read it; that is how plugins talk to each
     * other. The engine's own events are found the same way ("mira.Contact"). Returns 0 on
     * failure, including the name existing with a different size. */
    MiraEvent (*event_register)(MiraApp *app, const char *name, size_t name_len, size_t size);

    /* ---- inside a system ---- */

    /* Sends an event, copying `size` bytes from `value`. Systems that run later this frame,
     * and every system next frame, can read it. */
    void (*event_send)(MiraSystem *system, MiraEvent event, const void *value);
    /* Copies the next event this system has not yet read into `value`. Returns 0 when there
     * are no more. Each system reads each event once. */
    uint8_t (*event_next)(MiraSystem *system, MiraEvent event, void *value);

    /* The scene. Like set_mesh, these take effect when the system returns, and the entity
     * also needs a mira.Transform. */
    void (*set_camera)(MiraSystem *system, MiraEntity entity, const MiraCamera *camera);
    void (*set_light)(MiraSystem *system, MiraEntity entity, const MiraLight *light);
    /* Light arriving from every direction: an RGB colour and a strength. */
    void (*set_ambient)(MiraSystem *system, const float *color, float intensity);
    void (*set_window_title)(MiraSystem *system, const char *title, size_t len);

    /* Physics. These do nothing, and the queries find nothing, in an app without physics. */
    void (*set_collider)(MiraSystem *system, MiraEntity entity, const MiraCollider *collider);
    void (*set_body)(MiraSystem *system, MiraEntity entity, const MiraBody *body);
    /* A sudden push on a dynamic body: three floats, in newton-seconds. */
    void (*apply_impulse)(MiraSystem *system, MiraEntity entity, const float *impulse);
    void (*set_velocity)(MiraSystem *system, MiraEntity entity, const float *velocity);
    /* Writes the body's velocity as three floats. Returns 0 if the entity has no body. */
    uint8_t (*velocity)(MiraSystem *system, MiraEntity entity, float *velocity);
    /* The first collider a ray meets within `max_distance`, as things stood after the last
     * physics step. `direction` need not be normalized. Returns 0 if it meets nothing. */
    uint8_t (*raycast)(MiraSystem *system, const float *origin, const float *direction,
                       float max_distance, MiraRayHit *hit);

    /* ---- describing components (inside mira_plugin_load) ---- */

    /* Says what fields a component this plugin registered has. From then on the engine can
     * save it in scenes, load it back, and show it in an inspector, like its own components.
     * Bytes that no field covers are not saved, and load as zero. Returns 0 on success. */
    int32_t (*component_describe)(MiraApp *app, MiraComponent component, const MiraField *fields,
                                  size_t field_count);

    /* ---- files (inside a system) ---- */

    /* Loads an image by name: a PNG or JPEG path relative to the app's asset folder, with
     * "?linear" appended for data such as normal maps. The same name always gives the same
     * handle. The image arrives a moment later; until then it draws as plain white. */
    MiraImage (*image_load)(MiraSystem *system, const char *name, size_t len);
    /* Sets the textures of an entity's material (giving it a default material if it has
     * none). Pass 0 for a texture to leave that one unset. */
    void (*set_textures)(MiraSystem *system, MiraEntity entity, MiraImage base_color,
                         MiraImage normal, MiraImage metallic_roughness);
    /* Spawns a glTF model (.gltf or .glb) by name: one new entity at `transform`, with a
     * child entity for each part of the model. Returns the new entity at once; the parts
     * appear when the system returns. */
    MiraEntity (*spawn_model)(MiraSystem *system, const char *name, size_t len,
                              const MiraTransform *transform);

    /* ---- hierarchy (inside a system; these take effect when it returns) ---- */

    /* Makes `child` a child of `parent`: its transform becomes relative to the parent's.
     * Pass MIRA_ENTITY_NONE as the parent to make it a root again. */
    void (*set_parent)(MiraSystem *system, MiraEntity child, MiraEntity parent);
    /* Despawns an entity and everything below it (a model and its parts, say). */
    void (*despawn_tree)(MiraSystem *system, MiraEntity entity);

    /* ---- prefabs (inside a system) ---- */

    /* Spawns an instance of a prefab by name (a scene file relative to the app's asset
     * folder, or a name the app gave a scene): one new entity at `transform`, with the
     * prefab's entities below it. Returns the new entity at once; its contents appear on
     * the next frame, and are rebuilt whenever the prefab's file is saved again. */
    MiraEntity (*spawn_prefab)(MiraSystem *system, const char *name, size_t len,
                               const MiraTransform *transform);

    /* ---- failures (inside a system) ---- */

    /* Says that this run of the system has failed: an exception was thrown, an assertion
     * did not hold. `trace` is whatever the language can say about where (a stack, a source
     * location), and may be empty. Call it and return. In a debug build the engine then
     * pauses the game with the message and trace on show and leaves the system out until the
     * plugin is reloaded; otherwise it logs them. What the system queued this run (spawns,
     * inserts) is dropped. Language bindings call this for you when a system throws. */
    void (*system_fail)(MiraSystem *system, const char *message, size_t len, const char *trace,
                        size_t trace_len);

    /* ---- signals (inside a system) ----
     * Values derived from the world and from each other, which the engine keeps true; see
     * docs/SIGNALS.md. A plugin gives the graph its own facts by setting signals from a
     * system, builds rules on them as data, and reads any signal by name. */

    /* States a fact: sets a signal to a truth (`number` 0: any `value` but 0 is true) or to
     * a number (`number` 1), defining it if need be. It is a source, as what the game's own
     * code gives the graph is: not among the rules that are kept or written as text. For a
     * setting that anyone may change afterwards, define a rule with MIRA_SIGNAL_NUMBER or
     * MIRA_SIGNAL_TRUTH. Takes effect when the system returns. */
    void (*signal_set)(MiraSystem *system, const char *name, size_t len, double value,
                       uint32_t number);
    /* Reads a signal as of its last update: returns 0 if there is none, else 1 and writes
     * its value to `out` (a truth as 1 or 0). */
    uint32_t (*signal_get)(MiraSystem *system, const char *name, size_t len, double *out);
    /* Defines a signal worked out from others, or replaces its definition, when the system
     * returns. `op` is a MIRA_SIGNAL_ value; `inputs` is the input signals' names separated
     * by spaces; `param` is the seconds of MIRA_SIGNAL_HELD_FOR, and ignored otherwise. */
    void (*signal_define)(MiraSystem *system, const char *name, size_t len, uint32_t op,
                          double param, const char *inputs, size_t inputs_len);

    /* ---- more of the engine (appended; check `size` before using them) ---- */

    /* Makes the entity an orthographic camera (it also needs a transform): the view is
     * `height` metres of the world tall and things don't shrink with distance. `near` and
     * `far` bound what is drawn; `active` as for set_camera. Inside a system; takes effect
     * when it returns. */
    void (*set_camera_orthographic)(MiraSystem *system, MiraEntity entity, float height,
                                    float near, float far, uint32_t active);

    /* During load: says that one of this plugin's systems runs before (MIRA_BEFORE) or
     * after (MIRA_AFTER) another, within their stage. `other` is another of this plugin's
     * systems by the name it was added under, or any system or set by its full name
     * ("otherplugin::system", a set such as "signals"). Naming something that isn't in the
     * stage does nothing. Returns 0, or -1 if `name` isn't a system this plugin has added. */
    int32_t (*system_order)(MiraApp *app, const char *name, size_t len, uint32_t relation,
                            const char *other, size_t other_len);

    /* ---- sound (inside a system) ----
     * These do nothing, and return 0, in an app without sound. */

    /* A plain tone of `hertz` lasting `seconds`: a sound made here, for a beep or a note.
     * The same two numbers always give the same sound. */
    MiraSound (*sound_tone)(MiraSystem *system, float hertz, float seconds);
    /* Loads a sound by name: a WAV or Ogg Vorbis path relative to the app's asset folder.
     * The same name always gives the same sound. Returns 0 if it cannot be read. */
    MiraSound (*sound_load)(MiraSystem *system, const char *name, size_t len);
    /* Plays a sound at once, as it is, not from anywhere in the world. `volume` is 1 as it
     * was recorded; `pan` runs from -1 (the left ear) to 1; `pitch` is 1 as recorded, 2 an
     * octave up; `looping` not 0 has it begin again when it ends. Returns what is playing. */
    MiraVoice (*sound_play)(MiraSystem *system, MiraSound sound, float volume, float pan,
                            float pitch, uint32_t looping);
    /* Stops what is playing, when the system returns. */
    void (*sound_stop)(MiraSystem *system, MiraVoice voice);
    /* 1 while the voice is still playing, 0 once it has ended or been stopped. */
    uint32_t (*sound_playing)(MiraSystem *system, MiraVoice voice);
    /* Makes the entity give off a sound from where it is (it also needs a transform): louder
     * the nearer the listener, silent beyond `range` metres, and to the side it is on. Takes
     * effect when the system returns. */
    void (*set_sound_source)(MiraSystem *system, MiraEntity entity, MiraSound sound,
                             float volume, float range, uint32_t looping);
    /* Makes the entity the ears that sources are heard by: usually the camera. */
    void (*set_listener)(MiraSystem *system, MiraEntity entity);
    /* How loud everything is: 1 as it is, 0 silent. */
    void (*set_master_volume)(MiraSystem *system, float volume);

    /* ---- parts of the engine a game needs (inside mira_plugin_load) ---- */

    /* Says the game needs a part of the engine that not every game has: "voxels" (terrain of
     * blocks, made and streamed around a chunk viewer). The engine adds it once the plugin has
     * loaded, if it is not there already. Ask the first time the plugin loads: a part added
     * after the game has started is not drawn. Returns 0, or -1 for a part there is none of. */
    int32_t (*require)(MiraApp *app, const char *part, size_t len);

    /* ---- voxels (inside a system; these find nothing in a game without them) ---- */

    /* The kind of block with a name ("air", "grass", "dirt", "stone", "sand"), or
     * MIRA_BLOCK_UNKNOWN. */
    MiraBlock (*voxel_block)(MiraSystem *system, const char *name, size_t len);
    /* The kind of block at a place, or MIRA_BLOCK_UNKNOWN where the world is not made yet. */
    MiraBlock (*voxel_get)(MiraSystem *system, int32_t x, int32_t y, int32_t z);
    /* Puts a kind of block at a place (0, air, takes one away), when the system returns.
     * Nothing happens where the world is not made yet. */
    void (*voxel_set)(MiraSystem *system, int32_t x, int32_t y, int32_t z, MiraBlock block);
    /* 1 if the block at a place is solid, or the world is not made there yet; else 0. */
    uint32_t (*voxel_solid)(MiraSystem *system, int32_t x, int32_t y, int32_t z);
    /* The first solid block along a ray within `max_distance`, cell by cell so nothing is
     * missed. `direction` need not be normalized. Returns 0 if it meets none. */
    uint8_t (*voxel_raycast)(MiraSystem *system, const float *origin, const float *direction,
                             float max_distance, MiraVoxelHit *hit);
    /* Makes the entity the one the world is made around (it also needs a transform), when the
     * system returns: usually the camera. */
    void (*set_chunk_viewer)(MiraSystem *system, MiraEntity entity);

    /* ---- the window and the game ---- */

    /* Holds the pointer to the window and hides it, for looking about with the mouse, or lets
     * it go. Does nothing with no window. */
    void (*set_cursor_grabbed)(MiraSystem *system, uint32_t grabbed);
    /* 1 while the pointer is held. */
    uint32_t (*cursor_grabbed)(MiraSystem *system);
    /* Ends the game after this frame. */
    void (*quit)(MiraSystem *system);

    /* ---- pictures and sounds made by the plugin (inside a system) ---- */

    /* An image made from width x height pixels, four bytes each (red, green, blue,
     * alpha), row by row from the top. `flags` is MIRA_IMAGE_ values. It is kept under `name`:
     * the same name gives the same image every time, its pixels made anew from these, so a
     * reloaded plugin has the images it had. Returns 0 if it cannot be made. */
    MiraImage (*image_create)(MiraSystem *system, const char *name, size_t len, uint32_t width,
                              uint32_t height, const uint8_t *rgba, uint32_t flags);
    /* Draws the entity's surface only where its picture's alpha reaches cutoff (0 to 1),
     * and not at all elsewhere, as for a sprite cut out of its background; a cutoff below 0
     * draws it all. When the system returns; the entity is given a material if it has none. */
    void (*set_alpha_cutoff)(MiraSystem *system, MiraEntity entity, float cutoff);
    /* A sound made from count samples, each from -1 to 1, channels to a frame (1 or 2,
     * interleaved), `rate` frames a second. Kept under `name` as images are: the first time a
     * name is asked for it is made, and every time after it is the same sound. Returns 0 if
     * it cannot be made. */
    MiraSound (*sound_create)(MiraSystem *system, const char *name, size_t len, uint32_t rate,
                              uint32_t channels, const float *samples, size_t count);

    /* ---- settings (inside mira_plugin_load) ---- */

    /* Sets one of the engine's settings by name, before the game runs: how it looks, and how
     * it is played. Returns 0, or -1 if there is no such setting or the app has none.
     *   game_mode       2 for a 2D game, 3 for a 3D one, with that mode's look (docs/MODES.md)
     *   view_mode       MIRA_VIEW_ values: lit, or each surface in its own colour, unlit
     *   ray_tracing     0 or 1: whether light is traced, where the graphics can
     *   multisampling   0 or 1: whether edges are smoothed
     *   taa             0 or 1: whether frames are blended over time
     *   bloom, vignette, grain, sharpen, exposure, contrast, saturation, render_scale:
     *                   as the post-processing has them (0 turns the first four off)
     *   mouse_as_finger 0 or 1: whether the left mouse button stands for a finger
     *   swipe_distance  how far a finger goes to have swiped, in pixels
     * The graphics are opened with what the first three say: set them while loading. */
    int32_t (*setting)(MiraApp *app, const char *name, size_t len, double value);

    /* ---- input actions ---- */

    /* During load: binds an action, by name, to a key, a mouse button, a swipe, a tap or a
     * controller's button, besides what it is bound to already. The binding is named as the
     * engine writes bindings down: `KeyW`, `Space`, `ArrowUp`, `MouseLeft`, `SwipeUp`,
     * `SwipeDown`, `SwipeLeft`, `SwipeRight`, `Tap`, `PadSouth`; and for a game steered on a
     * screen, `DragUp`, `DragDown`, `DragLeft`, `DragRight` (a finger held on the left half
     * and drawn that way: a stick), `TouchLeft`, `TouchRight`, `Touch` (a finger held down on a
     * half, or anywhere) and `TapLeft`, `TapRight`; and two fingers moving apart or together
     * (`PinchOut`, `PinchIn`) or turning (`TwistRight`, clockwise, and `TwistLeft`), held while
     * they do. Returns 0, or -1 for a binding with no such name or an app without actions. */
    int32_t (*action_bind)(MiraApp *app, const char *action, size_t action_len,
                           const char *binding, size_t binding_len);
    /* During load: binds an axis to a pair, the first pulling it toward -1 and the second
     * toward 1. Returns 0, or -1 as action_bind does. */
    int32_t (*action_bind_axis)(MiraApp *app, const char *axis, size_t axis_len,
                                const char *less, size_t less_len, const char *more,
                                size_t more_len);
    /* Inside a system: an action's state, as MIRA_ACTION_ bits: held, pressed this frame, let
     * go this frame. A swipe or a tap is held for the frame it happens. */
    uint32_t (*action_state)(MiraSystem *system, const char *action, size_t len);
    /* Inside a system: where an axis is, from -1 to 1. */
    float (*action_value)(MiraSystem *system, const char *axis, size_t len);

    /* ---- the game's own files ---- */

    /* Writes a small file, `name`, into the folder the system keeps the game's own files in
     * for the person playing (its saved games' folder: see SaveGames::for_game), at once and
     * whole. `game` names the game; `name` is a file's name, with no folders in it. Returns 0,
     * or -1 if it could not be written. */
    int32_t (*file_write)(MiraSystem *system, const char *game, size_t game_len,
                          const char *name, size_t name_len, const uint8_t *data, size_t len);
    /* Reads such a file into out, up to capacity bytes. Returns the file's whole length
     * (more than capacity if it did not all fit; ask again with room for it), or -1 if
     * there is no such file. */
    int64_t (*file_read)(MiraSystem *system, const char *game, size_t game_len, const char *name,
                         size_t name_len, uint8_t *out, size_t capacity);

    /* ---- the pointer ---- */

    /* Where the pointer (the mouse over the window, or else the first finger down) points on
     * the level plane at `height`, as the active camera sees it at the start of the frame:
     * writes three floats and returns 1, or returns 0 with no pointer, window or camera, or
     * when it points away from the plane. */
    uint8_t (*pointer_on_ground)(MiraSystem *system, float height, float *out);

    /* ---- any registered component, as data ---- */

    /* Sets a component the engine registered (or a plugin described), by its name, such as
     * "mira.AnimationGraph", "mira.Playing" or "mira.PointLight", to `json`: the component as
     * a scene file writes it, `{"$asset": kind, "name": ...}` for an asset. Takes effect when
     * the system's work is applied, as an insert does. Returns 0, or -1 if no such component
     * is registered or `json` is not JSON. */
    int32_t (*component_set_value)(MiraSystem *system, MiraEntity entity, const char *component,
                                   size_t component_len, const char *json, size_t json_len);

    /* Writes an entity's component, by its name, as JSON into `out` (no more than `capacity`
     * bytes) and returns how long it is whole, which may be more than was written: ask again
     * with room for it. Returns -1 if the entity has no such component. */
    int64_t (*component_get_value)(MiraSystem *system, MiraEntity entity, const char *component,
                                   size_t component_len, char *out, size_t capacity);

    /* ---- hooks ---- */

    /* During load: has `run` called (with `user`) the moment `component` arrives on an entity
     * that hadn't one (MIRA_HOOK_ADDED), or is about to leave one (MIRA_HOOK_REMOVED), by
     * anything: a system of this plugin or another's, the engine, a scene. A plugin reloaded
     * gives its hooks again; the old version's are never called once it is gone. Returns 0,
     * or -1 for a component that doesn't exist, an unknown moment, no function, or more than
     * 1024 hooks. */
    int32_t (*hook_add)(MiraApp *app, MiraComponent component, uint32_t when, MiraHookFn run,
                        void *user);

    /* ---- saved games ---- */

    /* Saves the whole world, as loading will make it again, under `slot` (letters, digits,
     * spaces, `-` and `_`, at most 64) among `game`'s saved games (the folder file_write
     * writes to), with `note`, a few words a list of saves shows. Done when the system's work
     * is applied, so what it did this frame is saved too, in place of a save there; whether
     * it was written is logged. Returns 0, or -1 for a game or slot that can't be named so. */
    int32_t (*save_game)(MiraSystem *system, const char *game, size_t game_len, const char *slot,
                         size_t slot_len, const char *note, size_t note_len);
    /* Makes the world what was saved under `slot` when the system's work is applied: what a
     * scene would capture of it now is despawned and the save put in its place. What could
     * not be loaded is logged. Returns 0, or -1 if there is no such save. */
    int32_t (*load_game)(MiraSystem *system, const char *game, size_t game_len, const char *slot,
                         size_t slot_len);
    /* Writes `game`'s saved games as JSON into `out` (no more than `capacity` bytes): a list,
     * the latest first, of {"slot", "note", "saved_at" (seconds since 1970), "played" (seconds
     * of the game's own clock), "entities"}. Returns how long it is whole, which may be more
     * than was written: ask again with room for it. */
    int64_t (*saved_games)(MiraSystem *system, const char *game, size_t game_len, char *out,
                           size_t capacity);

    /* ---- finding the way ---- */

    /* The way over the game's navigation grid from `from` to `to` (three floats each), round
     * what is in the way: writes up to `capacity` points (three floats each) to `out`, the
     * last at `to`, and returns how many there are, which may be more than were written.
     * Returns -1 with no grid, or no way there. */
    int64_t (*nav_path)(MiraSystem *system, const float *from, const float *to, float *out,
                        size_t capacity);

    /* ---- features (docs/FEATURES.md) ---- */

    /* Puts down one of the things the game's list of features has, by name ("Car"), standing
     * on the ground at `ground` and turned as it is. Returns the new entity at once; what it
     * is made of is on it when the system's work is applied. MIRA_ENTITY_NONE if the game has
     * no such feature. */
    MiraEntity (*feature_place)(MiraSystem *system, const char *name, size_t len,
                                const MiraTransform *ground);

    /* ---- the clock on the wall, and the screen ---- */

    /* The time now by the clock of the machine the game runs on, in milliseconds since
     * 1970-01-01 UTC, which a person can set back or forward. If `utc_offset_minutes` is not
     * null, writes how far the place the machine is set to is ahead of UTC there and then, in
     * minutes (60 for Paris in winter, -300 for New York): add it to have the date and time a
     * person there reads, for a puzzle a day, say. */
    int64_t (*wall_clock)(MiraSystem *system, int32_t *utc_offset_minutes);

    /* What the game is drawn into, as of the start of the frame: writes its width and height
     * in pixels, and how many pixels a point is (2 on most phones), and returns 1; or returns
     * 0, writing nothing, with no window. The camera's picture is fitted to its height, so a
     * game laid out for any screen reads the width it gets from this. */
    uint8_t (*screen_size)(MiraSystem *system, float *out);
} MiraApi;

/* ---- conveniences for C and C++ ---- */

/* Expands a string literal to the (pointer, length) pair the API takes. */
#define MIRA_STR(literal) (literal), (sizeof(literal) - 1)

#if defined(_WIN32)
#define MIRA_EXPORT __declspec(dllexport)
#else
#define MIRA_EXPORT __attribute__((visibility("default")))
#endif

#ifdef __cplusplus
}
#endif

#endif /* MIRA_H */
