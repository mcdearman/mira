//! The Textures panel: a surface built from boxes and wires (`mira::render::surfaces::graph`),
//! with the chosen box's settings, a lit picture of the whole, and a way to put it on the
//! chosen entity. Each change makes the surface again under its name, so whatever in the scene
//! is made of it changes as you work. Graphs are kept in `textures/<name>.texture.json`, where
//! the game finds them when it starts.

use std::sync::mpsc::{channel, Receiver};

use neo::prelude::*;
use neo::Image;

use super::{encoded, linear, put, Editor, Message, Placed};
use mira::{
    asset_server::AssetServer,
    reflect::{Reflect, Value},
    render::surfaces::{
        graph::{self, Family, Kind, Set, Shape, Stop, TextureGraph, Val},
        MadeOf,
    },
};
use mira_ui::{armature::App as _, texture_graph::TextureBoard};

/// Texels along each side of the lit picture.
const LIT: u32 = 192;

pub(super) struct Textures {
    pub board: TextureBoard,
    /// What it is called: its surface's name and its file's.
    pub name: String,
    /// The graphs in the project's folder, by name, as last looked at.
    pub files: Vec<String>,
    pub family: Family,
    /// What the panel last had to say: saved, or why not.
    pub said: String,
    lit: Option<Image>,
    lighting: Option<Receiver<Vec<u8>>>,
    /// Changed again while the last lit picture was being made.
    again: bool,
    looked: bool,
}

impl Default for Textures {
    fn default() -> Self {
        Self { board: TextureBoard::default(), name: "new_surface".into(), files: Vec::new(), family: Family::Pattern, said: String::new(), lit: None, lighting: None, again: true, looked: false }
    }
}

/// What is asked of the Textures panel.
#[derive(Clone, Debug)]
pub enum Asked {
    Board(mira_ui::texture_graph::Message),
    Open(String),
    New,
    Name(String),
    Save,
    Family(Family),
    Add(&'static str),
    Delete,
    Fit,
    Setting(u32, usize, Set),
    Input(u32, usize, Val),
    Across(f32),
    Relief(f32),
    Use,
    Ball,
}

/// A name a surface and a file can have: letters, numbers, `_` and `-`.
fn sound_name(name: &str) -> Option<String> {
    let name: String = name.trim().chars().map(|c| if c == ' ' { '_' } else { c }).collect();
    (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-')).then_some(name)
}

impl Editor {
    fn textures_folder(&self) -> std::path::PathBuf {
        self.assets_root().join(graph::FOLDER)
    }

    /// The surface made again under its name, from the graph as it is.
    fn make_texture_again(&mut self) {
        if let Some(name) = sound_name(&self.textures.name) {
            if let Some(server) = self.game.world.get_resource_mut::<AssetServer>() {
                server.add_surface(name, self.textures.board.graph().recipe());
            }
        }
        self.textures.again = true;
    }

    pub(super) fn texture_asked(&mut self, asked: Asked) {
        let t = &mut self.textures;
        match asked {
            Asked::Board(message) => t.board.update(message),
            Asked::Open(name) => {
                let path = self.textures_folder().join(format!("{name}{}", graph::ENDING));
                match std::fs::read_to_string(&path).map_err(|why| why.to_string()).and_then(|text| TextureGraph::from_json(&text)) {
                    Ok(graph) => {
                        let t = &mut self.textures;
                        t.board.set_graph(graph);
                        (t.name, t.said) = (name, String::new());
                        self.make_texture_again();
                    }
                    Err(why) => self.textures.said = format!("{name} couldn't be read: {why}"),
                }
                return;
            }
            Asked::New => {
                let taken = |name: &str| t.files.iter().any(|file| file == name);
                let name = (1..).map(|n| format!("surface_{n}")).find(|name| !taken(name)).expect("one is free");
                t.board.set_graph(TextureGraph::starter());
                (t.name, t.said) = (name, String::new());
                self.make_texture_again();
                return;
            }
            Asked::Name(name) => t.name = name,
            Asked::Save => {
                let Some(name) = sound_name(&t.name) else {
                    t.said = "a name is letters, numbers, _ and -".into();
                    return;
                };
                let folder = self.textures_folder();
                let path = folder.join(format!("{name}{}", graph::ENDING));
                let written = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(&path, self.textures.board.graph().to_json()));
                let t = &mut self.textures;
                t.said = match written {
                    Ok(()) => format!("saved as {}/{name}{}", graph::FOLDER, graph::ENDING),
                    Err(why) => format!("couldn't save it: {why}"),
                };
                t.name = name;
                t.looked = false;
                self.make_texture_again();
                return;
            }
            Asked::Family(family) => t.family = family,
            Asked::Add(op) => t.board.add(op),
            Asked::Delete => t.board.delete_chosen(),
            Asked::Fit => t.board.fit(),
            Asked::Setting(node, at, to) => t.board.set_setting(node, at, to),
            Asked::Input(node, at, to) => t.board.set_input(node, at, to),
            Asked::Across(across) => {
                let relief = t.board.graph().relief;
                t.board.set_size(across.max(0.01), relief);
            }
            Asked::Relief(relief) => {
                let across = t.board.graph().across;
                t.board.set_size(across, relief.max(0.0));
            }
            Asked::Use => self.use_texture(),
            Asked::Ball => {
                self.put_in(Placed::Ball);
                self.use_texture();
            }
        }
        if self.textures.board.take_changed() {
            self.make_texture_again();
        }
    }

    /// The chosen entity made of the surface, as a change that can be taken back.
    fn use_texture(&mut self) {
        let Some(name) = sound_name(&self.textures.name) else {
            self.textures.said = "a name is letters, numbers, _ and -".into();
            return;
        };
        let Some(entity) = self.chosen else {
            self.textures.said = "choose an entity in the tree first".into();
            return;
        };
        self.textures.name = name.clone();
        self.make_texture_again();
        let mut whole = self.component(entity, "mira.MadeOf").unwrap_or_else(|| MadeOf::default().to_value());
        if put(&mut whole, &["what".to_owned()], Value::Text(name.clone())) {
            self.change(entity, "mira.MadeOf", vec!["what".into()], Some(whole));
        }
        self.textures.said = format!("the chosen entity is made of {name}");
    }

    /// While the panel is shown: the project's graphs looked for once, the surface made again
    /// the first time, and the lit picture made again after a change, off the main thread.
    /// Says whether there is anything new to show.
    pub(super) fn keep_textures(&mut self) -> bool {
        let mut changed = false;
        if !self.textures.looked {
            self.textures.looked = true;
            self.textures.files = graph::in_folder(&self.assets_root()).into_iter().map(|(name, _)| name).collect();
            changed = true;
        }
        if let Some(lighting) = &self.textures.lighting {
            match lighting.try_recv() {
                Ok(bytes) => {
                    self.textures.lit = Some(Image::new(LIT, LIT, bytes));
                    self.textures.lighting = None;
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return changed,
                Err(_) => self.textures.lighting = None,
            }
        }
        if std::mem::take(&mut self.textures.again) {
            if self.textures.lit.is_none() {
                // The first time it is shown: things may already name it.
                self.make_texture_again();
                self.textures.again = false;
            }
            let graph = self.textures.board.graph().clone();
            let (send, lit) = channel();
            std::thread::spawn(move || {
                let _ = send.send(graph.maps(LIT, 0).lit());
            });
            self.textures.lighting = Some(lit);
        }
        changed
    }

    pub(super) fn textures_panel(&self) -> Element<Message> {
        let t = &self.textures;
        let asked = |asked: Asked| Message::Textures(asked);
        // Files, a name, and saving.
        let mut files = row().spacing(6.0).align(Align::Center);
        for name in &t.files {
            files = files.push(button(name.clone()).selected(*name == t.name).on_press(asked(Asked::Open(name.clone()))));
        }
        files = files
            .push(button("New").on_press(asked(Asked::New)))
            .push(text_input("Its name…", t.name.clone()).on_input(|name| Message::Textures(Asked::Name(name))).on_submit(asked(Asked::Save)).width(Length::Fixed(180.0)))
            .push(button("Save").on_press(asked(Asked::Save)));
        if !t.said.is_empty() {
            files = files.push(text(t.said.clone()).tone(Tone::Muted));
        }
        // Boxes to add, by family.
        let families = [Family::Input, Family::Pattern, Family::Change];
        let mut adds = row().spacing(4.0).align(Align::Center).push(segmented(families.map(Family::name), families.iter().position(|f| *f == t.family), move |at| Message::Textures(Asked::Family(families[at]))));
        adds = adds.push(Space::new(10.0, 1.0));
        for def in graph::DEFS.iter().filter(|def| def.family == t.family) {
            adds = adds.push(Button::new(row().spacing(4.0).align(Align::Center).push(icon(icons::PLUS).size(12.0)).push(text(def.title))).kind(ButtonKind::Ghost).on_press(asked(Asked::Add(def.name))));
        }
        adds = adds.push(Space::fill_x()).push(button("Show all").on_press(asked(Asked::Fit))).push(button("Delete box").on_press_maybe(t.board.chosen().map(|_| asked(Asked::Delete))));
        let board = container(t.board.view().map(|message| Message::Textures(Asked::Board(message)))).width(Length::Fill).height(Length::Fill);
        let side = container(scrollable(container(self.texture_side()).padding(10.0))).width(Length::Fixed(260.0)).height(Length::Fill);
        column()
            .push(container(files).padding([8.0, 8.0, 4.0, 8.0]))
            .push(container(adds).padding([0.0, 8.0, 6.0, 8.0]))
            .push(container(Divider::horizontal()))
            .push(row().push(board).push(side).height(Length::Fill))
            .into()
    }

    /// Beside the board: the lit picture, the chosen box's settings, the surface's size, and
    /// putting it on things.
    fn texture_side(&self) -> Column<Message> {
        let t = &self.textures;
        let graph = t.board.graph();
        let heading = |said: &str| text(said.to_owned()).size(12.0).weight(Weight::SEMIBOLD).tone(Tone::Accent);
        let mut side = column().spacing(8.0).width(Length::Fill);
        side = side.push(heading("Lit"));
        side = match &t.lit {
            Some(lit) => side.push(picture(lit).width(Length::Fixed(236.0)).height(Length::Fixed(236.0))),
            None => side.push(container(text("Making it…").tone(Tone::Muted)).width(Length::Fixed(236.0)).height(Length::Fixed(236.0)).align_x(Align::Center).align_y(Align::Center)),
        };
        let chosen = self.chosen.is_some();
        side = side
            .push(button("Use on chosen entity").on_press_maybe(chosen.then_some(Message::Textures(Asked::Use))).width(Length::Fill))
            .push(button("Put on a ball").on_press(Message::Textures(Asked::Ball)).width(Length::Fill));
        if let Some(refused) = t.board.refused() {
            side = side.push(text(refused.to_owned()).size(12.0).tone(Tone::Bad));
        }
        side = side.push(container(Divider::horizontal()).padding([4.0, 0.0]));
        match t.board.chosen().and_then(|id| graph.node(id)) {
            Some(node) => {
                let def = node.def().expect("a box on the board is of a kind there is");
                side = side.push(heading(def.title)).push(text(def.about).size(12.0).tone(Tone::Muted));
                let id = node.id;
                for (at, setting) in def.settings.iter().enumerate() {
                    side = side.push(text(setting.name.to_owned()).size(12.0));
                    side = side.push(setting_control(id, at, setting.shape, node.settings.get(at)));
                }
                for (at, (name, kind, _)) in def.inputs.iter().enumerate() {
                    if graph.wire_to(id, at).is_some() {
                        continue;
                    }
                    let own = node.inputs.get(at).copied().unwrap_or(Val::Number(0.0));
                    let control: Element<Message> = match kind {
                        Kind::Place => text("the texel's own place").tone(Tone::Muted).size(12.0).into(),
                        Kind::Number => number_field(own.number() as f64).step(0.01).on_change(move |n| Message::Textures(Asked::Input(id, at, Val::Number(n as f32)))).width(Length::Fill).into(),
                        Kind::Colour => colour_control(own.colour(), move |c| Message::Textures(Asked::Input(id, at, Val::Colour(c)))),
                    };
                    side = side.push(text(format!("{name}, with no wire")).size(12.0)).push(control);
                }
            }
            None => side = side.push(text("Click a box to change it. Drag from an output's dot to an input's to wire them.").size(12.0).tone(Tone::Muted)),
        }
        side.push(container(Divider::horizontal()).padding([4.0, 0.0]))
            .push(heading("Size"))
            .push(number_field(graph.across as f64).step(0.05).range(0.01..=1000.0).label("Metres across").on_change(|n| Message::Textures(Asked::Across(n as f32))).width(Length::Fill))
            .push(number_field(graph.relief as f64 * 1000.0).step(0.5).range(0.0..=10_000.0).label("Relief, mm").on_change(|n| Message::Textures(Asked::Relief(n as f32 / 1000.0))).width(Length::Fill))
    }
}

/// A colour picked in display colours and kept linear.
fn colour_control(c: glam::Vec3, done: impl Fn(glam::Vec3) -> Message + 'static) -> Element<Message> {
    let shown = Color::rgb(encoded(c.x as f64) as f32, encoded(c.y as f64) as f32, encoded(c.z as f64) as f32);
    color_field(shown).on_change(move |to: Color| done(glam::Vec3::new(linear(to.r as f64) as f32, linear(to.g as f64) as f32, linear(to.b as f64) as f32))).into()
}

fn setting_control(id: u32, at: usize, shape: Shape, now: Option<&Set>) -> Element<Message> {
    let set = move |to: Set| Message::Textures(Asked::Setting(id, at, to));
    match (shape, now) {
        (Shape::Whole(low, high, then), now) => {
            let n = match now {
                Some(Set::Whole(n)) => *n,
                _ => then,
            };
            number_field(n as f64).step(1.0).range(low as f64..=high as f64).on_change(move |n| set(Set::Whole(n.round() as i32))).width(Length::Fill).into()
        }
        (Shape::Amount(low, high, then), now) => {
            let n = match now {
                Some(Set::Amount(n)) => *n,
                _ => then,
            };
            row().spacing(8.0).align(Align::Center).push(slider(low..=high, n, move |n| set(Set::Amount(n))).width(Length::Fill)).push(text(format!("{n:.2}")).mono().size(12.0)).into()
        }
        (Shape::Choice(options, then), now) => {
            let n = match now {
                Some(Set::Choice(n)) if *n < options.len() => *n,
                _ => then,
            };
            let count = options.len();
            row()
                .spacing(6.0)
                .align(Align::Center)
                .push(icon_button(icons::CHEVRON_LEFT, 14.0).on_press(set(Set::Choice((n + count - 1) % count))))
                .push(container(text(options[n])).width(Length::Fill).align_x(Align::Center))
                .push(icon_button(icons::CHEVRON_RIGHT, 14.0).on_press(set(Set::Choice((n + 1) % count))))
                .into()
        }
        (Shape::Stops, now) => {
            let stops = match now {
                Some(Set::Stops(stops)) => stops.clone(),
                _ => Vec::new(),
            };
            let mut rows = column().spacing(4.0);
            for (k, stop) in stops.iter().enumerate() {
                let (at_stops, colour_stops) = (stops.clone(), stops.clone());
                let at_field = number_field(stop.at as f64).step(0.01).range(0.0..=1.0).on_change(move |n| {
                    let mut stops = at_stops.clone();
                    stops[k].at = n as f32;
                    set(Set::Stops(stops))
                });
                let colour = colour_control(stop.colour, move |c| {
                    let mut stops = colour_stops.clone();
                    stops[k].colour = c;
                    set(Set::Stops(stops))
                });
                rows = rows.push(row().spacing(6.0).align(Align::Center).push(at_field.width(Length::Fixed(72.0))).push(colour));
            }
            let (more, fewer) = (stops.clone(), stops.clone());
            let add = move || {
                let mut stops = more.clone();
                let last = stops.last().copied().unwrap_or(Stop { at: 0.0, colour: glam::Vec3::splat(0.5) });
                stops.push(Stop { at: (last.at + 0.5).min(1.0), colour: last.colour });
                set(Set::Stops(stops))
            };
            rows.push(
                row()
                    .spacing(6.0)
                    .push(button("Add a stop").on_press(add()))
                    .push(button("Take the last off").on_press_maybe((fewer.len() > 1).then(|| {
                        let mut stops = fewer.clone();
                        stops.pop();
                        set(Set::Stops(stops))
                    }))),
            )
            .into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mira::render::surfaces::graph::Wire;

    #[test]
    fn names_are_made_sound() {
        assert_eq!(sound_name(" mossy stone "), Some("mossy_stone".into()));
        assert_eq!(sound_name("a/b"), None);
        assert_eq!(sound_name(""), None);
    }

    /// The surface the panel makes is one a thing can be made of, and changes as the graph
    /// does.
    #[test]
    fn editing_a_graph_changes_what_is_made_of_it() {
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin);
        game.register_type::<MadeOf>();
        game.init_resource::<AssetServer>();
        let mut editor = Editor::new(game);
        editor.update(Message::Place(Placed::Empty));
        editor.update(Message::Textures(Asked::Name("moss".into())));
        editor.update(Message::Textures(Asked::Use));
        let made = editor.game.world.query::<&MadeOf>().iter().next().cloned();
        assert_eq!(made.map(|made| made.what), Some("moss".into()));
        let before = editor.game.world.resource::<AssetServer>().recipe("moss").expect("the surface is there").make(8, 0);
        // A colour wired straight into the Surface box.
        let graph = editor.textures.board.graph();
        let surface = graph.nodes.iter().find(|node| node.op == "surface").unwrap().id;
        editor.update(Message::Textures(Asked::Add("colour")));
        let colour = editor.textures.board.chosen().unwrap();
        editor.textures.board.connect(Wire { from: colour, output: 0, to: surface, input: 0 });
        editor.update(Message::Textures(Asked::Input(colour, 0, Val::Colour(glam::Vec3::new(0.9, 0.1, 0.1)))));
        let after = editor.game.world.resource::<AssetServer>().recipe("moss").unwrap().make(8, 0);
        assert_ne!(before.texels[0].color, after.texels[0].color);
        assert_eq!(after.texels[0].color, glam::Vec3::new(0.9, 0.1, 0.1));
        // And it can be taken back.
        editor.update(Message::Undo);
        assert!(editor.game.world.query::<&MadeOf>().iter().next().is_none());
        // Saved, it is a file the game finds when it starts.
        let root = std::env::temp_dir().join(format!("mira-textures-panel-{}", std::process::id()));
        editor.game.world.resource_mut::<AssetServer>().set_root(&root);
        editor.update(Message::Textures(Asked::Save));
        let found = graph::in_folder(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "moss");
        assert_eq!(found[0].1.as_ref().unwrap(), editor.textures.board.graph());
        let _ = std::fs::remove_dir_all(root);
    }
}
