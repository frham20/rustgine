//! What a model is made of.

use crate::ecs::id::{MaterialId, ModelId};
use glam::{Mat4, Vec3};

/// The most levels of detail of a model.
pub const MAX_LEVELS: usize = 8;
/// The most triangles that a level may have, and the most materials and pictures
/// of a model: a file that goes past them is refused rather than fill the memory.
pub const MAX_TRIANGLES: usize = 5_000_000;
pub const MAX_MATERIALS: usize = 256;
pub const MAX_PICTURES: usize = 3 * MAX_MATERIALS;
/// The most bones of a model: a `Skin` names them with a byte, and 0 is the model itself.
pub const MAX_BONES: usize = 255;
/// The most remarks of an import that are kept.
pub const MAX_WARNINGS: usize = 100;
/// The longest side of a picture, in pixels. Larger ones are halved at the import.
pub const MAX_PICTURE_SIDE: u32 = 2048;
/// The farthest that a distance of a model can be, in metres.
pub const MAX_DISTANCE_M: f32 = 100_000.0;

/// A corner of a triangle, laid out as the vertex shader reads it. Metres, `y` up;
/// `v` runs down the picture.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// What moves a vertex, laid out as the vertex shader reads it. Bone 0 is the model
/// itself, and `i + 1` the one at `i` in its list.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Skin {
    pub bones: [u8; 4],
    /// How much each counts, of 255 in all.
    pub weights: [u8; 4],
}

impl Skin {
    /// Of a vertex that no bone moves.
    pub const NONE: Self = Self {
        bones: [0; 4],
        weights: [255, 0, 0, 0],
    };
}

/// A joint of the skeleton of a model.
#[derive(Clone, PartialEq, Debug)]
pub struct Bone {
    pub name: String,
    /// Always before the bone in the list.
    pub parent: Option<u32>,
    /// From the space of the bone to the one of the model, with the model at rest.
    pub rest: Mat4,
}

/// The words of a name in lowercase: `Wheel_FL`, `wheelFL` and `FLWheel` have the same.
pub fn words(name: &str) -> Vec<String> {
    word_slices(name).map(str::to_lowercase).collect()
}

/// The words of a name as they are written, for what reads names at each frame: nothing
/// is asked of the heap.
pub fn word_slices(name: &str) -> impl Iterator<Item = &str> {
    let mut rest = name;
    std::iter::from_fn(move || {
        rest = rest.trim_start_matches(|letter: char| !letter.is_alphanumeric());
        let mut letters = rest.char_indices().peekable();
        let (_, mut before) = letters.next()?;
        let mut end = rest.len();
        while let Some((at, letter)) = letters.next() {
            let starts = letter.is_uppercase()
                && (before.is_lowercase()
                    || before.is_uppercase()
                        && letters.peek().is_some_and(|&(_, next)| next.is_lowercase()));
            if starts || !letter.is_alphanumeric() {
                end = at;
                break;
            }
            before = letter;
        }
        let (word, left) = rest.split_at(end);
        rest = left;
        Some(word)
    })
}

/// Whether `word`, in lowercase, is one of the words of `name`.
pub fn has_word(name: &str, word: &str) -> bool {
    word_slices(name).any(|other| other.eq_ignore_ascii_case(word))
}

/// Whether `name` is made of these words, which are in lowercase, and of no others.
pub fn has_words(name: &str, words: &[&str]) -> bool {
    let mut others = word_slices(name);
    words.iter().all(|word| {
        others
            .next()
            .is_some_and(|other| other.eq_ignore_ascii_case(word))
    }) && others.next().is_none()
}

/// The triangles of a level that wear one material: a run of its indices.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Part {
    pub material: u32,
    pub first: u32,
    pub count: u32,
}

/// The mesh of a level of detail. Triangles turn counterclockwise seen from
/// outside.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Level {
    pub vertices: Vec<Vertex>,
    /// One for each vertex, or none at all if the model has no bones.
    pub skins: Vec<Skin>,
    pub indices: Vec<u32>,
    pub parts: Vec<Part>,
}

impl Level {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// What a material is to the shaders: a surface like any other, or one that the program
/// made for a level of the model. A file and the shaders know each by its number.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Shading {
    #[default]
    Surface = 0,
    /// The billboard of a model: a quad that turns to the camera and wears the view of the
    /// whole model that the camera has (`models/impostor.rs`).
    Billboard = 3,
    /// The colours of a level of voxels (`models/voxels.rs`).
    Voxels = 5,
}

impl Shading {
    /// Whether a material of this kind is one that the program made for a level of a
    /// model of the library, which is no material of the model.
    pub fn of_a_made_level(self) -> bool {
        matches!(self, Self::Billboard | Self::Voxels)
    }

    /// The kind of a number of a file.
    pub fn from_number(number: u32) -> Option<Self> {
        [Self::Surface, Self::Billboard, Self::Voxels]
            .into_iter()
            .find(|&shading| shading as u32 == number)
    }
}

/// How a surface of a model looks: a material of the library that it refers to, or else
/// what the model holds itself. The numbers multiply the pictures, where there are any.
#[derive(Clone, PartialEq, Debug)]
pub struct Material {
    /// What the file that was imported calls it.
    pub name: String,
    /// The material of the library that is drawn in place of what follows. Without it,
    /// or if the library no longer has it, what follows is drawn.
    pub link: Option<MaterialId>,
    /// Linear.
    pub color: [f32; 3],
    pub metal: f32,
    pub roughness: f32,
    /// Texels whose alpha is under this are cut out. 0 cuts nothing.
    pub cutoff: f32,
    pub double_sided: bool,
    /// Seen through: it covers what is behind it by `opacity` times the alpha of its colour.
    pub transparent: bool,
    pub opacity: f32,
    /// The colour, sRGB, with the alpha.
    pub color_map: Option<u32>,
    /// The normal in the space of the texture, as USD has it: green is up.
    pub normal_map: Option<u32>,
    /// The roughness in the green, the metal in the blue.
    pub surface_map: Option<u32>,
    pub shading: Shading,
}

impl Default for Material {
    /// What `UsdPreviewSurface` is when nothing is set.
    fn default() -> Self {
        Self {
            name: "Default".into(),
            link: None,
            color: [0.18; 3],
            metal: 0.0,
            roughness: 0.5,
            cutoff: 0.0,
            double_sided: false,
            transparent: false,
            opacity: 1.0,
            color_map: None,
            normal_map: None,
            surface_map: None,
            shading: Shading::Surface,
        }
    }
}

/// RGBA, 8 bits a channel, the top row first.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Picture {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}

/// How far a model is drawn, in metres from the camera, and how it casts its shadows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Distances {
    /// Where each level but the last gives way to the next.
    pub ends_m: [f32; MAX_LEVELS - 1],
    /// Past it the model is not drawn at all; `None` draws it to the horizon.
    pub hide_m: Option<f32>,
    /// Whether any copy of the model casts a shadow. A copy casts one only if it asks
    /// for it too.
    pub cast_shadows: bool,
    /// How many levels coarser than the one that is seen the shadow of a copy is drawn
    /// with, up to the last level.
    pub shadow_lod_bias: u32,
}

impl Distances {
    /// The distances that suit a model of this radius: at the last one it is about
    /// five pixels high on a screen of 1080 lines.
    pub fn for_radius(radius_m: f32) -> Self {
        let at = |radii: f32| (radii * radius_m).clamp(1.0, MAX_DISTANCE_M);
        Self {
            ends_m: [20.0, 50.0, 120.0, 180.0, 240.0, 300.0, 350.0].map(at),
            hide_m: Some(at(400.0)),
            cast_shadows: true,
            shadow_lod_bias: 0,
        }
        .ordered()
    }

    /// The same with each distance no less than the one before it, and in range.
    pub fn ordered(mut self) -> Self {
        let mut least = 0.0_f32;
        for end in &mut self.ends_m {
            // `max` leaves out what is not a number.
            *end = end.max(least).min(MAX_DISTANCE_M);
            least = *end;
        }
        self.hide_m = self.hide_m.map(|hide| hide.max(least).min(MAX_DISTANCE_M));
        self
    }

    /// The same for a model of `levels` levels: only the distances that it uses hold back
    /// one another, and the others stay between the last of them and the end.
    pub fn fitted(mut self, levels: usize) -> Self {
        let (used, unused) = self.ends_m.split_at_mut(levels - 1);
        let mut least = 0.0_f32;
        for end in used {
            *end = end.max(least).min(MAX_DISTANCE_M);
            least = *end;
        }
        self.hide_m = self.hide_m.map(|hide| hide.max(least).min(MAX_DISTANCE_M));
        let most = self.hide_m.unwrap_or(MAX_DISTANCE_M);
        for end in unused {
            *end = end.clamp(least, most);
            least = *end;
        }
        self
    }

    /// The distances as the culling of the forest takes them, for a model of `levels`
    /// levels: the level of a copy is the first whose end it is nearer than, and past the
    /// last it is not drawn.
    pub fn level_ends(&self, levels: usize) -> [f32; MAX_LEVELS] {
        // Far enough for any map, and its square is still a number.
        let mut ends = [self.hide_m.unwrap_or(1.0e9); MAX_LEVELS];
        ends[..levels - 1].copy_from_slice(&self.ends_m[..levels - 1]);
        ends
    }

    /// The level that a model of `levels` levels shows at this distance; `None` past
    /// the one where it is no longer drawn.
    pub fn level_at(&self, distance_m: f32, levels: usize) -> Option<usize> {
        if self.hide_m.is_some_and(|hide| distance_m >= hide) {
            return None;
        }
        let ends = &self.ends_m[..levels - 1];
        Some(ends.iter().filter(|&&end| distance_m >= end).count())
    }

    /// The level that casts the shadow of a copy that shows `level`, of a model of
    /// `levels` levels.
    pub fn shadow_level(&self, level: usize, levels: usize) -> usize {
        (level + self.shadow_lod_bias as usize).min(levels - 1)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Model {
    pub id: ModelId,
    /// The USD file that it came from.
    pub source: String,
    /// What the import had to leave out.
    pub warnings: Vec<String>,
    pub distances: Distances,
    /// The box around the finest level.
    pub min: Vec3,
    pub max: Vec3,
    /// None if nothing in the model moves. The parents come first.
    pub bones: Vec<Bone>,
    /// The finest first; there is always one.
    pub levels: Vec<Level>,
    pub materials: Vec<Material>,
    pub pictures: Vec<Picture>,
    /// How many of the last levels the program made by simplifying the finest one, as
    /// the file that was imported gave none.
    pub made_levels: usize,
}

impl Model {
    /// The materials that the model was made with: all but those of its billboard and of
    /// its voxels.
    pub fn own_materials(&self) -> impl Iterator<Item = &Material> {
        let made = |material: &&Material| !material.shading.of_a_made_level();
        self.materials.iter().filter(made)
    }

    /// The level that is a billboard, if one is.
    pub fn billboard_level(&self) -> Option<usize> {
        self.levels.iter().position(|level| {
            level.parts.iter().any(|part| {
                let material = self.materials.get(part.material as usize);
                material.is_some_and(|material| material.shading == Shading::Billboard)
            })
        })
    }

    /// Has the material at `index` be a material of the library. What the model held of
    /// it is dropped, with the pictures that nothing else wears.
    pub fn link(&mut self, index: usize, material: MaterialId) {
        if let Some(own) = self.materials.get_mut(index) {
            *own = Material {
                name: std::mem::take(&mut own.name),
                link: Some(material),
                double_sided: own.double_sided,
                ..Material::default()
            };
        }
        self.drop_unworn_pictures();
    }

    fn drop_unworn_pictures(&mut self) {
        let mut places = vec![None; self.pictures.len()];
        let mut kept = Vec::new();
        for material in &mut self.materials {
            for map in [
                &mut material.color_map,
                &mut material.normal_map,
                &mut material.surface_map,
            ] {
                if let Some(old) = map.map(|picture| picture as usize) {
                    let place = *places[old].get_or_insert_with(|| {
                        kept.push(std::mem::take(&mut self.pictures[old]));
                        kept.len() as u32 - 1
                    });
                    *map = Some(place);
                }
            }
        }
        self.pictures = kept;
    }
}

/// The box around the vertices of a level.
pub fn bounds(level: &Level) -> (Vec3, Vec3) {
    level.vertices.iter().map(|v| Vec3::from(v.position)).fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(min, max), p| (min.min(p), max.max(p)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ends that the forest's culling takes give the level that `level_at` gives.
    #[test]
    fn the_ends_of_the_culling_give_the_same_levels() {
        for hide_m in [Some(300.0), None] {
            let distances = Distances {
                ends_m: [50.0, 100.0, 200.0, 210.0, 220.0, 250.0, 260.0],
                hide_m,
                cast_shadows: true,
                shadow_lod_bias: 0,
            };
            for levels in 1..=MAX_LEVELS {
                let ends = distances.level_ends(levels);
                for distance in [0.0, 49.0, 50.0, 150.0, 200.0, 299.0, 300.0, 5000.0] {
                    let culled = ends.iter().position(|&end| distance < end);
                    assert_eq!(culled, distances.level_at(distance, levels));
                }
            }
        }
    }
}
