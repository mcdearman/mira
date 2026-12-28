use glam::{Vec2, Vec3};

use super::graph::*;
use crate::{app::App, asset_server::AssetServer};

fn wire(from: u32, output: usize, to: u32, input: usize) -> Wire {
    Wire { from, output, to, input }
}

fn surface(graph: &TextureGraph) -> u32 {
    graph.nodes.iter().find(|node| node.op == "surface").unwrap().id
}

#[test]
fn a_surface_box_alone_gives_its_own_values() {
    let mut graph = TextureGraph::default();
    let out = surface(&graph);
    graph.node_mut(out).unwrap().inputs[0] = Val::Colour(Vec3::new(0.2, 0.4, 0.6));
    let texel = graph.texel(Vec2::new(0.3, 0.7), 0);
    assert_eq!(texel.color, Vec3::new(0.2, 0.4, 0.6));
    assert_eq!((texel.height, texel.rough, texel.metal), (0.5, 0.7, 0.0));
}

#[test]
fn a_graph_with_no_surface_box_is_plain() {
    let graph = TextureGraph { nodes: Vec::new(), wires: Vec::new(), across: 1.0, relief: 0.01 };
    let maps = graph.maps(8, 0);
    assert!(maps.texels.iter().all(|t| t.color == Vec3::splat(0.3)));
}

#[test]
fn a_wire_carries_a_value() {
    let mut graph = TextureGraph::default();
    let out = surface(&graph);
    let number = graph.add("number", [0.0, 0.0]);
    graph.set(number, 0, Set::Amount(0.25));
    graph.connect(wire(number, 0, out, 2)).unwrap();
    assert_eq!(graph.texel(Vec2::splat(0.5), 0).rough, 0.25);
    // Another wire to the same input takes its place.
    let other = graph.add("number", [0.0, 0.0]);
    graph.set(other, 0, Set::Amount(0.75));
    graph.connect(wire(other, 0, out, 2)).unwrap();
    assert_eq!(graph.wires.iter().filter(|w| w.to == out && w.input == 2).count(), 1);
    assert_eq!(graph.texel(Vec2::splat(0.5), 0).rough, 0.75);
}

#[test]
fn a_loop_is_refused() {
    let mut graph = TextureGraph::default();
    let a = graph.add("math", [0.0, 0.0]);
    let b = graph.add("math", [0.0, 0.0]);
    graph.connect(wire(a, 0, b, 0)).unwrap();
    let before = graph.clone();
    assert!(graph.connect(wire(b, 0, a, 0)).is_err());
    assert!(graph.connect(wire(a, 0, a, 1)).is_err());
    assert_eq!(graph, before);
}

#[test]
fn kinds_are_converted() {
    let mut graph = TextureGraph::default();
    let out = surface(&graph);
    // A number into the colour is a grey; a colour into the height is its average.
    let number = graph.add("number", [0.0, 0.0]);
    graph.set(number, 0, Set::Amount(0.4));
    let colour = graph.add("colour", [0.0, 0.0]);
    graph.node_mut(colour).unwrap().inputs[0] = Val::Colour(Vec3::new(0.0, 0.3, 0.9));
    graph.connect(wire(number, 0, out, 0)).unwrap();
    graph.connect(wire(colour, 0, out, 1)).unwrap();
    let texel = graph.texel(Vec2::splat(0.5), 0);
    assert_eq!(texel.color, Vec3::splat(0.4));
    assert!((texel.height - 0.4).abs() < 1e-6);
    // A place into a number is how far across it is.
    let place = graph.add("place", [0.0, 0.0]);
    graph.connect(wire(place, 0, out, 2)).unwrap();
    assert!((graph.texel(Vec2::new(0.25, 0.9), 0).rough - 0.25).abs() < 1e-6);
}

/// Every pattern, laid on straight, through Warp and through Repeat, is the same one texel
/// past the picture's edge as at the other side.
#[test]
fn every_graph_tiles() {
    let patterns: Vec<&str> = DEFS.iter().filter(|def| def.family == Family::Pattern).map(|def| def.name).collect();
    for pattern in patterns {
        let outputs = def(pattern).unwrap().outputs.len();
        for through in ["", "warp", "repeat"] {
            for output in 0..outputs {
                let mut graph = TextureGraph::default();
                let out = surface(&graph);
                let box_ = graph.add(pattern, [0.0, 0.0]);
                if !through.is_empty() {
                    let place = graph.add("place", [0.0, 0.0]);
                    let bend = graph.add(through, [0.0, 0.0]);
                    if through == "repeat" {
                        graph.set(bend, 0, Set::Whole(3));
                        graph.set(bend, 1, Set::Amount(0.37));
                        graph.set(bend, 3, Set::Whole(1));
                    }
                    graph.connect(wire(place, 0, bend, 0)).unwrap();
                    graph.connect(wire(bend, 0, box_, 0)).unwrap();
                }
                graph.connect(wire(box_, output, out, 1)).unwrap();
                let maps = graph.maps(64, 3);
                let n = maps.size as usize;
                let at = |x: usize, y: usize| maps.texels[(y % n) * n + x % n].height;
                // Steps across the seam are no larger than the largest step within.
                for across in [true, false] {
                    let step = |x: usize| (0..n).map(|k| if across { (at(x + 1, k) - at(x, k)).abs() } else { (at(k, x + 1) - at(k, x)).abs() }).sum::<f32>() / n as f32;
                    let within = (0..n - 1).map(step).fold(0.0, f32::max);
                    let seam = step(n - 1);
                    assert!(seam <= within * 1.5 + 0.02, "{pattern} output {output} through '{through}': {seam} at the seam, {within} within");
                }
            }
        }
    }
}

#[test]
fn it_reads_back_what_it_wrote() {
    let graph = TextureGraph::starter();
    let read = TextureGraph::from_json(&graph.to_json()).unwrap();
    assert_eq!(read, graph);
    assert_eq!(read.maps(16, 2).texels.len(), 256);
}

#[test]
fn a_file_that_is_not_a_graph_says_why() {
    assert!(TextureGraph::from_json("not json").is_err());
    assert!(TextureGraph::from_json(r#"{"nodes": [{"id": 1, "op": "teapot"}]}"#).unwrap_err().contains("teapot"));
    // A wire into a loop, or to nowhere, is left out.
    let read = TextureGraph::from_json(r#"{"nodes": [{"id": 1, "op": "math"}, {"id": 2, "op": "math"}], "wires": [[1, 0, 2, 0], [2, 0, 1, 0], [1, 0, 9, 0]]}"#).unwrap();
    assert_eq!(read.wires, vec![wire(1, 0, 2, 0)]);
}

#[test]
fn removing_a_box_takes_its_wires() {
    let mut graph = TextureGraph::starter();
    let cells = graph.nodes.iter().find(|node| node.op == "cells").unwrap().id;
    graph.remove(cells);
    assert!(graph.node(cells).is_none());
    assert!(graph.wires.iter().all(|w| w.from != cells && w.to != cells));
    let _ = graph.maps(8, 0);
}

#[test]
fn bad_settings_do_not_panic() {
    let mut graph = TextureGraph::default();
    let out = surface(&graph);
    for def in DEFS {
        let id = graph.add(def.name, [0.0, 0.0]);
        let node = graph.node_mut(id).unwrap();
        for setting in &mut node.settings {
            *setting = match setting {
                Set::Whole(_) => Set::Whole(-5),
                Set::Amount(_) => Set::Amount(f32::NAN),
                Set::Choice(_) => Set::Choice(99),
                Set::Stops(_) => Set::Stops(vec![Stop { at: f32::NAN, colour: Vec3::NAN }]),
            };
        }
        for input in &mut node.inputs {
            *input = Val::Number(f32::INFINITY);
        }
        if !def.outputs.is_empty() {
            graph.connect(wire(id, 0, out, 1)).unwrap();
        }
        let maps = graph.maps(8, 0);
        assert!(maps.texels.iter().all(|t| t.color.is_finite() && t.height.is_finite()), "{}", def.name);
    }
}

#[test]
fn previews_show_every_box() {
    let graph = TextureGraph::starter();
    let previews = graph.previews(12, 0);
    for node in &graph.nodes {
        assert_eq!(previews.get(&node.id).map(Vec::len), Some(12 * 12 * 4), "{}", node.op);
    }
}

#[test]
fn a_graph_is_a_surface() {
    let mut app = App::new();
    app.add_texture_graph("moss", TextureGraph::starter());
    let server = app.world.resource::<AssetServer>();
    let recipe = server.recipe("moss").expect("the graph is a surface");
    let maps = recipe.make(16, 0);
    assert_eq!(maps.size, 16);
    assert_eq!(maps.across, 1.0);
}

#[test]
fn files_in_textures_become_surfaces() {
    let root = std::env::temp_dir().join(format!("mira-texture-graphs-{}", std::process::id()));
    std::fs::create_dir_all(root.join(FOLDER)).unwrap();
    std::fs::write(root.join(FOLDER).join(format!("moss{ENDING}")), TextureGraph::starter().to_json()).unwrap();
    std::fs::write(root.join(FOLDER).join(format!("broken{ENDING}")), "{").unwrap();
    let found = in_folder(&root);
    assert_eq!(found.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["broken", "moss"]);
    assert!(found[0].1.is_err() && found[1].1.is_ok());
    let mut app = App::new();
    app.world.insert_resource(AssetServer::new(&root));
    super::add_graphs_in_folder(&mut app.world);
    assert!(app.world.resource::<AssetServer>().recipe("moss").is_some());
    let _ = std::fs::remove_dir_all(root);
}
