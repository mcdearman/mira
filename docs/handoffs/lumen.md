# Handoff: Lumen-style dynamic lighting (Mira)

Repo: mcdearman/mira. Task: "Build Mira's Lumen-style dynamic lighting". Plan doc: https://claude.ai/artifact/RqLGaT4g5QXMrfjSWPUYf8
Handoff branch: `claude/lumen-handoff` (= claude/screen-probes + this note as docs/handoffs/lumen.md). Nothing merged by the handoff.

## PRs (stack, merge in this order)
- #221 realism fixes: MERGED (23:08 UTC Dec 29).
- #225 live light probes: MERGED (f495fe8).
- #226 software probes for cards without ray queries (branch `claude/soft-gi`, head 068405a): Chris APPROVED ("Merge all three", 23:06 UTC Dec 29), NOT merged. All required checks green (check ubuntu, check macos, miri). Only the non-required macOS release build was cancelled. Ready to merge (merge commit, as the repo does).
- #227 camera-following probes + screen probes (branch `claude/screen-probes`, head 5664f20, contains #226): Chris APPROVED, NOT merged. Required `check (macos-latest)` was CANCELLED, so it needs one re-run (`gh api -X POST repos/mcdearman/mira/actions/runs/<run_id>/rerun-failed-jobs`), then merge after #226.
- Auto-merge is disabled on the repo; merge by hand once checks are green.

## Done
- Live DDGI-style probes (`src/render/probes.rs`, `probes.wgsl`): traced every frame within a ray budget (`ProbeGrid::rays_per_frame`), hysteresis blending, catch-up after sun/sky/scene changes (`LightKey`), `ProbeGrid::baked` keeps the old bake-once mode.
- Software ray tracing (`soft_bvh.rs`, `soft_bvh.wgsl`, `rt_soft.wgsl`, software backend in `raytrace.rs`): CPU-built two-level BVH walked in a compute shader, so Metal / DX12 get live probes. `RayTracingSettings::software` (on for desktop, off on phones). `MIRA_SOFT_TRACE=0|1|force|none`.
- `ProbeGrid::around_camera(spacing, counts)`: probes that follow the camera, wrapped in their textures (`probe_texel` in pbr.wgsl).
- Screen probes (`screen_probes.rs`, `screen_probes.wgsl`, `ScreenProbeSettings`, off by default): 16-px tiles traced from last frame's depth, blended over world probes in `traced_irradiance`.
- Paris switches: `MIRA_PROBES=baked`, `MIRA_PROBE_RAYS_PER_FRAME`, `MIRA_SUN_LATER=elev,frame[,turn]`, `MIRA_SCREENSHOT_FRAMES=n,m`, `MIRA_SCREEN_PROBES=1`.
- Results: software probes within ~4-5% of hardware rays (test room, Paris sunset). Pictures: /mnt/project-files/lumen/.

## Next (not started)
1. Merge #226 then #227 (approved).
2. Spatial filter + firefly clamp for screen probes (faint tile-sized blotches; disocclusion lag one frame).
3. Probe visibility (Chebyshev depth) and probe relocation out of walls, to cut light leaks.
4. Phone tier: soft probes off on phones now; measure on the Pixel against the 30 fps floor (coordinate with the data-oriented thread, PR 223).
5. High tier: per-pixel traced GI/reflections on Vulkan; reflections through the software tracer on Mac.
6. Use Nanite thread's `ClusterMesh::coarse()` (branch claude/virtual-geometry, crates/mira_clusters) for cheaper BLASes; share its depth pyramid with screen probes.
7. Nobody has run any of this on a real Mac or a real RTX card yet.

## How to test
- Needs Linux packages: libasound2-dev libudev-dev mesa-vulkan-drivers libxkbcommon-x11-0 (lavapipe gives ray queries, so both paths test in the cloud).
- `cargo test --lib -- probe compose screen soft_bvh` (key tests: live_probes_follow_the_sun_without_a_bake, live_probes_follow_a_wall_that_moves, probes_traced_in_software_see_what_the_cards_rays_see, probes_that_follow_the_camera_light_as_a_fixed_grid_in_their_place_does, screen_probes_*). Full `cargo test --lib` ~3 min (1058 pass). CI also runs `cargo clippy --workspace --all-targets -- -D warnings`.
- NEVER run `cargo fmt` (repo isn't rustfmt-formatted).
- Paris on a headless screen: `Xvfb :99 -screen 0 1280x720x24 &` then e.g. `DISPLAY=:99 MIRA_SOFT_TRACE=force MIRA_PROBE_RAYS_PER_FRAME=11000000 MIRA_SUN_LATER=4,14,150 MIRA_SCREENSHOT=/tmp/s.png MIRA_SCREENSHOT_FRAMES=13,26 cargo run --release --example paris` (~7-15 s a frame on lavapipe).
