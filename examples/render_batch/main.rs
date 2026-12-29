//! A model drawn from fixed cameras, again and again, for another program: a learner that
//! scores edits to a model by how they look, say. No window and no game, so it runs on a
//! machine with no screen and no graphics card (with a software device such as Mesa's
//! lavapipe), and it starts once and takes requests for as long as it is left running.
//!
//! ```sh
//! cargo run --release --example render_batch                       # requests on standard input
//! cargo run --release --example render_batch -- size=256 msaa=on shadows=off
//! cargo run --release --example render_batch -- bench=model.glb    # how many a second, and stop
//! cargo run --release --example render_batch -- mcp=model.glb      # the same model served over MCP
//! ```
//!
//! It says which graphics device it got, then reads one request a line, as JSON, and answers
//! each with a line of JSON. A request may ask several things; they are done in this order:
//!
//! ```text
//! {"load": "chair.glb"}                     the model, in place of the one before; the cameras
//!                                            go round it (`orbit`) unless placed
//! {"orbit": 4, "elevation": 25}             that many cameras round the model, so high, in degrees
//! {"cameras": [[[0,1,3],[0,0,0]], …]}       or placed: each from a point, looking at another
//! {"render": "/dev/shm/out", "format": "rgb"}   a picture from each camera: `rgb` is one file of
//!                                            cameras × height × width × 3 bytes; `png` is a
//!                                            file a camera, `out_0.png` and on
//! {"bench": 100}                            renders that many times and says how fast
//! {"check": true}                           what is wrong with the model's mesh, if anything
//! {"chamfer": "target.glb", "points": 4096} how far the model is from another, in its units
//! ```
//!
//! An answer is `{"ok": true, …}` with what was asked (the model's box, the files written,
//! the milliseconds it took), or `{"ok": false, "error": "…"}`.
//!
//! `mcp=<model>` instead serves the model over MCP and draws on and on, so the agents' way of
//! seeing a game, `mira_screenshot` with `from` and `at`, can be timed against this one.

use std::{
    io::{BufRead, Write},
    time::Instant,
};

use mira::{
    reflect::{json, Value},
    render::{
        batch::{gltf_mesh, orbit, BatchRenderer, BatchSettings, Viewpoint},
        mesh_check,
    },
};

fn main() -> anyhow::Result<()> {
    env_logger::init();
    let started = Instant::now();
    let mut settings = BatchSettings::default();
    let (mut bench, mut mcp) = (None, None);
    for arg in std::env::args().skip(1) {
        match arg.split_once('=') {
            Some(("size", n)) => (settings.width, settings.height) = { let n: u32 = n.parse()?; (n, n) },
            Some(("msaa", on)) => settings.multisampling = on == "on",
            Some(("shadows", "off")) => settings.shadows = None,
            Some(("shadows", n)) => settings.shadows = Some(n.parse()?),
            Some(("bench", model)) => bench = Some(model.to_owned()),
            Some(("mcp", model)) => mcp = Some(model.to_owned()),
            _ => anyhow::bail!("not understood: `{arg}` (size=256, msaa=on|off, shadows=off|1024, bench=<model>, mcp=<model>)"),
        }
    }
    let renderer = BatchRenderer::new(settings)?;
    let adapter = renderer.adapter().clone();
    let mut session = Session { renderer, viewpoints: 4, elevation: 25.0, placed: false, bounds: None };
    let mut said = vec![
        ("ok", Value::Bool(true)),
        ("adapter", Value::Text(adapter.name.clone())),
        ("backend", Value::Text(format!("{:?}", adapter.backend))),
        ("device_type", Value::Text(format!("{:?}", adapter.device_type))),
        ("driver", Value::Text(format!("{} {}", adapter.driver, adapter.driver_info))),
        ("startup_ms", ms(started)),
    ];

    if let Some(model) = mcp {
        session.load(&model)?;
        let app = session.renderer.app();
        let address = app.serve_mcp("127.0.0.1:0")?;
        said.push(("mcp", Value::Text(format!("http://{address}/mcp"))));
        println!("{}", json::to_line(&Value::Map(said.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())));
        loop {
            app.update();
        }
    }
    if let Some(model) = bench {
        session.load(&model)?;
        // The first picture readies what is made once (pipelines, the model on the card).
        let first = Instant::now();
        session.renderer.render()?;
        said.push(("first_render_ms", ms(first)));
        said.extend(session.bench(200)?);
        // Where a frame's time went, for the first camera: recording each pass, and the
        // device doing it, where it can say.
        if let Ok(passes) = session.renderer.app().world.resource_mut::<mira::render::RenderGraph>().describe() {
            let millis = |d: std::time::Duration| Value::Float((d.as_secs_f64() * 1e4).round() / 10.0);
            let passes = passes.into_iter().filter(|pass| pass.took.is_some() || pass.on_card.is_some());
            said.push(("passes", Value::Map(passes.map(|pass| (pass.name.to_owned(), Value::List(vec![millis(pass.took.unwrap_or_default()), millis(pass.on_card.unwrap_or_default())]))).collect())));
        }
        println!("{}", json::to_line(&Value::Map(said.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())));
        return Ok(());
    }
    println!("{}", json::to_line(&Value::Map(said.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())));

    let stdout = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match json::parse(&line).map_err(|err| anyhow::anyhow!("not JSON: {err:?}")).and_then(|request| session.answer(&request)) {
            Ok(fields) => [("ok".to_owned(), Value::Bool(true))].into_iter().chain(fields.into_iter().map(|(k, v)| (k.to_owned(), v))).collect(),
            Err(err) => vec![("ok".to_owned(), Value::Bool(false)), ("error".to_owned(), Value::Text(format!("{err:#}")))],
        };
        let mut out = stdout.lock();
        writeln!(out, "{}", json::to_line(&Value::Map(answer)))?;
        out.flush()?;
    }
    Ok(())
}

/// The renderer, and where its cameras go.
struct Session {
    renderer: BatchRenderer,
    /// How many cameras go round a model, and how high, in degrees.
    viewpoints: usize,
    elevation: f32,
    /// The cameras were placed by a request, and stay where they are when a model is loaded.
    placed: bool,
    bounds: Option<(glam::Vec3, glam::Vec3)>,
}

type Fields = Vec<(&'static str, Value)>;

impl Session {
    fn load(&mut self, model: &str) -> anyhow::Result<Fields> {
        let (min, max) = self.renderer.load_gltf(model)?;
        self.bounds = Some((min, max));
        if !self.placed {
            self.go_round();
        }
        Ok(vec![("min", vector(min)), ("max", vector(max))])
    }

    fn go_round(&mut self) {
        if let Some((min, max)) = self.bounds {
            self.renderer.set_cameras(&orbit(min, max, self.viewpoints, self.elevation.to_radians()));
        }
    }

    fn answer(&mut self, request: &Value) -> anyhow::Result<Fields> {
        let mut fields = Vec::new();
        if let Some(Value::Text(model)) = request.field("load") {
            fields.extend(self.load(model)?);
        }
        if let Some(count) = request.field("orbit").and_then(Value::as_f64) {
            self.viewpoints = (count as usize).clamp(1, 64);
            if let Some(degrees) = request.field("elevation").and_then(Value::as_f64) {
                self.elevation = degrees as f32;
            }
            self.placed = false;
            self.go_round();
        }
        if let Some(Value::List(cameras)) = request.field("cameras") {
            let viewpoints = cameras.iter().map(viewpoint).collect::<Option<Vec<Viewpoint>>>().ok_or_else(|| anyhow::anyhow!("a camera is [[x, y, z], [x, y, z]]: where it is, and what it looks at"))?;
            self.renderer.set_cameras(&viewpoints);
            self.placed = true;
        }
        if let Some(Value::Text(out)) = request.field("render") {
            let png = matches!(request.field("format"), Some(Value::Text(format)) if format == "png");
            let began = Instant::now();
            let pictures = self.renderer.render()?;
            let drawn = ms(began);
            let settings = self.renderer.settings();
            let shape = [pictures.len(), settings.height as usize, settings.width as usize, 3];
            let paths = if png {
                pictures
                    .into_iter()
                    .enumerate()
                    .map(|(n, picture)| {
                        let path = format!("{out}_{n}.png");
                        image::RgbaImage::from_raw(settings.width, settings.height, picture).expect("a picture of its size").save(&path)?;
                        Ok(Value::Text(path))
                    })
                    .collect::<anyhow::Result<Vec<_>>>()?
            } else {
                let rgb: Vec<u8> = pictures.iter().flat_map(|picture| picture.chunks_exact(4).flat_map(|pixel| &pixel[..3])).copied().collect();
                std::fs::write(out, rgb)?;
                vec![Value::Text(out.clone())]
            };
            fields.push(("paths", Value::List(paths)));
            fields.push(("shape", Value::List(shape.map(|n| Value::Int(n as i64)).to_vec())));
            fields.push(("render_ms", drawn));
            fields.push(("ms", ms(began)));
        }
        if let Some(times) = request.field("bench").and_then(Value::as_f64) {
            fields.extend(self.bench(times as usize)?);
        }
        if matches!(request.field("check"), Some(Value::Bool(true))) {
            let began = Instant::now();
            let report = mesh_check::check(&self.renderer.model_mesh());
            let count = |n: usize| Value::Int(n as i64);
            fields.push(("check", Value::Map(vec![
                ("sound".to_owned(), Value::Bool(report.sound())),
                ("closed".to_owned(), Value::Bool(report.closed())),
                ("triangles".to_owned(), count(report.triangles)),
                ("bad_indices".to_owned(), count(report.bad_indices)),
                ("not_finite".to_owned(), count(report.not_finite)),
                ("degenerate".to_owned(), count(report.degenerate)),
                ("open_edges".to_owned(), count(report.open_edges)),
                ("non_manifold_edges".to_owned(), count(report.non_manifold_edges)),
                ("flipped_edges".to_owned(), count(report.flipped_edges)),
                ("bad_normals".to_owned(), count(report.bad_normals)),
            ])));
            fields.push(("check_ms", ms(began)));
        }
        if let Some(Value::Text(target)) = request.field("chamfer") {
            let began = Instant::now();
            let points = request.field("points").and_then(Value::as_f64).map_or(4096, |n| n as usize).clamp(1, 1 << 20);
            let ours = mesh_check::surface_points(&self.renderer.model_mesh(), points, 1);
            let theirs = mesh_check::surface_points(&gltf_mesh(target)?, points, 1);
            fields.push(("chamfer", Value::Float(f64::from(mesh_check::chamfer(&ours, &theirs)))));
            fields.push(("chamfer_ms", ms(began)));
        }
        Ok(fields)
    }

    /// Renders `times` times, reading each back, and says how fast.
    fn bench(&mut self, times: usize) -> anyhow::Result<Fields> {
        let began = Instant::now();
        for _ in 0..times.max(1) {
            self.renderer.render()?;
        }
        let seconds = began.elapsed().as_secs_f64();
        let settings = self.renderer.settings();
        Ok(vec![
            ("renders", Value::Int(times as i64)),
            ("renders_per_second", Value::Float((times as f64 / seconds * 10.0).round() / 10.0)),
            ("pictures_per_render", Value::Int(self.renderer.cameras() as i64)),
            ("size", Value::Int(i64::from(settings.width))),
            ("ms_per_render", Value::Float((seconds * 1000.0 / times as f64 * 10.0).round() / 10.0)),
        ])
    }
}

fn viewpoint(camera: &Value) -> Option<Viewpoint> {
    let point = |value: Option<&Value>| -> Option<glam::Vec3> {
        let n = |i: usize| value?.item(i)?.as_f64().map(|n| n as f32);
        Some(glam::Vec3::new(n(0)?, n(1)?, n(2)?))
    };
    Some((point(camera.item(0))?, point(camera.item(1))?))
}

fn vector(v: glam::Vec3) -> Value {
    Value::List(v.to_array().into_iter().map(|n| Value::Float(f64::from(n))).collect())
}

fn ms(since: Instant) -> Value {
    Value::Float((since.elapsed().as_secs_f64() * 10000.0).round() / 10.0)
}
