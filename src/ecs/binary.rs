//! The entities of a scene as the words of a `.rgterrain` file, all
//! little-endian and a whole number of 4-byte words:
//!
//! - a `u32` count of entities;
//! - each entity, parents before children (the order of `World::ids`): its
//!   identity and its parent's as `u64` (0 for none), the length of its name in
//!   bytes as `u32` then the UTF-8 name padded with zeros to whole words, the
//!   transform relative to the parent as ten `f32` (position, quaternion x y z w,
//!   scale), a `u32` mask of the components (bit 0 camera, bit 1 light,
//!   bit 2 model, bit 4 logic, or bit 3 alone for a folder, which has none), then the
//!   fields of each component present, in that order: camera, field of view, near
//!   plane and a `u32` flag for "play from here"; light, a `u32` kind (0 point,
//!   1 spot), red, green, blue, intensity, range and spot angle as `f32`;
//!   model, the identity of the model as `u64` (0 for none) and a `u32` flag for
//!   its shadows; logic, the name it is registered under (length and bytes, padded as
//!   the entity's, possibly empty), a `u32` count of parameters, then for each its name
//!   the same way, a `u32` kind (0 flag, 1 number, 2 vector, 3 effect) and its value: a
//!   `u32`, an `f32`, three `f32` or the identity of the effect as `u64` (0 for none);
//! - the length in bytes of the whole section, itself included, as a `u32`. The
//!   biome before the section takes whatever the file has left, so this last
//!   word is what says where the section begins.

use super::{
    component::{Camera, Light, LightKind, Logic, Model, Value, MAX_LOGIC_NAME_BYTES, MAX_PARAMS},
    id::{EffectId, EntityId, ModelId},
    transform::Transform,
    world::{World, MAX_ENTITIES, MAX_NAME_BYTES},
};
use glam::{Quat, Vec3};

const CAMERA: u32 = 1;
const LIGHT: u32 = 2;
const MODEL: u32 = 4;
const FOLDER: u32 = 8;
const LOGIC: u32 = 16;
const FLAG: u32 = 0;
const NUMBER: u32 = 1;
const VECTOR: u32 = 2;
const EFFECT: u32 = 3;
/// The count and the length: a scene without entities.
pub const MIN_BYTES: usize = 8;
/// The longest an entity can be: the name at its longest, the transform, the
/// mask and every component.
const MAX_ENTITY_BYTES: usize =
    8 + 8 + 4 + MAX_NAME_BYTES + 40 + 4 + 12 + 28 + 12 + MAX_LOGIC_BYTES;
const MAX_LOGIC_BYTES: usize =
    4 + MAX_LOGIC_NAME_BYTES + 4 + MAX_PARAMS * (4 + MAX_LOGIC_NAME_BYTES + 4 + 12);
pub const MAX_BYTES: usize = MIN_BYTES + MAX_ENTITIES * MAX_ENTITY_BYTES;

fn floats(bytes: &mut Vec<u8>, values: &[f32]) {
    bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
}

/// A length and UTF-8, padded with zeros to whole words.
fn text(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend((text.len() as u32).to_le_bytes());
    bytes.extend(text.as_bytes());
    bytes.resize(bytes.len().next_multiple_of(4), 0);
}

pub fn encode(world: &World) -> Vec<u8> {
    let ids = world.ids();
    let mut bytes = Vec::new();
    bytes.extend((ids.len() as u32).to_le_bytes());
    for id in ids {
        let (Some(name), Some(transform)) = (world.name(id), world.transform(id)) else {
            continue;
        };
        bytes.extend(id.bits().to_le_bytes());
        bytes.extend(world.parent(id).map_or(0, EntityId::bits).to_le_bytes());
        text(&mut bytes, name);
        let [px, py, pz] = transform.position.to_array();
        let [rx, ry, rz, rw] = transform.rotation.to_array();
        let [sx, sy, sz] = transform.scale.to_array();
        floats(&mut bytes, &[px, py, pz, rx, ry, rz, rw, sx, sy, sz]);
        let camera = world.get::<Camera>(id);
        let light = world.get::<Light>(id);
        let model = world.get::<Model>(id);
        let logic = world.get::<Logic>(id);
        let mask = if camera.is_some() { CAMERA } else { 0 }
            | if light.is_some() { LIGHT } else { 0 }
            | if model.is_some() { MODEL } else { 0 }
            | if logic.is_some() { LOGIC } else { 0 }
            | if world.is_folder(id) { FOLDER } else { 0 };
        bytes.extend(mask.to_le_bytes());
        if let Some(camera) = camera {
            floats(&mut bytes, &[camera.fov_deg, camera.near_m]);
            bytes.extend(u32::from(camera.play_from_here).to_le_bytes());
        }
        if let Some(light) = light {
            bytes.extend((light.kind as u32).to_le_bytes());
            let [r, g, b] = light.color;
            floats(
                &mut bytes,
                &[
                    r,
                    g,
                    b,
                    light.intensity,
                    light.range_m,
                    light.spot_angle_deg,
                ],
            );
        }
        if let Some(model) = model {
            bytes.extend(model.model.map_or(0, ModelId::bits).to_le_bytes());
            bytes.extend(u32::from(model.cast_shadows).to_le_bytes());
        }
        if let Some(logic) = logic {
            text(&mut bytes, &logic.name);
            bytes.extend((logic.params.len() as u32).to_le_bytes());
            for (name, value) in &logic.params {
                text(&mut bytes, name);
                match *value {
                    Value::Flag(flag) => {
                        bytes.extend(FLAG.to_le_bytes());
                        bytes.extend(u32::from(flag).to_le_bytes());
                    }
                    Value::Number(number) => {
                        bytes.extend(NUMBER.to_le_bytes());
                        floats(&mut bytes, &[number]);
                    }
                    Value::Vector(vector) => {
                        bytes.extend(VECTOR.to_le_bytes());
                        floats(&mut bytes, &vector);
                    }
                    Value::Effect(effect) => {
                        bytes.extend(EFFECT.to_le_bytes());
                        bytes.extend(effect.map_or(0, EffectId::bits).to_le_bytes());
                    }
                }
            }
        }
    }
    let length = (bytes.len() + 4) as u32;
    bytes.extend(length.to_le_bytes());
    bytes
}

/// Reads the words that `encode` made. A file that is not valid is refused:
/// numbers that are not finite, a rotation that is not a unit quaternion, an
/// identity that is zero or used twice, a parent that comes later or is missing,
/// names that are empty, long or used twice, a folder under an entity, more entities than a scene holds, or
/// more than one camera that plays.
pub fn decode(bytes: &[u8]) -> Result<World, String> {
    let bad = |what: &str| format!("the entities of the file are not valid: {what}");
    if bytes.len() < MIN_BYTES || bytes.len() > MAX_BYTES || !bytes.len().is_multiple_of(4) {
        return Err(bad("the section has the wrong length"));
    }
    let (body, last) = bytes.split_at(bytes.len() - 4);
    if u32::from_le_bytes([last[0], last[1], last[2], last[3]]) as usize != bytes.len() {
        return Err(bad("the length of the section does not match"));
    }
    let mut reader = Reader { bytes: body, at: 0 };
    let count = reader.word().unwrap_or(u32::MAX) as usize;
    if count > MAX_ENTITIES {
        return Err(bad("too many entities"));
    }
    let mut world = World::default();
    let mut playing = 0;
    for _ in 0..count {
        let truncated = || bad("an entity is cut short");
        let id = EntityId::from_bits(reader.long().ok_or_else(truncated)?)
            .ok_or_else(|| bad("an identity is zero"))?;
        let parent = match reader.long().ok_or_else(truncated)? {
            0 => None,
            bits => Some(EntityId::from_bits(bits).ok_or_else(|| bad("a parent is zero"))?),
        };
        let name_length = reader.word().ok_or_else(truncated)? as usize;
        if name_length == 0 || name_length > MAX_NAME_BYTES {
            return Err(bad("a name is empty or too long"));
        }
        let name = std::str::from_utf8(reader.take(name_length).ok_or_else(truncated)?)
            .map_err(|_| bad("a name is not text"))?
            .to_owned();
        reader.take(name_length.next_multiple_of(4) - name_length);
        let mut floats = [0.0; 10];
        for value in &mut floats {
            *value = f32::from_bits(reader.word().ok_or_else(truncated)?);
        }
        if !floats.iter().all(|value| value.is_finite()) {
            return Err(bad("a transform has a value that is not a number"));
        }
        let [px, py, pz, rx, ry, rz, rw, sx, sy, sz] = floats;
        let rotation = Quat::from_xyzw(rx, ry, rz, rw);
        if (rotation.length_squared() - 1.0).abs() > 1.0e-3 {
            return Err(bad("a rotation is not a unit quaternion"));
        }
        let transform = Transform {
            position: Vec3::new(px, py, pz),
            rotation,
            scale: Vec3::new(sx, sy, sz),
        };
        let mask = reader.word().ok_or_else(truncated)?;
        if mask != FOLDER && mask & !(CAMERA | LIGHT | MODEL | LOGIC) != 0 {
            return Err(bad("an entity has a component that is not known"));
        }
        world
            .restore(id, &name, transform, parent)
            .map_err(|error| bad(&error.to_string()))?;
        if mask == FOLDER {
            world
                .make_folder(id)
                .map_err(|error| bad(&error.to_string()))?;
        }
        if mask & CAMERA != 0 {
            let (fov, near) = (reader.float(), reader.float());
            let play = reader.word();
            let (Some(fov_deg), Some(near_m), Some(play)) = (fov, near, play) else {
                return Err(truncated());
            };
            if !fov_deg.is_finite() || !near_m.is_finite() || play > 1 {
                return Err(bad("a camera has a value that is not valid"));
            }
            playing += play;
            world.insert(
                id,
                Camera {
                    fov_deg,
                    near_m,
                    play_from_here: play == 1,
                },
            );
        }
        if mask & LIGHT != 0 {
            let kind = reader.word().ok_or_else(truncated)?;
            let mut values = [0.0; 6];
            for value in &mut values {
                *value = reader.float().ok_or_else(truncated)?;
            }
            if kind > 1 || !values.iter().all(|value| value.is_finite()) {
                return Err(bad("a light has a value that is not valid"));
            }
            let [r, g, b, intensity, range_m, spot_angle_deg] = values;
            world.insert(
                id,
                Light {
                    kind: if kind == 1 {
                        LightKind::Spot
                    } else {
                        LightKind::Point
                    },
                    color: [r, g, b],
                    intensity,
                    range_m,
                    spot_angle_deg,
                },
            );
        }
        if mask & MODEL != 0 {
            let (Some(bits), Some(shadows)) = (reader.long(), reader.word()) else {
                return Err(truncated());
            };
            if shadows > 1 {
                return Err(bad("a model has a value that is not valid"));
            }
            world.insert(
                id,
                Model {
                    model: ModelId::from_bits(bits),
                    cast_shadows: shadows == 1,
                },
            );
        }
        if mask & LOGIC != 0 {
            let logic = reader
                .logic()
                .ok_or_else(|| bad("a logic has a value that is not valid"))?;
            world.insert(id, logic);
        }
    }
    if playing > 1 {
        return Err(bad("more than one camera plays"));
    }
    if reader.at != reader.bytes.len() {
        return Err(bad("there is more after the last entity"));
    }
    Ok(world)
}

/// Reads words out of a section, `None` once it has run out.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, length: usize) -> Option<&[u8]> {
        let end = self.at.checked_add(length)?;
        let part = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(part)
    }

    fn word(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn float(&mut self) -> Option<f32> {
        self.word().map(f32::from_bits)
    }

    fn long(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    /// What `text` wrote, at most `MAX_LOGIC_NAME_BYTES` long.
    fn text(&mut self) -> Option<String> {
        let length = self.word()? as usize;
        if length > MAX_LOGIC_NAME_BYTES {
            return None;
        }
        let text = std::str::from_utf8(self.take(length)?).ok()?.to_owned();
        self.take(length.next_multiple_of(4) - length)?;
        Some(text)
    }

    fn logic(&mut self) -> Option<Logic> {
        let name = self.text()?;
        let count = self.word()? as usize;
        if count > MAX_PARAMS {
            return None;
        }
        let mut logic = Logic {
            name,
            params: Vec::with_capacity(count),
        };
        let finite = |value: f32| value.is_finite().then_some(value);
        for _ in 0..count {
            let name = self.text()?;
            let value = match self.word()? {
                FLAG => Value::Flag(match self.word()? {
                    0 => false,
                    1 => true,
                    _ => return None,
                }),
                NUMBER => Value::Number(finite(self.float()?)?),
                VECTOR => Value::Vector([
                    finite(self.float()?)?,
                    finite(self.float()?)?,
                    finite(self.float()?)?,
                ]),
                EFFECT => Value::Effect(EffectId::from_bits(self.long()?)),
                _ => return None,
            };
            if name.is_empty() || logic.get(&name).is_some() {
                return None;
            }
            logic.params.push((name, value));
        }
        Some(logic)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A section that breaks a rule is refused: an identity of zero, a name that
    /// another has in another case, a parent that has not been read yet.
    #[test]
    fn a_section_that_breaks_a_rule_is_refused() {
        let mut world = World::default();
        world.spawn("Aa", Transform::IDENTITY, None).unwrap();
        let second = world.spawn("Bb", Transform::IDENTITY, None).unwrap();
        let good = encode(&world);
        assert!(decode(&good).is_ok());

        let mut zero = good.clone();
        zero[4..12].fill(0);
        assert!(decode(&zero).is_err());

        let mut same = good.clone();
        let at = same.windows(2).position(|pair| pair == b"Bb").unwrap();
        same[at..at + 2].copy_from_slice(b"aA");
        assert!(decode(&same).is_err());

        // The first entity names the second as its parent, which comes after it.
        let mut early = good.clone();
        early[12..20].copy_from_slice(&second.bits().to_le_bytes());
        assert!(decode(&early).is_err());

        let mut short = good;
        short.truncate(short.len() - 4);
        assert!(decode(&short).is_err());
    }
}
