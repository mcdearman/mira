//! What a game can be given by putting one thing down: the list of the engine's features, and of
//! a game's own.
//!
//! A feature is a component (or a few) that works as it comes: a car, some water, a stretch of
//! land. Its plugin says once what it is called, what it is and what is put down:
//!
//! ```ignore
//! app.add_feature(Feature::new("Car", "A car to drive or be driven.").with(Vehicle::car()));
//! ```
//!
//! From then on it is in the editor's Place panel, and an agent finds it with `mira_features`
//! and puts it down with `mira_place`. See `docs/FEATURES.md`.

use glam::{Quat, Vec2, Vec3};

use crate::{
    app::App,
    ecs::{Component, Entity, World},
    ground::Grounds,
    reflect::{Reflect, TypeRegistry, Value},
    transform::{Name, Transform},
};

/// One thing that can be put in a scene and works as it comes.
#[derive(Clone, Debug)]
pub struct Feature {
    /// What it is called in the Place panel, and what the entity is named: "Car".
    pub name: String,
    /// What it is, in a line or two, for whoever has not seen it.
    pub about: String,
    /// What is put on the entity, by name.
    pub components: Vec<(&'static str, Value)>,
    /// What is put on it only while nothing else in the scene has one: a player there is one of.
    pub once: Vec<(&'static str, Value)>,
    /// How far above the ground its entity's own place is, in metres.
    pub lift: f32,
    /// Whether it stands on what ground there is where it is put down, and not in it: so does
    /// whatever is lifted.
    pub stands: bool,
    /// Whether it leans as the ground does where it is put down, as what has wheels must: put
    /// level on a hillside it would have its nose in the hill, and be thrown out of it.
    pub leans: bool,
    /// Whether it is one for a 2D game (a sprite), which the editor offers first in one.
    pub flat: bool,
}

impl Feature {
    pub fn new(name: impl Into<String>, about: impl Into<String>) -> Self {
        Self { name: name.into(), about: about.into(), components: Vec::new(), once: Vec::new(), lift: 0.0, stands: false, leans: false, flat: false }
    }

    pub fn with<C: Component + Reflect>(mut self, component: C) -> Self {
        self.components.push((C::type_name(), component.to_value()));
        self
    }

    /// A component given only to the first that is put down.
    pub fn with_first<C: Component + Reflect>(mut self, component: C) -> Self {
        self.once.push((C::type_name(), component.to_value()));
        self
    }

    pub fn lifted(mut self, metres: f32) -> Self {
        self.lift = metres;
        self.stands = true;
        self
    }

    /// It stands on the ground with its own place at the height of that.
    pub fn standing(self) -> Self {
        self.lifted(0.0)
    }

    /// It leans as the ground does where it is put down on a hillside.
    pub fn leaning(mut self) -> Self {
        self.leans = true;
        self
    }

    /// It is one for a 2D game.
    pub fn flat(mut self) -> Self {
        self.flat = true;
        self
    }
}

/// Every feature there is, in the order they were added. A resource.
#[derive(Clone, Debug, Default)]
pub struct Features(Vec<Feature>);

impl Features {
    pub fn iter(&self) -> impl Iterator<Item = &Feature> {
        self.0.iter()
    }

    /// The one with a name, whether or not its letters are large.
    pub fn get(&self, name: &str) -> Option<&Feature> {
        self.0.iter().find(|feature| feature.name.eq_ignore_ascii_case(name.trim()))
    }

    /// Adds one, or puts it in place of the one of the same name.
    pub fn add(&mut self, feature: Feature) {
        match self.0.iter_mut().find(|had| had.name.eq_ignore_ascii_case(&feature.name)) {
            Some(had) => *had = feature,
            None => self.0.push(feature),
        }
    }
}

impl App {
    /// Offers something to put in a scene: see [`Feature`].
    pub fn add_feature(&mut self, feature: Feature) -> &mut Self {
        self.init_resource::<Features>();
        self.world.resource_mut::<Features>().add(feature);
        self
    }
}

/// Puts a feature in the scene, standing on the ground at a place, and gives its entity. Where
/// ground that is worked out ([`Grounds`]), as land is, is higher than that place, it stands on it.
pub fn place(world: &mut World, name: &str, ground: Vec3) -> Result<Entity, String> {
    place_turned(world, name, Transform::from_translation(ground))
}

/// The same, turned as `ground` is.
pub(crate) fn place_turned(world: &mut World, name: &str, ground: Transform) -> Result<Entity, String> {
    let entity = world.spawn(());
    let placed = place_as(world, entity, name, ground);
    if placed.is_err() {
        world.despawn(entity);
    }
    placed.map(|()| entity)
}

/// The same as an entity there is already, turned as `ground` is. Where it can't be done, the
/// entity may have been given some of it, and is the caller's to take away.
pub(crate) fn place_as(world: &mut World, entity: Entity, name: &str, ground: Transform) -> Result<(), String> {
    let features = world.get_resource::<Features>().ok_or("this game has no features to put down")?;
    let feature = features.get(name).cloned().ok_or_else(|| {
        let names: Vec<&str> = features.iter().map(|feature| feature.name.as_str()).collect();
        format!("there is no feature `{name}`; there are {}", names.join(", "))
    })?;
    world.resource_scope(|world, registry: &mut TypeRegistry| {
        // All of it can be made, or none of it is.
        let known = |(component, _): &&(&'static str, Value)| registry.get(component).is_some();
        if let Some((missing, _)) = feature.components.iter().chain(&feature.once).find(|part| !known(part)) {
            return Err(format!("`{name}` needs `{missing}`, which this game has not registered"));
        }
        let first = feature.once.iter().filter(|(component, _)| registry.get(component).is_some_and(|kind| (kind.entities)(world).is_empty()));
        let parts: Vec<_> = feature.components.iter().chain(first).collect();
        // What stands on the ground stands on what ground there is, and not in it: whoever puts it
        // down may not know of a hill.
        let own = ground.translation;
        crate::land::catch_up(world);
        let hill = world.get_resource::<Grounds>().filter(|_| feature.stands).and_then(|grounds| grounds.at(Vec2::new(own.x, own.z)));
        // Over a hand's breadth from it, it is on something else, or is to fall.
        let on = hill.filter(|hill| own.y < hill.height + 0.1);
        let up = on.map(|hill| hill.normal).filter(|up| feature.leans && up.y > 0.5).unwrap_or(Vec3::Y);
        let stands = Transform {
            translation: own.with_y(on.map_or(own.y, |hill| hill.height.max(own.y))) + up * feature.lift,
            rotation: Quat::from_rotation_arc(Vec3::Y, up) * ground.rotation,
            ..ground
        };
        world.insert(entity, (stands, Name::new(feature.name.clone())));
        for (component, value) in parts {
            let put = registry.get(component).map(|kind| (kind.insert)(world, entity, value));
            if let Some(Err(why)) = put {
                return Err(format!("`{component}`: {why}"));
            }
        }
        Ok(())
    })
}

/// The features as an agent is told of them.
pub(crate) fn told(world: &World) -> Value {
    let text = |text: &str| Value::Text(text.to_owned());
    let features = world.get_resource::<Features>().into_iter().flat_map(Features::iter).map(|feature| {
        let components = feature.components.iter().chain(&feature.once).map(|(component, _)| text(component)).collect();
        Value::Map(vec![("name".into(), text(&feature.name)), ("about".into(), text(&feature.about)), ("components".into(), Value::List(components))])
    });
    Value::List(features.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        physics::{vehicle::{PlayerDriver, Vehicle}, PhysicsPlugin, RigidBody},
        reflect::json,
        remote::respond,
        time::TimePlugin,
        transform::TransformPlugin,
    };

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
        app
    }

    fn ask(app: &mut App, request: &str) -> Value {
        let answer = json::parse(&respond(app, &request.replace('\'', "\""))).unwrap();
        answer.field("ok").or(answer.field("error")).cloned().expect("an answer")
    }

    #[test]
    fn a_feature_put_down_stands_there_whole_and_by_its_name() {
        let mut app = app();
        let car = place(&mut app.world, "car", Vec3::new(4.0, 1.0, -2.0)).unwrap();
        let at = app.world.get::<Transform>(car).unwrap().translation;
        assert!(at.x == 4.0 && at.z == -2.0 && at.y > 1.4 && at.y < 1.8, "{at}");
        assert_eq!(app.world.get::<Name>(car).unwrap().0, "Car");
        assert!(app.world.has::<Vehicle>(car) && app.world.has::<RigidBody>(car));
        let bus = place(&mut app.world, "Bus", Vec3::ZERO).unwrap();
        assert_eq!(app.world.get::<Vehicle>(bus).unwrap().size, Vehicle::bus().size);
        // The player drives the first and not every one.
        assert!(app.world.has::<PlayerDriver>(car) && !app.world.has::<PlayerDriver>(bus));
        assert!(place(&mut app.world, "Dragon", Vec3::ZERO).unwrap_err().contains("Car"), "it says what there is");
    }

    #[test]
    fn a_games_own_is_listed_and_takes_the_place_of_one_of_the_same_name() {
        let mut app = app();
        let there = app.world.resource::<Features>().iter().count();
        app.add_feature(Feature::new("Hearse", "Long and slow.").with(Vehicle { top_speed: 9.0, ..Vehicle::car() }));
        app.add_feature(Feature::new("car", "Mine.").with(Vehicle::van()));
        let all = app.world.resource::<Features>();
        assert_eq!(all.iter().count(), there + 1);
        assert_eq!(all.get("Car").unwrap().about, "Mine.");
    }

    #[test]
    fn an_agent_finds_them_and_puts_one_down() {
        let mut app = app();
        let told = json::to_string(&ask(&mut app, "{'cmd': 'features'}"));
        assert!(told.contains("Car") && told.contains("mira.Vehicle"), "{told}");
        let made = ask(&mut app, "{'cmd': 'place', 'feature': 'Car', 'at': [3, 0, 0]}");
        let entity = Entity::from_bits(made.as_f64().expect("the entity") as u64);
        assert!(app.world.has::<Vehicle>(entity) && app.world.get::<Transform>(entity).unwrap().translation.x == 3.0);
        assert!(json::to_string(&ask(&mut app, "{'cmd': 'place', 'feature': 'Dragon'}")).contains("Car"));
        let there = app.world.entity_count();
        assert!(json::to_string(&ask(&mut app, "{'cmd': 'place', 'feature': 'Car', 'facing': 'east'}")).contains("facing"));
        assert_eq!(app.world.entity_count(), there, "nothing is put down facing nowhere");
    }
}
