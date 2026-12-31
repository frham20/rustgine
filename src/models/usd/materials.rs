//! Reads the materials of a USD file. Only `UsdPreviewSurface` is known, which is
//! the one that every tool writes.

use super::{value, Outcome, Warnings};
use crate::models::{
    model::{Level, Material, Picture},
    picture::{combine, decode, shrink, Channel, Content},
};
use glam::Vec3;
use openusd::{
    ar::{self, Resolver},
    gf, sdf, usd, vt,
};
use openusd_schemas::shade::{self, nodes, ConnectableContext, Input, ProducerFilter};
use std::{collections::HashMap, rc::Rc};

/// What an input of a material reads in a picture.
struct Texture {
    picture: Rc<Picture>,
    /// The path of the file, to know a picture that is used again.
    file: String,
    /// The channel of the output that is connected; 0 for the colour.
    channel: usize,
    scale: [f32; 4],
    bias: [f32; 4],
    coordinates: Option<String>,
}

impl Texture {
    /// What a texel of the connected channel gives.
    fn value(&self, texel: u8) -> f32 {
        f32::from(texel) / 255.0 * self.scale[self.channel] + self.bias[self.channel]
    }

    /// Whether, of the texels that `triangles` of these coordinates wear, much of what the
    /// connected channel does not leave out is neither clear nor opaque.
    fn is_seen_through(&self, triangles: impl Iterator<Item = [[f32; 2]; 3]>) -> bool {
        let size = self.picture.size.map(|side| side as usize);
        let mut worn = vec![false; size[0] * size[1]];
        for uv in triangles {
            wear(uv, size, &mut worn);
        }
        let texels = self.picture.rgba.iter().skip(self.channel).step_by(4);
        let (mut seen, mut partly) = (0_usize, 0_usize);
        for value in texels
            .zip(worn)
            .filter(|&(_, worn)| worn)
            .map(|(&texel, _)| self.value(texel))
            .filter(|&value| value > 0.05)
        {
            seen += 1;
            partly += usize::from(value < 0.95);
        }
        4 * partly > seen
    }

    fn channel(&self, index: usize) -> Channel<'_> {
        Channel::Of {
            picture: &self.picture,
            index,
            scale: self.scale[index],
            bias: self.bias[index],
        }
    }

    /// Tells apart what is read, not where it goes.
    fn key(&self) -> String {
        let Self {
            file,
            channel,
            scale,
            bias,
            ..
        } = self;
        format!("{file}|{channel}|{scale:?}|{bias:?}")
    }
}

/// Marks the texels of a picture of `size` that a triangle of these coordinates wears:
/// those whose centre it covers, and those under its corners. The picture repeats.
fn wear(uv: [[f32; 2]; 3], size: [usize; 2], worn: &mut [bool]) {
    let [width, height] = size.map(|side| side as i64);
    let corners = uv.map(|[u, v]| [u * size[0] as f32, v * size[1] as f32]);
    let mut mark = |x: i64, y: i64| {
        worn[(y.rem_euclid(height) * width + x.rem_euclid(width)) as usize] = true;
    };
    for [x, y] in corners {
        mark(x.floor() as i64, y.floor() as i64);
    }
    // A triangle over many repeats of the picture is looked at over one of them.
    let span = |axis: usize, side: i64| {
        let low = corners.iter().map(|c| c[axis]).fold(f32::MAX, f32::min);
        let high = corners.iter().map(|c| c[axis]).fold(f32::MIN, f32::max);
        let low = low.floor() as i64;
        low..(high.ceil() as i64).min(low.saturating_add(side))
    };
    // Twice the area on each side of an edge, of the same sign inside, whichever way the
    // corners turn.
    let edge = |a: [f32; 2], b: [f32; 2], x: f32, y: f32| {
        (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
    };
    let [a, b, c] = corners;
    for y in span(1, height) {
        for x in span(0, width) {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let sides = [edge(a, b, px, py), edge(b, c, px, py), edge(c, a, px, py)];
            if sides.iter().all(|&s| s >= 0.0) || sides.iter().all(|&s| s <= 0.0) {
                mark(x, y);
            }
        }
    }
}

pub struct Materials {
    stage: usd::Stage,
    time: usd::TimeCode,
    /// The index of the materials already read, by path and whether two-sided.
    known: HashMap<(String, bool), u32>,
    materials: Vec<Material>,
    /// The name of the texture coordinates of each material.
    coordinates: Vec<Option<String>>,
    /// The opacity of the materials that may be transparent, by their index.
    masks: Vec<(u32, Texture)>,
    pictures: Vec<Picture>,
    picture_keys: Vec<String>,
    /// The files already decoded, by path and whether they are colours. `None` for
    /// the ones that cannot be read.
    files: HashMap<(String, bool), Option<Rc<Picture>>>,
    /// The names of the materials that those of the library take the place of.
    replaced: Vec<String>,
    /// The one being read is one of those: its pictures are not missed.
    stands_in: bool,
}

impl Materials {
    pub fn new(stage: usd::Stage, time: usd::TimeCode, replaced: Vec<String>) -> Self {
        Self {
            replaced,
            stands_in: false,
            stage,
            time,
            known: HashMap::new(),
            materials: Vec::new(),
            coordinates: Vec::new(),
            masks: Vec::new(),
            pictures: Vec::new(),
            picture_keys: Vec::new(),
            files: HashMap::new(),
        }
    }

    pub fn count(&self) -> usize {
        self.materials.len()
    }

    pub fn coordinates(&self, material: u32) -> &Option<String> {
        &self.coordinates[material as usize]
    }

    /// Makes transparent the materials that are cut out for want of a threshold but whose
    /// opacity, where the triangles of `levels` wear it, is partial for much of it, as that
    /// of tinted glass. The rest of a picture that materials share does not count.
    pub fn tell_glass_apart(&mut self, levels: &[Level]) {
        for (material, mask) in std::mem::take(&mut self.masks) {
            let triangles = levels.iter().flat_map(|level| {
                let parts = level.parts.iter().filter(move |p| p.material == material);
                parts.flat_map(move |part| {
                    let indices = &level.indices[part.first as usize..][..part.count as usize];
                    indices.as_chunks::<3>().0.iter().map(move |triangle| {
                        [0, 1, 2].map(|i| level.vertices[triangle[i] as usize].uv)
                    })
                })
            });
            if mask.is_seen_through(triangles) {
                let material = &mut self.materials[material as usize];
                material.cutoff = 0.0;
                material.transparent = true;
            }
        }
    }

    pub fn finish(self) -> (Vec<Material>, Vec<Picture>) {
        (self.materials, self.pictures)
    }

    fn add(&mut self, key: (String, bool), material: Material, coordinates: Option<String>) -> u32 {
        let index = self.materials.len() as u32;
        self.materials.push(material);
        self.coordinates.push(coordinates);
        self.known.insert(key, index);
        index
    }

    /// The material of a mesh that has none, of its colour if it has one.
    pub fn plain(&mut self, color: Option<Vec3>, double_sided: bool) -> u32 {
        let default = Material::default();
        let color = color
            .filter(|color| color.is_finite())
            .map_or(default.color, |c| c.clamp(Vec3::ZERO, Vec3::ONE).to_array());
        let key = (format!("{color:?}"), double_sided);
        if let Some(&index) = self.known.get(&key) {
            return index;
        }
        let material = Material {
            color,
            double_sided,
            ..default
        };
        self.add(key, material, None)
    }

    pub fn read(
        &mut self,
        bound: &shade::Material,
        double_sided: bool,
        warnings: &mut Warnings,
    ) -> Outcome<u32> {
        let path = bound.path().clone();
        let key = (path.as_str().to_owned(), double_sided);
        if let Some(&index) = self.known.get(&key) {
            return Ok(index);
        }
        let name = path.name().unwrap_or("Material").to_owned();
        self.stands_in = self.replaced.contains(&name);
        let mut material = Material {
            name: name.clone(),
            double_sided,
            ..Material::default()
        };
        let surface = match shade::read_preview_surface(&self.stage, &path)? {
            Some(read) => shade::Shader::get(&self.stage, read.shader)?
                .map(nodes::PreviewSurface::from_shader)
                .transpose()?
                .flatten(),
            None => None,
        };
        let Some(surface) = surface else {
            warnings.add(format!(
                "The material {name} has no UsdPreviewSurface and is drawn grey."
            ));
            return Ok(self.add(key, material, None));
        };

        let color = self.texture(&surface.diffuse_color_input(), true, warnings)?;
        let normal = self.texture(&surface.normal_input(), false, warnings)?;
        let roughness = self.texture(&surface.roughness_input(), false, warnings)?;
        let metal = self.texture(&surface.metallic_input(), false, warnings)?;
        let opacity = self.texture(&surface.opacity_input(), false, warnings)?;

        if let Some(value) = self.number::<gf::Vec3f>(&surface.diffuse_color_input())? {
            material.color = [value.x, value.y, value.z].map(|c| c.clamp(0.0, 1.0));
        }
        if let Some(value) = self.number::<f32>(&surface.metallic_input())? {
            material.metal = value.clamp(0.0, 1.0);
        }
        if let Some(value) = self.number::<f32>(&surface.roughness_input())? {
            material.roughness = value.clamp(0.0, 1.0);
        }
        if self.number::<i32>(&surface.use_specular_workflow_input())? == Some(1) {
            material.metal = 0.0;
        }
        let glow = self.number::<gf::Vec3f>(&surface.emissive_color_input())?;
        if glow.is_some_and(|glow| glow.x + glow.y + glow.z > 0.0)
            || surface
                .emissive_color_input()
                .attribute()
                .has_authored_connections()?
        {
            warnings.add(format!(
                "The light that the material {name} gives is left out."
            ));
        }

        let threshold = self
            .number::<f32>(&surface.opacity_threshold_input())?
            .unwrap_or(0.0);
        // Many tools connect the opacity of pictures that are all opaque.
        let mask = opacity.filter(|mask| {
            let read = mask.channel;
            !mask
                .picture
                .rgba
                .iter()
                .skip(read)
                .step_by(4)
                .all(|&a| mask.value(a) > 0.98)
        });
        if mask.is_some() {
            // With a threshold, the material is cut out. Without one it is cut out at
            // half, until `tell_glass_apart` has seen what its triangles wear of it.
            material.cutoff = if threshold > 0.0 {
                threshold.min(1.0)
            } else {
                0.5
            };
        } else if let Some(opacity) = self
            .number::<f32>(&surface.opacity_input())?
            .filter(|&opacity| opacity < 1.0)
        {
            material.transparent = true;
            material.opacity = opacity.max(0.0);
        }

        let coordinates = [&color, &normal, &roughness, &metal, &mask]
            .into_iter()
            .flatten()
            .find_map(|texture| texture.coordinates.clone());
        if [&color, &normal, &roughness, &metal, &mask]
            .into_iter()
            .flatten()
            .any(|texture| texture.coordinates != coordinates)
        {
            warnings.add(format!(
                "The material {name} has several texture coordinates, only the first are used."
            ));
        }

        let key_of = |texture: &Option<Texture>| texture.as_ref().map(Texture::key);
        if let Some(color) = &color {
            // The scale of a colour is in linear light, so it is not in the picture.
            material.color = [0, 1, 2].map(|i| color.scale[i].clamp(0.0, 1.0));
        }
        if color.is_some() || mask.is_some() {
            let file = color.as_ref().map(|color| color.file.clone());
            let plain = |index: usize| match &color {
                Some(color) => Channel::Of {
                    picture: &color.picture,
                    index,
                    scale: 1.0,
                    bias: 0.0,
                },
                None => Channel::Value(255),
            };
            let alpha = mask
                .as_ref()
                .map_or(Channel::Value(255), |mask| mask.channel(mask.channel));
            material.color_map = Some(self.picture(
                format!("color {file:?} {:?}", key_of(&mask)),
                [plain(0), plain(1), plain(2), alpha],
            ));
        }
        if let Some(normal) = &normal {
            // The scale and bias of a normal unpack it to -1..1: only a green that
            // goes down the picture is worth keeping, by turning it over.
            let down = normal.scale[1] < 0.0;
            let channel = |index: usize| Channel::Of {
                picture: &normal.picture,
                index,
                scale: if index == 1 && down { -1.0 } else { 1.0 },
                bias: if index == 1 && down { 1.0 } else { 0.0 },
            };
            material.normal_map = Some(self.picture(
                format!("normal {} {down}", normal.file),
                [channel(0), channel(1), channel(2), Channel::Value(255)],
            ));
        }
        if roughness.is_some() || metal.is_some() {
            if roughness.is_some() {
                material.roughness = 1.0;
            }
            if metal.is_some() {
                material.metal = 1.0;
            }
            let green = roughness
                .as_ref()
                .map_or(Channel::Value(255), |t| t.channel(t.channel));
            let blue = metal
                .as_ref()
                .map_or(Channel::Value(255), |t| t.channel(t.channel));
            material.surface_map = Some(self.picture(
                format!("surface {:?} {:?}", key_of(&roughness), key_of(&metal)),
                [Channel::Value(255), green, blue, Channel::Value(255)],
            ));
        }
        let index = self.add(key, material, coordinates);
        if let Some(mask) = mask.filter(|_| threshold <= 0.0) {
            self.masks.push((index, mask));
        }
        Ok(index)
    }

    /// The index of the picture made of `channels`, which `key` describes.
    fn picture(&mut self, key: String, channels: [Channel; 4]) -> u32 {
        let index = self
            .picture_keys
            .iter()
            .position(|known| *known == key)
            .unwrap_or_else(|| {
                self.pictures.push(combine(channels));
                self.picture_keys.push(key);
                self.pictures.len() - 1
            });
        index as u32
    }

    /// The attribute that gives the value of an input, through its connections.
    fn producer(&self, input: &Input, filter: ProducerFilter) -> Outcome<Option<usd::Attribute>> {
        let produced =
            ConnectableContext::default().value_producing_attributes(input.clone(), filter)?;
        Ok(produced.first().map(|source| source.attribute().clone()))
    }

    /// The constant of an input, `None` if it is not set or a shader computes it.
    fn number<T: vt::FromValueCast>(&self, input: &Input) -> Outcome<Option<T>> {
        match self.producer(input, ProducerFilter::Any)? {
            Some(attribute) if !attribute.name().starts_with("outputs:") => {
                value(&attribute, self.time)
            }
            _ => Ok(None),
        }
    }

    fn texture(
        &mut self,
        input: &Input,
        is_color: bool,
        warnings: &mut Warnings,
    ) -> Outcome<Option<Texture>> {
        let Some(output) = self.producer(input, ProducerFilter::ShaderOutputsOnly)? else {
            return Ok(None);
        };
        let Some(shader) = shade::Shader::get(&self.stage, output.path().prim_path())? else {
            return Ok(None);
        };
        let Some(texture) = nodes::UVTexture::from_shader(shader)? else {
            warnings.add("A material that computes its look with other shaders is simplified.");
            return Ok(None);
        };
        let file = match self.producer(&texture.file_input(), ProducerFilter::Any)? {
            Some(attribute) => attribute.get_at::<sdf::AssetPath>(self.time)?,
            None => None,
        };
        let Some(file) = file.filter(|file| !file.asset_path().is_empty()) else {
            warnings.add("A texture without a file is left out.");
            return Ok(None);
        };
        let Some(picture) = self.file(&file, is_color, warnings) else {
            return Ok(None);
        };
        let channel = match output.name() {
            "outputs:g" => 1,
            "outputs:b" => 2,
            "outputs:a" => 3,
            _ => 0,
        };
        let coordinates = self.coordinates_of(&texture, warnings)?;
        Ok(Some(Texture {
            picture,
            file: file.resolved_path().unwrap_or(file.asset_path()).to_owned(),
            channel,
            scale: self.number(&texture.scale_input())?.unwrap_or([1.0; 4]),
            bias: self.number(&texture.bias_input())?.unwrap_or([0.0; 4]),
            coordinates,
        }))
    }

    /// The name of the texture coordinates that a texture is read with.
    fn coordinates_of(
        &self,
        texture: &nodes::UVTexture,
        warnings: &mut Warnings,
    ) -> Outcome<Option<String>> {
        let mut input = texture.st_input();
        // At most a transform, then the primvar.
        for _ in 0..2 {
            let Some(output) = self.producer(&input, ProducerFilter::ShaderOutputsOnly)? else {
                return Ok(None);
            };
            let Some(shader) = shade::Shader::get(&self.stage, output.path().prim_path())? else {
                return Ok(None);
            };
            if let Some(reader) = nodes::PrimvarReaderFloat2::from_shader(shader.clone())? {
                return self.number(&reader.varname_input());
            }
            let Some(transform) = nodes::Transform2d::from_shader(shader)? else {
                return Ok(None);
            };
            let still = |value: Option<gf::Vec2f>, rest: f32| {
                value.is_none_or(|v| v.x == rest && v.y == rest)
            };
            let pair = |input: Input| -> Outcome<Option<gf::Vec2f>> {
                Ok(input.attribute().get_at(self.time)?)
            };
            let turned = self.number::<f32>(&transform.rotation_input())?;
            if !still(pair(transform.scale_input())?, 1.0)
                || !still(pair(transform.translation_input())?, 0.0)
                || turned.is_some_and(|turned| turned != 0.0)
            {
                warnings.add("The scale, turn or shift of a texture is left out.");
            }
            input = transform.in_input();
        }
        Ok(None)
    }

    /// The picture in a file, or in the package of the scene.
    fn file(
        &mut self,
        file: &sdf::AssetPath,
        is_color: bool,
        warnings: &mut Warnings,
    ) -> Option<Rc<Picture>> {
        let path = file.resolved_path().unwrap_or(file.asset_path()).to_owned();
        let key = (path.clone(), is_color);
        if let Some(known) = self.files.get(&key) {
            return known.clone();
        }
        let read = if path.contains("<UDIM>") {
            Err("pictures in tiles are not supported".to_owned())
        } else {
            ar::DefaultResolver::new()
                .open_asset(&ar::ResolvedPath::new(&path))
                .and_then(|mut asset| asset.read_all())
                .map_err(|error| error.to_string())
                .and_then(|bytes| decode(&bytes))
        };
        let picture = match read {
            Ok(picture) => {
                let content = if is_color {
                    Content::Color
                } else {
                    Content::Data
                };
                Some(Rc::new(shrink(picture, content)))
            }
            // What reads it still says which texture coordinates the mesh is drawn
            // with, so a blank takes its place, for that material only.
            Err(_) if self.stands_in => {
                return Some(Rc::new(Picture {
                    size: [1, 1],
                    rgba: vec![255; 4],
                }))
            }
            Err(error) => {
                warnings.add(format!(
                    "The picture {} is left out: {error}.",
                    file.asset_path()
                ));
                None
            }
        };
        self.files.insert(key, picture.clone());
        picture
    }
}
