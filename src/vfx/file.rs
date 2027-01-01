//! `.vfx.toml`: a particle effect as text. The name of the file is the name of the
//! effect, and the identity in it is what the scenes keep.
//!
//! ```toml
//! version = 1
//! id = "7c1f0a9b3d5e4421"
//!
//! [[emitters]]
//! name = "Flames"
//! max_particles = 400
//! rate = 90.0
//! shape = { kind = "disc", radius = 0.35 }
//! lifetime_s = [0.5, 1.1]
//! speed = [0.8, 1.6]
//! buoyancy = 2.0
//! turbulence = { strength = 0.6, scale_m = 0.5 }
//! color_over_life = [[0.0, 1.0, 0.7, 0.2], [1.0, 0.5, 0.05, 0.0]]
//! blend = "additive"
//! ```
//!
//! A value that the file lacks is that of a new emitter, and a number out of its range
//! comes back into it. A key that is not known is refused.

use super::{
    Blend, Collision, Effect, EffectLight, Emitter, Exposed, Facing, Flipbook, ShapeKind, Space,
    Sprite, MAX_EMITTERS, MAX_KEYS, MAX_WARMUP_S,
};
use crate::{
    ecs::id::{EffectId, TextureId},
    text_file::{self, Reader},
};
use std::{io, path::Path};
use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};

pub const SUFFIX: &str = ".vfx.toml";
const VERSION: u32 = 1;

const SHAPES: [(&str, ShapeKind); 5] = [
    ("point", ShapeKind::Point),
    ("sphere", ShapeKind::Sphere),
    ("box", ShapeKind::Box),
    ("disc", ShapeKind::Disc),
    ("cone", ShapeKind::Cone),
];
const FACINGS: [(&str, Facing); 4] = [
    ("camera", Facing::Camera),
    ("flat", Facing::Flat),
    ("ribbon", Facing::Ribbon),
    ("solid", Facing::Solid),
];
const SPACES: [(&str, Space); 3] = [
    ("world", Space::World),
    ("entity", Space::Entity),
    ("camera", Space::Camera),
];
const EXPOSABLE: [&str; 4] = ["intensity", "color", "size", "rate"];
const BLENDS: [(&str, Blend); 2] = [("additive", Blend::Additive), ("alpha", Blend::Alpha)];
const COLLISIONS: [(&str, Collision); 4] = [
    ("none", Collision::None),
    ("bounce", Collision::Bounce),
    ("slide", Collision::Slide),
    ("die", Collision::Die),
];
const SPRITES: [(&str, Sprite); 3] = [
    ("soft", Sprite::Soft),
    ("puff", Sprite::Puff),
    ("disc", Sprite::Disc),
];

fn word<T: PartialEq + Copy>(words: &[(&'static str, T)], value: T) -> &'static str {
    let found = words.iter().find(|(_, known)| *known == value);
    found.map_or("", |&(word, _)| word)
}

/// The value that the word of `key` stands for, if the table has the key.
fn choice<T: Copy>(
    table: &mut Reader,
    key: &str,
    words: &[(&str, T)],
    value: &mut T,
) -> Result<(), String> {
    let Some(read) = table.text(key)? else {
        return Ok(());
    };
    let found = words.iter().find(|(word, _)| *word == read);
    let Some(&(_, found)) = found else {
        let known: Vec<String> = words
            .iter()
            .map(|(word, _)| format!("\"{word}\""))
            .collect();
        return Err(table.wrong(key, &format!("one of {}", known.join(", "))));
    };
    *value = found;
    Ok(())
}

fn curve_keys<const N: usize>(
    table: &mut Reader,
    key: &str,
    keys: &mut Vec<[f32; N]>,
) -> Result<(), String> {
    let rows = table.rows(key, N..=N)?;
    if rows.len() > MAX_KEYS {
        return Err(table.wrong(key, &format!("at most {MAX_KEYS} keys")));
    }
    // A curve that is not written stays as it is.
    if !rows.is_empty() {
        *keys = (rows.iter())
            .map(|row| std::array::from_fn(|at| row[at]))
            .collect();
    }
    Ok(())
}

fn emitter(mut table: Reader) -> Result<Emitter, String> {
    let mut emitter = Emitter::default();
    if let Some(name) = table.text("name")? {
        emitter.name = name.to_owned();
    }
    if let Some(parent) = table.text("born_from")? {
        emitter.born_from = parent.to_owned();
    }
    table.flag("on_hit", &mut emitter.on_hit)?;
    table.count("max_particles", &mut emitter.max_particles)?;
    table.number("rate", &mut emitter.rate)?;
    table.count("burst", &mut emitter.burst)?;
    table.number("per_metre", &mut emitter.per_metre)?;
    table.number("duration_s", &mut emitter.duration_s)?;
    table.flag("loop", &mut emitter.loops)?;
    table.numbers("offset", &mut emitter.offset)?;
    if let Some(mut shape) = table.table("shape")? {
        choice(&mut shape, "kind", &SHAPES, &mut emitter.shape.kind)?;
        shape.number("radius", &mut emitter.shape.radius)?;
        shape.numbers("size", &mut emitter.shape.size)?;
        shape.finish()?;
    }
    table.number("spread_deg", &mut emitter.spread_deg)?;
    table.numbers("lifetime_s", &mut emitter.lifetime_s)?;
    table.numbers("speed", &mut emitter.speed)?;
    table.number("inherit", &mut emitter.inherit)?;
    choice(&mut table, "space", &SPACES, &mut emitter.space)?;
    table.number("vortex_deg", &mut emitter.vortex_deg)?;
    table.numbers("size_m", &mut emitter.size_m)?;
    table.numbers("spin_deg", &mut emitter.spin_deg)?;
    table.number("gravity", &mut emitter.gravity)?;
    table.number("buoyancy", &mut emitter.buoyancy)?;
    table.number("drag", &mut emitter.drag)?;
    if let Some(mut turbulence) = table.table("turbulence")? {
        turbulence.number("strength", &mut emitter.turbulence.strength)?;
        turbulence.number("scale_m", &mut emitter.turbulence.scale_m)?;
        turbulence.finish()?;
    }
    table.number("wind", &mut emitter.wind)?;
    choice(&mut table, "collision", &COLLISIONS, &mut emitter.collision)?;
    table.number("bounce", &mut emitter.bounce)?;
    table.flag("on_objects", &mut emitter.on_objects)?;
    table.flag("casts_shadow", &mut emitter.casts_shadow)?;
    emitter.texture = table.identity("texture")?.and_then(TextureId::from_bits);
    if let Some(mut flipbook) = table.table("flipbook")? {
        flipbook.count("columns", &mut emitter.flipbook.columns)?;
        flipbook.count("rows", &mut emitter.flipbook.rows)?;
        flipbook.number("cycles", &mut emitter.flipbook.cycles)?;
        flipbook.finish()?;
    }
    curve_keys(&mut table, "size_over_life", &mut emitter.size_over_life)?;
    curve_keys(&mut table, "spin_over_life", &mut emitter.spin_over_life)?;
    curve_keys(
        &mut table,
        "opacity_over_life",
        &mut emitter.opacity_over_life,
    )?;
    curve_keys(&mut table, "color_over_life", &mut emitter.color_over_life)?;
    table.number("intensity", &mut emitter.intensity)?;
    table.number("stretch_s", &mut emitter.stretch_s)?;
    choice(&mut table, "blend", &BLENDS, &mut emitter.blend)?;
    choice(&mut table, "facing", &FACINGS, &mut emitter.facing)?;
    table.flag("lit", &mut emitter.lit)?;
    choice(&mut table, "sprite", &SPRITES, &mut emitter.sprite)?;
    table.number("distance_m", &mut emitter.distance_m)?;
    table.finish()?;
    Ok(emitter.clamped())
}

/// The identity and the effect of a parsed file. A file without an identity has `None`,
/// which `parse` lets a new effect be written from.
fn decode(document: &DocumentMut) -> Result<(Option<EffectId>, Effect), String> {
    let mut file = Reader::new(document);
    let id = file.identity("id")?.and_then(EffectId::from_bits);
    let mut warmup_s = 0.0_f32;
    file.number("warmup_s", &mut warmup_s)?;
    let light = match file.table("light")? {
        Some(mut table) => {
            let mut light = EffectLight::default();
            table.numbers("color", &mut light.color)?;
            table.number("intensity", &mut light.intensity)?;
            table.number("range_m", &mut light.range_m)?;
            table.numbers("offset", &mut light.offset)?;
            table.number("flicker", &mut light.flicker)?;
            table.number("fade_s", &mut light.fade_s)?;
            table.finish()?;
            Some(light.clamped())
        }
        None => None,
    };
    let mut exposed = Exposed::default();
    if let Some(mut table) = file.table("exposed")? {
        let settings = [
            &mut exposed.intensity,
            &mut exposed.color,
            &mut exposed.size,
            &mut exposed.rate,
        ];
        for (name, setting) in EXPOSABLE.into_iter().zip(settings) {
            table.flag(name, setting)?;
        }
        table.finish()?;
    }
    let emitters: Vec<Emitter> = (file.tables("emitters")?.into_iter())
        .map(emitter)
        .collect::<Result<_, _>>()?;
    file.finish()?;
    if !(1..=MAX_EMITTERS).contains(&emitters.len()) {
        return Err(format!(
            "An effect has 1 to {MAX_EMITTERS} `[[emitters]]`, not {}.",
            emitters.len()
        ));
    }
    let effect = Effect {
        emitters,
        warmup_s: warmup_s.clamp(0.0, MAX_WARMUP_S),
        light,
        exposed,
    };
    Ok((id, effect))
}

/// The effect of a text that was typed or sent, and its identity if it says one.
pub fn parse(text: &str) -> Result<(Option<EffectId>, Effect), String> {
    decode(&text_file::parse(text, VERSION)?)
}

pub fn load(path: &Path) -> Result<(EffectId, Effect), String> {
    let (id, effect) = decode(&text_file::read(path, VERSION)?)?;
    Ok((id.ok_or("It has no `id`.")?, effect))
}

fn inline(entries: &[(&str, Item)]) -> Item {
    let mut table = InlineTable::new();
    for (key, item) in entries {
        if let Some(value) = item.as_value() {
            table.insert(*key, value.clone());
        }
    }
    Item::Value(Value::InlineTable(table))
}

fn keys<const N: usize>(keys: &[[f32; N]]) -> Item {
    text_file::rows(keys.iter().map(|key| key.to_vec()))
}

fn table(emitter: &Emitter) -> Table {
    let mut out = Table::new();
    out["name"] = text_file::text(&emitter.name);
    // Left out for an emitter with births of its own.
    if !emitter.born_from.is_empty() {
        out["born_from"] = text_file::text(&emitter.born_from);
        out["on_hit"] = text_file::flag(emitter.on_hit);
    }
    out["max_particles"] = text_file::integer(emitter.max_particles);
    out["rate"] = text_file::number(emitter.rate);
    out["burst"] = text_file::integer(emitter.burst);
    out["per_metre"] = text_file::number(emitter.per_metre);
    out["duration_s"] = text_file::number(emitter.duration_s);
    out["loop"] = text_file::flag(emitter.loops);
    out["offset"] = text_file::numbers(&emitter.offset);
    let kind = ("kind", text_file::text(word(&SHAPES, emitter.shape.kind)));
    out["shape"] = match emitter.shape.kind {
        ShapeKind::Point => inline(&[kind]),
        ShapeKind::Box => inline(&[kind, ("size", text_file::numbers(&emitter.shape.size))]),
        ShapeKind::Sphere | ShapeKind::Disc | ShapeKind::Cone => {
            inline(&[kind, ("radius", text_file::number(emitter.shape.radius))])
        }
    };
    out["spread_deg"] = text_file::number(emitter.spread_deg);
    out["lifetime_s"] = text_file::numbers(&emitter.lifetime_s);
    out["speed"] = text_file::numbers(&emitter.speed);
    out["inherit"] = text_file::number(emitter.inherit);
    out["space"] = text_file::text(word(&SPACES, emitter.space));
    out["vortex_deg"] = text_file::number(emitter.vortex_deg);
    out["size_m"] = text_file::numbers(&emitter.size_m);
    out["spin_deg"] = text_file::numbers(&emitter.spin_deg);
    out["gravity"] = text_file::number(emitter.gravity);
    out["buoyancy"] = text_file::number(emitter.buoyancy);
    out["drag"] = text_file::number(emitter.drag);
    out["turbulence"] = inline(&[
        ("strength", text_file::number(emitter.turbulence.strength)),
        ("scale_m", text_file::number(emitter.turbulence.scale_m)),
    ]);
    out["wind"] = text_file::number(emitter.wind);
    out["collision"] = text_file::text(word(&COLLISIONS, emitter.collision));
    // Left out where they mean nothing.
    if emitter.collision != Collision::None {
        out["on_objects"] = text_file::flag(emitter.on_objects);
    }
    if emitter.casts_shadow {
        out["casts_shadow"] = text_file::flag(true);
    }
    if emitter.collision == Collision::Bounce {
        out["bounce"] = text_file::number(emitter.bounce);
    }
    if let Some(texture) = emitter.texture {
        out["texture"] = text_file::identity(texture.bits());
        if emitter.flipbook != Flipbook::default() {
            out["flipbook"] = inline(&[
                ("columns", text_file::integer(emitter.flipbook.columns)),
                ("rows", text_file::integer(emitter.flipbook.rows)),
                ("cycles", text_file::number(emitter.flipbook.cycles)),
            ]);
        }
    }
    out["size_over_life"] = keys(&emitter.size_over_life);
    out["spin_over_life"] = keys(&emitter.spin_over_life);
    out["opacity_over_life"] = keys(&emitter.opacity_over_life);
    out["color_over_life"] = keys(&emitter.color_over_life);
    out["intensity"] = text_file::number(emitter.intensity);
    out["stretch_s"] = text_file::number(emitter.stretch_s);
    out["blend"] = text_file::text(word(&BLENDS, emitter.blend));
    out["facing"] = text_file::text(word(&FACINGS, emitter.facing));
    out["lit"] = text_file::flag(emitter.lit);
    out["sprite"] = text_file::text(word(&SPRITES, emitter.sprite));
    out["distance_m"] = text_file::number(emitter.distance_m);
    out
}

/// The text of an effect.
pub fn document(id: EffectId, effect: &Effect) -> DocumentMut {
    let mut out = text_file::new(VERSION);
    out["id"] = text_file::identity(id.bits());
    out["warmup_s"] = text_file::number(effect.warmup_s);
    if let Some(light) = effect.light {
        let mut table = Table::new();
        table["color"] = text_file::numbers(&light.color);
        table["intensity"] = text_file::number(light.intensity);
        table["range_m"] = text_file::number(light.range_m);
        table["offset"] = text_file::numbers(&light.offset);
        table["flicker"] = text_file::number(light.flicker);
        table["fade_s"] = text_file::number(light.fade_s);
        out["light"] = Item::Table(table);
    }
    let exposed = effect.exposed;
    if exposed != Exposed::default() {
        let mut table = Table::new();
        let settings = [exposed.intensity, exposed.color, exposed.size, exposed.rate];
        for (name, setting) in EXPOSABLE.into_iter().zip(settings) {
            table[name] = text_file::flag(setting);
        }
        out["exposed"] = Item::Table(table);
    }
    let mut emitters = ArrayOfTables::new();
    for emitter in &effect.emitters {
        emitters.push(table(emitter));
    }
    out["emitters"] = Item::ArrayOfTables(emitters);
    out
}

/// Writes the file of an effect, over the one that is there if there is one.
pub fn save(id: EffectId, effect: &Effect, path: &Path) -> io::Result<()> {
    text_file::save(path, &document(id, effect))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfx::templates::TEMPLATES;

    #[test]
    fn an_effect_reads_back_as_it_was_written() {
        let id = EffectId::from_bits(0x7c1f_0a9b_3d5e_4421).unwrap();
        // Those that a new effect starts from say most of what an effect can.
        for template in TEMPLATES {
            let effect = (template.make)();
            let text = document(id, &effect).to_string();
            assert_eq!(parse(&text), Ok((Some(id), effect)), "{}", template.name);
        }
    }

    #[test]
    fn a_key_with_a_mistake_is_refused() {
        let text = "version = 1\n[[emitters]]\nrat = 3\n";
        assert_eq!(
            parse(text),
            Err("`emitters[0].rat` is not known.".to_owned())
        );
    }
}
