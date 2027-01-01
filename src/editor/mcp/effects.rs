//! The tools of the particle effects: to read and write their files, and to put them in
//! the scene.

use super::{args::Args, scene::point, Answer, Context, Outcome};
use crate::{
    ecs::{component::Effect as EffectComponent, transform::Transform},
    editor::EditorState,
    vfx::{
        self,
        templates::{Template, TEMPLATES},
        Effect, Tuning,
    },
};
use serde_json::{json, Value};

/// How high above the ground an effect that is put at `[x, z]` goes.
const ON_GROUND_M: f32 = 0.0;

fn summary(name: &str, effect: &Effect) -> Value {
    let particles: u32 = (effect.emitters.iter())
        .map(|emitter| emitter.max_particles)
        .sum();
    let emitters: Vec<&str> = (effect.emitters.iter())
        .map(|emitter| emitter.name.as_str())
        .collect();
    json!({ "name": name, "emitters": emitters, "max_particles": particles })
}

fn known<'a>(
    state: &'a EditorState,
    name: &str,
) -> Result<&'a crate::editor::effect_library::Entry, String> {
    (state.effects.named(name)).ok_or_else(|| format!("There is no effect named {name}."))
}

pub fn get(context: &mut Context, args: Args) -> Answer {
    args.only(&["name"])?;
    let state = &mut *context.state;
    // A file that was just written by hand is to be seen.
    state.effects.scan();
    let Some(name) = args.text("name")? else {
        let effects: Vec<Value> = (state.effects.entries().iter())
            .map(|entry| summary(&entry.name, &entry.effect))
            .collect();
        return Ok(Outcome::json(&json!({
            "effects": effects,
            "files_with_problems": state.effects.ignored(),
        })));
    };
    let entry = known(state, name)?;
    let text = std::fs::read_to_string(&entry.path).map_err(|error| error.to_string())?;
    let mut value = summary(&entry.name, &entry.effect);
    value["toml"] = json!(text);
    value["file"] = json!(entry.path.display().to_string());
    Ok(Outcome::json(&value))
}

/// The template of that name, whatever its case.
fn template(name: &str) -> Result<&'static Template, String> {
    let found = TEMPLATES
        .iter()
        .find(|template| template.name.eq_ignore_ascii_case(name));
    found.ok_or_else(|| {
        let names = TEMPLATES.map(|template| template.name);
        format!("`template` is one of {}.", names.join(", "))
    })
}

pub fn set(context: &mut Context, args: Args) -> Answer {
    args.only(&["name", "toml", "template"])?;
    let state = &mut *context.state;
    let name = args.name("name")?;
    let from = args.text("template")?.map(template).transpose()?;
    let effect = match args.text("toml")? {
        Some(_) if from.is_some() => return Err("Give `toml` or `template`, not both.".into()),
        Some(text) => vfx::file::parse(text)?.1,
        None => match from {
            Some(from) => (from.make)(),
            None if state.effects.named(name).is_none() => Effect::campfire(),
            None => {
                return Err(format!(
                    "There is an effect named {name} already: give its `toml` or a `template`."
                ))
            }
        },
    };
    let (_, name) = state.effects.write(name, effect)?;
    let entry = known(state, &name)?;
    Ok(Outcome::json(&summary(&entry.name, &entry.effect)))
}

pub fn place(context: &mut Context, args: Args) -> Answer {
    args.only(&[
        "effect",
        "position",
        "entity",
        "seed",
        "intensity",
        "color",
        "size",
        "rate",
    ])?;
    let state = &mut *context.state;
    let effect = args.text("effect")?;
    let effect = match effect {
        Some(name) => Some(known(state, name)?.id),
        None => None,
    };
    let position = point(args, "position", &state.map, ON_GROUND_M)?;
    let seed = args.count("seed")?;
    let intensity = args.number("intensity")?;
    let color = args.color("color")?;
    let size = args.number("size")?;
    let rate = args.number("rate")?;
    let found = args
        .text("entity")?
        .and_then(|name| state.entities.find(name));
    let id = match found {
        Some(id) => {
            if state.entities.is_folder(id) {
                return Err("A folder has no component.".into());
            }
            if position.is_some() {
                return Err("`position` is for a new entity; this one exists.".into());
            }
            id
        }
        None => {
            if effect.is_none() {
                return Err("`effect` is missing.".into());
            }
            let position = position.ok_or("`position` is missing.")?;
            let name = args.text("entity")?.or(args.text("effect")?);
            let name = state.entities.unique_name(name.unwrap_or("Effect"));
            let world = state.edit_entities();
            world
                .spawn(&name, Transform::at(position), None)
                .map_err(|error| error.to_string())?
        }
    };
    let mut component = (state.entities.get::<EffectComponent>(id)).unwrap_or_default();
    component.effect = effect.or(component.effect);
    component.seed = seed.unwrap_or(component.seed);
    let old = component.tuning;
    component.tuning = Tuning {
        intensity: intensity.unwrap_or(old.intensity),
        color: color.unwrap_or(old.color),
        size: size.unwrap_or(old.size),
        rate: rate.unwrap_or(old.rate),
    };
    state.edit_entities().insert(id, component);
    Ok(Outcome::json(&json!({
        "entity": state.entities.name(id),
        "id": format!("{:016x}", id.bits()),
    })))
}
