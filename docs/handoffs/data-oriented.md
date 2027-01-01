# Handoff: data-oriented Mira under the same API (29 Dec 2026)

Task: ube8061b457a5a0f799829f8f17ae715d. Thread: cmsg_01Lb6JsQVKytnphX2UjYrHhfRdUWdPKGopTCVfCg8HNStD.
Chris's ask (29 Dec 05:26 UTC): restructure Mira with data-oriented design underneath and keep its FRP API as the surface games use, to reach at least 30 fps on his Pixel 11 Pro XL. If that falls short, lower phone quality or find other savings.

## Repo, branches, PRs
- Repo: github.com/mcdearman/mira.
- Branch `claude/data-oriented`, **draft PR 223**, head 827ea1e plus this handoff commit. Not approved by Chris. Nothing of his is approved but unmerged here.
- PR 223 now **conflicts with master**: master moved after 221, 225, 226 and 227 merged, all touching src/render. The next owner merges master in and resolves the conflicts. CI on 827ea1e: everything green; two Mac jobs were cancelled for want of a GitHub Mac.
- Branch `claude/parallax-android-fast` is a test branch only and is never to be merged. It is PR 222's branch (3e5e366) with data-oriented merged in. Its APK is in Parallax workflow run 52486943839, artifact `parallax-android`. Sent to Chris 29 Dec 09:21 UTC. Delete the branch when done.

## What's done (all on PR 223)
1. `instances.rs`: `ByEntity` table at the entity's index replaces `HashMap<Entity, Vec<u32>>`. `mira_ecs` `Query::get` skips the entity lock when the query needs a component. Extract went from 5.0 to 3.0 ms (100,000 things, a tenth moving).
2. `mira_ecs` change filters: each `ComponentSet` keeps a `latest` tick, raised on every write (`Mut`, `get_mut`, `insert`, `mark_changed`). `QueryFilter::matches_none` lets `Changed`/`Added` skip a component nothing wrote. The engine's work for 100,000 things went from 11.2 to about 6.5 ms moving, and from 2.1 to 0.9 ms at rest.
3. `src/render/mesh_pool.rs`: still meshes share pages, each a vertex buffer and an index buffer, starting at 4 MB and doubling to 64 MB. Skinned meshes keep their own buffers (`MeshRenderer::keep_own`, called before `sync_meshes`). `MeshDraw` binds a page only when it changes. `cull.rs` indirect draws carry first index and base vertex.
4. Draws are sorted by (variant, surface, page, textures). On the CPU-cull path (phones), per-frame indirect args let each run drawn alike go out as one `multi_draw_indexed_indirect`; `MIRA_MULTIDRAW=0` turns this off. Parallax by the case went from about 3,060 commands to about 1,280.
5. `docs/DATA_ORIENTED.md` holds the measurements and the plan.

## Measurements to know
- Chris's Pixel, by the desk, old build (2cd802d): card 17.0 ms. Processor ~38 ms, of which "recording" was 17.6. The Parallax thread warns that the 17.6 ms included `encoder.finish` + `queue.submit` and the monitor's second view, so it may be a blocking submit rather than draw calls. Build 52478315744 splits waiting, sending and recording.
- Desktop drivers record the frame in under 3 ms (lavapipe, and Metal on GitHub's M1).
- On lavapipe, Parallax at phone quality is ~500 draws a frame.

## What's next
1. Get Chris's before/after screenshots by the desk: build 52478315744 vs 52486943839. He must uninstall the old app first, because the signing keys differ. Those screenshots decide whether processor or card is next.
2. Merge master into `claude/data-oriented` and resolve the conflicts. Keep `keep_own` and `sync_meshes` order in render/mod.rs `prepare`.
3. Engine plan items 3 and 4 in DATA_ORIENTED.md: transforms in depth order; dense component ids instead of `HashMap<ComponentKey>` + downcast; cache query access instead of building it per `world.query()`.
4. Card track: smaller vertices (44 to ~20 bytes); land as one mesh; 2 shadow cascades on phones. Tell the Nanite thread (session_01TAsDfZ7gDxfqKf138HJcYe) before changing Vertex. It builds a cluster path on the mesh_pool pages, which may need STORAGE usage added.
5. If 30 fps still isn't reached, lower phone quality. Parallax's phone settings (`quality.rs`) live on PR 222 with the Parallax thread.

## How to test
- `cargo test --release -p mira_ecs` and `cargo test --release -p mira --lib`: 62 and ~1038 tests pass. `cargo clippy -p mira_ecs -p mira --lib --tests -- -D warnings` is clean on 1.100. CI uses newest stable.
- Many things: `MIRA_HIDDEN=1 cargo run --release --example instances -- count=100000 moving=0.1 rays=off shadows=off size=320x180 frames=12`. Read the "by stage" lines.
- Pictures: `cargo run --release -p parallax -- tour pics case`, with `MIRA_CULL=cpu` for the phone path. With card culling, pictures match master to the pixel. With processor culling, only the wind-blown grass differs from run to run.
- Without a GPU, on Linux: `xvfb-run -a -s "-screen 0 1280x720x24" env VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json <binary> ...`. This needs libasound2-dev, libudev-dev, mesa-vulkan-drivers and libxkbcommon-x11-0; Chris approved them for this thread.
- Working notes: /mnt/project-files/.task-notes/cmsg_01Lb6JsQVKytnphX2UjYrHhfRdUWdPKGopTCVfCg8HNStD/working-notes.md.
