//! The levels of detail that the owner of a model chose: for each, a mesh from a file or
//! one that is made from the finest level. A model whose owner chose nothing has those of
//! its file. CPU only, no Direct3D.

use super::{
    model::{Distances, Level, Model, Skin, MAX_DISTANCE_M, MAX_LEVELS},
    voxels::{self, Voxelized, Voxels},
};

/// The widths that the atlas of a billboard can have, in pixels; it is half as high.
pub const ATLAS_WIDTHS: [u32; 4] = [512, 1024, 2048, 4096];

/// What a level of detail that is made can be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Auto {
    /// The finest level with fewer triangles.
    Mesh,
    /// One quad turned to the camera, which wears views of the finest level.
    Billboard,
    /// Boxes of a grid, each of one colour.
    Voxels,
}

/// Where the mesh of a level comes from when it is not made.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Origin {
    /// Nowhere yet: the level before is drawn in its place.
    None,
    /// The level of this number in the file of the geometry of the model.
    Level(usize),
    /// A file of its own, beside the text of the model: its name.
    File(String),
    /// A file of the content folder that is not of this level alone: its path from
    /// there. It stays where it is when the model is renamed, moved or deleted.
    Path(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Lod {
    /// The level is made, and `origin` is only kept for when it is not anymore.
    pub auto: Option<Auto>,
    pub origin: Origin,
    /// The width of the atlas of a billboard.
    pub atlas: u32,
    /// How a level of voxels is cut.
    pub voxels: Voxels,
}

impl Lod {
    pub const fn from_file(origin: Origin) -> Self {
        Self {
            auto: None,
            origin,
            atlas: super::impostor::WIDTH,
            voxels: Voxels::DEFAULT,
        }
    }

    pub const fn made(auto: Auto) -> Self {
        Self {
            auto: Some(auto),
            origin: Origin::None,
            atlas: super::impostor::WIDTH,
            voxels: Voxels::DEFAULT,
        }
    }

    /// The file of its own that the level names, whether or not it is drawn from it.
    pub fn file(&self) -> Option<&str> {
        match &self.origin {
            Origin::File(name) => Some(name),
            Origin::None | Origin::Level(_) | Origin::Path(_) => None,
        }
    }
}

/// The levels of a model whose owner chose none: the `levels` of its file, the last
/// `made` of which the program made, and the billboard that is asked for, which takes
/// the place of that level and of those after it.
pub fn default_of(levels: usize, made: usize, billboard: Option<u32>) -> Vec<Lod> {
    let own = levels.saturating_sub(made).max(1);
    let mut lods: Vec<Lod> = (0..levels.max(1))
        .map(|level| {
            if level < own {
                Lod::from_file(Origin::Level(level))
            } else {
                Lod::made(Auto::Mesh)
            }
        })
        .collect();
    if let Some(level) = billboard {
        // A model with fewer levels gets it after its last one.
        let at = (level as usize).min(lods.len()).clamp(1, MAX_LEVELS - 1);
        lods.truncate(at);
        lods.push(Lod::made(Auto::Billboard));
    }
    lods
}

/// Has the level `level` of a list be a billboard, or none of them. A shorter list gets
/// it after its last level.
pub fn set_billboard(lods: &mut Vec<Lod>, level: Option<usize>) {
    for lod in lods.iter_mut() {
        if lod.auto == Some(Auto::Billboard) {
            lod.auto = Some(Auto::Mesh);
        }
    }
    let Some(level) = level else {
        return;
    };
    let at = level.min(lods.len()).clamp(1, MAX_LEVELS - 1);
    match lods.get_mut(at) {
        Some(lod) => lod.auto = Some(Auto::Billboard),
        None => lods.push(Lod::made(Auto::Billboard)),
    }
}

/// The distances of a model of `levels` levels and of this radius once it has one more,
/// after the last: that one ends where a model of its size would, and the new one is
/// drawn up to where the model was.
pub fn with_one_more(mut distances: Distances, levels: usize, radius_m: f32) -> Distances {
    let last = levels - 1;
    if last < distances.ends_m.len() {
        let start = last.checked_sub(1).map_or(0.0, |at| distances.ends_m[at]);
        let usual = Distances::for_radius(radius_m).ends_m[last];
        let mut end = usual.max(start * 1.5).min(MAX_DISTANCE_M);
        // Halfway to where the model is hidden, rather than past it.
        if let Some(hide) = distances.hide_m.filter(|&hide| start < hide && end >= hide) {
            end = (start + hide) * 0.5;
        }
        distances.ends_m[last] = end;
        distances.hide_m = distances.hide_m.map(|hide| {
            if hide > end {
                hide
            } else {
                (end * 2.0).min(MAX_DISTANCE_M)
            }
        });
    }
    distances.fitted(levels + 1)
}

/// The distances of a model of `levels` levels without the level `at`, which is not the
/// first: the one before is drawn as far as that one was.
pub fn without(mut distances: Distances, levels: usize, at: usize) -> Distances {
    let mut until: Vec<Option<f32>> = distances.ends_m[..levels - 1]
        .iter()
        .map(|&end| Some(end))
        .chain([distances.hide_m])
        .collect();
    until.remove(at - 1);
    let last = until.pop().flatten();
    for (end, kept) in distances.ends_m.iter_mut().zip(until.iter().flatten()) {
        *end = *kept;
    }
    distances.hide_m = last;
    distances.fitted(levels - 1)
}

/// Gives `model` one more level, of voxels.
pub fn append_voxels(model: &mut Model, made: Voxelized) {
    let place = model.materials.len() as u32;
    let material = voxels::material(model.pictures.len() as u32, made.normals.is_some());
    model.materials.push(material);
    model.pictures.extend([made.color, made.surface]);
    model.pictures.extend(made.normals);
    let mut level = made.level;
    for part in &mut level.parts {
        part.material = place;
    }
    // A model with bones has what moves every vertex of every level.
    if !model.bones.is_empty() && level.skins.is_empty() {
        level.skins = vec![Skin::NONE; level.vertices.len()];
    }
    model.levels.push(level);
}

/// The finest level of `other`, made to be a level of `model`: it wears the materials of
/// `model` that have the names of its own, the others are added to `model`, and its bones
/// are those of `model` that have the names of its own.
pub fn taken(model: &mut Model, mut other: Model) -> Level {
    let mut level = std::mem::take(&mut other.levels[0]);
    let mut places = vec![None; other.materials.len()];
    for part in &mut level.parts {
        let from = part.material as usize;
        part.material = *places[from].get_or_insert_with(|| {
            let material = &other.materials[from];
            // The material of a billboard or of voxels is none to wear, whatever its name.
            let found = model
                .materials
                .iter()
                .position(|own| !own.shading.of_a_made_level() && own.name == material.name);
            let at = found.unwrap_or_else(|| {
                let mut material = material.clone();
                let maps = [
                    &mut material.color_map,
                    &mut material.normal_map,
                    &mut material.surface_map,
                ];
                for picture in maps.into_iter().flatten() {
                    model
                        .pictures
                        .push(other.pictures[*picture as usize].clone());
                    *picture = model.pictures.len() as u32 - 1;
                }
                model.materials.push(material);
                model.materials.len() - 1
            });
            at as u32
        });
    }
    if model.bones.is_empty() {
        level.skins = Vec::new();
    } else if level.skins.is_empty() {
        level.skins = vec![Skin::NONE; level.vertices.len()];
    } else {
        // Bone 0 is the model itself, and `i + 1` the one at `i`.
        let bones: Vec<u8> = std::iter::once(0)
            .chain(other.bones.iter().map(|bone| {
                let known = model.bones.iter().position(|own| own.name == bone.name);
                known.map_or(0, |at| at as u8 + 1)
            }))
            .collect();
        for skin in &mut level.skins {
            skin.bones = skin.bones.map(|bone| bones[usize::from(bone)]);
        }
    }
    level
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_is_added_and_removed_with_its_distance() {
        let distances = Distances {
            ends_m: [20.0, 50.0, 120.0, 180.0, 240.0, 300.0, 350.0],
            hide_m: Some(400.0),
            cast_shadows: true,
            shadow_lod_bias: 0,
        };
        let more = with_one_more(distances, 2, 1.0);
        assert_eq!(more.ends_m[..2], [20.0, 50.0]);
        assert_eq!(more.hide_m, Some(400.0));
        // Without the second of three, the first goes on to where it ended.
        let less = without(more, 3, 1);
        assert_eq!(less.ends_m[0], 50.0);
        assert_eq!(less.hide_m, Some(400.0));
        // Without the last, the one before is drawn to where the model was.
        let less = without(more, 3, 2);
        assert_eq!(less.ends_m[0], 20.0);
        assert_eq!(less.hide_m, Some(400.0));
        assert_eq!(less.level_at(399.0, 2), Some(1));
    }

    #[test]
    fn a_model_takes_levels_up_to_the_most_without_being_drawn_farther() {
        let mut distances = Distances::for_radius(1.0);
        for levels in 1..MAX_LEVELS {
            distances = with_one_more(distances.fitted(levels), levels, 1.0);
        }
        assert_eq!(distances.hide_m, Some(400.0));
        assert!(distances.ends_m.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(distances.level_at(399.0, MAX_LEVELS), Some(MAX_LEVELS - 1));
    }

    #[test]
    fn the_levels_of_a_file_are_the_ones_of_a_model_that_has_no_list() {
        let lods = default_of(3, 2, None);
        assert_eq!(lods[0], Lod::from_file(Origin::Level(0)));
        assert_eq!(lods[1..], [Lod::made(Auto::Mesh), Lod::made(Auto::Mesh)]);
        let mut lods = default_of(2, 0, Some(3));
        assert_eq!(lods[1], Lod::from_file(Origin::Level(1)));
        assert_eq!(lods[2], Lod::made(Auto::Billboard));
        set_billboard(&mut lods, Some(1));
        assert_eq!(lods[1].auto, Some(Auto::Billboard));
        assert_eq!(lods[1].origin, Origin::Level(1));
        assert_eq!(lods[2].auto, Some(Auto::Mesh));
    }
}
