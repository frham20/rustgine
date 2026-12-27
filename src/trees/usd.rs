//! Writes trees as a `.usdz` package: one `.usda` scene, readable text, and the
//! PNG pictures of its materials.
//!
//! Each tree is an `Xform` with the levels of detail as the variants of its
//! `lod` variant set. The materials are `UsdPreviewSurface`. A texture
//! coordinate is the one of the preview, `t` up the picture, so a picture is
//! written with its row 0 at the bottom.

use super::{
    bark::{Bark, BRANCHES, TRUNK},
    billboard::billboard,
    model::{generate, Detail, TreeMesh},
    params::ConiferParams,
    texture::{Materials, Texture},
    zip,
};
use glam::Vec3;
use std::fmt::Write;

/// The most trees that one package holds.
pub const MAX_VARIATIONS: u32 = 16;

/// What an export writes beside the full tree.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ExportSettings {
    /// `z` up, as some tools have it, instead of `y`.
    pub z_up: bool,
    /// Lengths in centimetres instead of metres.
    pub centimetres: bool,
    pub lod1: bool,
    pub lod2: bool,
    pub billboard: bool,
    /// The trees of the package, each from the next seed.
    pub variations: u32,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            z_up: false,
            centimetres: false,
            lod1: true,
            lod2: true,
            billboard: true,
            variations: 1,
        }
    }
}

/// A package and what is in it.
pub struct Package {
    pub bytes: Vec<u8>,
    /// The name of each level and the triangles of the first tree at it.
    pub levels: Vec<(&'static str, usize)>,
}

/// The `.usda` text under construction and the pictures that it refers to.
struct Scene {
    text: String,
    files: Vec<(String, Vec<u8>)>,
    settings: ExportSettings,
}

/// A list as USD writes it, without its brackets.
fn list<T>(items: impl IntoIterator<Item = T>, item: impl Fn(T) -> String) -> String {
    items.into_iter().map(item).collect::<Vec<_>>().join(", ")
}

fn png(texture: &Texture, alpha: bool) -> Result<Vec<u8>, png::EncodingError> {
    let [width, height] = texture.size;
    let channels = if alpha { 4 } else { 3 };
    let pixels: Vec<u8> = texture
        .rgba
        .chunks_exact(4 * width as usize)
        .rev()
        .flat_map(|row| {
            row.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|texel| &texel[..channels])
        })
        .copied()
        .collect();
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(if alpha {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    });
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&pixels)?;
    writer.finish()?;
    Ok(bytes)
}

/// How a material reads a picture of its own.
#[derive(Clone, Copy)]
enum Input {
    Color { cut_out: bool },
    Normal,
    Roughness,
}

impl Scene {
    fn line(&mut self, depth: usize, line: impl std::fmt::Display) {
        // Writing to a string does not fail.
        let _ = writeln!(self.text, "{:1$}{line}", "", 4 * depth);
    }

    /// A position in the axes and units of the package.
    fn point(&self, p: Vec3) -> Vec3 {
        let scale = if self.settings.centimetres {
            100.0
        } else {
            1.0
        };
        self.direction(p) * scale
    }

    fn direction(&self, d: Vec3) -> Vec3 {
        if self.settings.z_up {
            // A quarter turn about `x`, which keeps the handedness.
            Vec3::new(d.x, -d.z, d.y)
        } else {
            d
        }
    }

    /// Adds a `UsdPreviewSurface` named `name` at `scope`, with its pictures.
    fn material(
        &mut self,
        depth: usize,
        scope: &str,
        name: &str,
        textures: &[(Input, &str, &Texture)],
        roughness: f32,
    ) -> Result<(), png::EncodingError> {
        let path = format!("{scope}/{name}");
        self.line(depth, format_args!("def Material \"{name}\""));
        self.line(depth, "{");
        self.line(
            depth + 1,
            format_args!("token outputs:surface.connect = <{path}/Surface.outputs:surface>"),
        );
        self.line(depth + 1, "def Shader \"Surface\"");
        self.line(depth + 1, "{");
        self.line(depth + 2, "uniform token info:id = \"UsdPreviewSurface\"");
        for &(input, _, _) in textures {
            match input {
                Input::Color { cut_out } => {
                    self.line(
                        depth + 2,
                        format_args!(
                            "color3f inputs:diffuseColor.connect = <{path}/Color.outputs:rgb>"
                        ),
                    );
                    if cut_out {
                        self.line(
                            depth + 2,
                            format_args!("float inputs:opacity.connect = <{path}/Color.outputs:a>"),
                        );
                        self.line(depth + 2, "float inputs:opacityThreshold = 0.5");
                    }
                }
                Input::Normal => self.line(
                    depth + 2,
                    format_args!("normal3f inputs:normal.connect = <{path}/Normal.outputs:rgb>"),
                ),
                Input::Roughness => self.line(
                    depth + 2,
                    format_args!("float inputs:roughness.connect = <{path}/Roughness.outputs:r>"),
                ),
            }
        }
        if !textures.iter().any(|t| matches!(t.0, Input::Roughness)) {
            self.line(
                depth + 2,
                format_args!("float inputs:roughness = {roughness}"),
            );
        }
        self.line(depth + 2, "float inputs:metallic = 0");
        self.line(depth + 2, "token outputs:surface");
        self.line(depth + 1, "}");
        self.line(depth + 1, "def Shader \"Coordinates\"");
        self.line(depth + 1, "{");
        self.line(
            depth + 2,
            "uniform token info:id = \"UsdPrimvarReader_float2\"",
        );
        self.line(depth + 2, "string inputs:varname = \"st\"");
        self.line(depth + 2, "float2 outputs:result");
        self.line(depth + 1, "}");
        for &(input, file, texture) in textures {
            let (shader, color_space, output) = match input {
                Input::Color { .. } => ("Color", "sRGB", "float3 outputs:rgb"),
                Input::Normal => ("Normal", "raw", "float3 outputs:rgb"),
                Input::Roughness => ("Roughness", "raw", "float outputs:r"),
            };
            // A picture that several materials read is stored once.
            let file = format!("textures/{file}.png");
            let alpha = matches!(input, Input::Color { cut_out: true });
            if !self.files.iter().any(|(name, _)| *name == file) {
                self.files.push((file.clone(), png(texture, alpha)?));
            }
            self.line(depth + 1, format_args!("def Shader \"{shader}\""));
            self.line(depth + 1, "{");
            self.line(depth + 2, "uniform token info:id = \"UsdUVTexture\"");
            self.line(depth + 2, format_args!("asset inputs:file = @./{file}@"));
            self.line(
                depth + 2,
                format_args!("float2 inputs:st.connect = <{path}/Coordinates.outputs:result>"),
            );
            self.line(
                depth + 2,
                format_args!("token inputs:sourceColorSpace = \"{color_space}\""),
            );
            // The bark repeats round a branch and along it.
            let bark = matches!(name, "Bark" | "Trunk" | "Branches");
            let wrap = if bark { "repeat" } else { "clamp" };
            self.line(depth + 2, format_args!("token inputs:wrapS = \"{wrap}\""));
            self.line(depth + 2, format_args!("token inputs:wrapT = \"{wrap}\""));
            if let Input::Normal = input {
                self.line(depth + 2, "float4 inputs:scale = (2, 2, 2, 1)");
                self.line(depth + 2, "float4 inputs:bias = (-1, -1, -1, 0)");
            }
            self.line(depth + 2, output);
            if alpha {
                self.line(depth + 2, "float outputs:a");
            }
            self.line(depth + 1, "}");
        }
        self.line(depth, "}");
        Ok(())
    }

    /// Adds the triangles `indices` of `tree` as a mesh. `foliage` is seen from
    /// both sides.
    fn mesh(
        &mut self,
        depth: usize,
        name: &str,
        material: &str,
        tree: &TreeMesh,
        indices: &[u32],
        foliage: bool,
    ) {
        let (Some(&first), Some(&last)) = (indices.iter().min(), indices.iter().max()) else {
            return;
        };
        let vertices = &tree.vertices[first as usize..=last as usize];
        let points: Vec<Vec3> = vertices.iter().map(|v| self.point(v.position)).collect();
        let (min, max) = points.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(min, max), &p| (min.min(p), max.max(p)),
        );
        let triple = |v: Vec3| format!("({}, {}, {})", v.x, v.y, v.z);
        self.line(depth, format_args!("def Mesh \"{name}\" ("));
        self.line(depth + 1, "prepend apiSchemas = [\"MaterialBindingAPI\"]");
        self.line(depth, ")");
        self.line(depth, "{");
        let d = depth + 1;
        self.line(
            d,
            format_args!("float3[] extent = [{}, {}]", triple(min), triple(max)),
        );
        let counts = list(0..indices.len() / 3, |_| "3".to_string());
        self.line(d, format_args!("int[] faceVertexCounts = [{counts}]"));
        let ids = list(indices, |&i| (i - first).to_string());
        self.line(d, format_args!("int[] faceVertexIndices = [{ids}]"));
        self.line(d, format_args!("rel material:binding = <{material}>"));
        self.line(
            d,
            format_args!("point3f[] points = [{}]", list(points, triple)),
        );
        let normals = list(vertices, |v| triple(self.direction(v.normal)));
        self.line(d, format_args!("normal3f[] normals = [{normals}] ("));
        self.line(d + 1, "interpolation = \"vertex\"");
        self.line(d, ")");
        let st = list(vertices, |v| format!("({}, {})", v.uv.x, v.uv.y));
        self.line(d, format_args!("texCoord2f[] primvars:st = [{st}] ("));
        self.line(d + 1, "interpolation = \"vertex\"");
        self.line(d, ")");
        // The shade of the crown, for tools that read it.
        let occlusion = list(vertices, |v| v.occlusion.to_string());
        self.line(
            d,
            format_args!("float[] primvars:occlusion = [{occlusion}] ("),
        );
        self.line(d + 1, "interpolation = \"vertex\"");
        self.line(d, ")");
        self.line(d, "uniform token subdivisionScheme = \"none\"");
        if foliage {
            self.line(d, "uniform bool doubleSided = 1");
        }
        self.line(depth, "}");
    }
}

/// The package of the trees that `params` and `settings` describe.
pub fn package(
    params: &ConiferParams,
    bark: [Option<Bark>; 2],
    settings: ExportSettings,
) -> Result<Package, png::EncodingError> {
    let count = settings.variations.clamp(1, MAX_VARIATIONS);
    let materials = Materials::new(params, bark);
    // The trunk and the branches are one mesh while they wear the same.
    let split = params.trunk_material != params.branch_material;
    let grown = |tree: &ConiferParams, detail| {
        let mut mesh = generate(tree, detail);
        mesh.tile_bark(materials.tiling());
        mesh
    };
    let trees: Vec<(ConiferParams, TreeMesh)> = (0..count)
        .map(|i| {
            let mut tree = params.clamped();
            tree.seed = tree.seed.wrapping_add(i);
            (tree, grown(&tree, Detail::Full))
        })
        .collect();
    let root = if count == 1 { "Tree" } else { "Trees" };
    let scope = format!("/{root}/Materials");
    let mut scene = Scene {
        text: String::new(),
        files: Vec::new(),
        settings,
    };
    let unit = if settings.centimetres { "0.01" } else { "1" };
    let up = if settings.z_up { "Z" } else { "Y" };
    scene.line(0, "#usda 1.0");
    scene.line(0, "(");
    scene.line(1, format_args!("defaultPrim = \"{root}\""));
    scene.line(1, format_args!("metersPerUnit = {unit}"));
    scene.line(1, format_args!("upAxis = \"{up}\""));
    scene.line(0, ")");
    scene.line(0, "");

    // The billboards come first: each has a material of its own.
    let cards: Vec<_> = if settings.billboard {
        trees
            .iter()
            .map(|(_, tree)| billboard(tree, &materials))
            .collect()
    } else {
        Vec::new()
    };

    scene.line(0, format_args!("def Xform \"{root}\" ("));
    scene.line(1, "kind = \"component\"");
    if count == 1 {
        level_variants(&mut scene, 1);
    }
    scene.line(0, ")");
    scene.line(0, "{");
    scene.line(1, "def Scope \"Materials\"");
    scene.line(1, "{");
    let barks: &[(&str, &str, usize)] = if split {
        &[
            ("Trunk", "trunk", TRUNK),
            ("Branches", "branches", BRANCHES),
        ]
    } else {
        &[("Bark", "bark", TRUNK)]
    };
    for &(name, file, at) in barks {
        let bark = &materials.bark[at];
        scene.material(
            2,
            &scope,
            name,
            &[
                (
                    Input::Color { cut_out: false },
                    &format!("{file}_color"),
                    &bark.maps.color,
                ),
                (Input::Normal, &format!("{file}_normal"), &bark.maps.normal),
                (
                    Input::Roughness,
                    &format!("{file}_roughness"),
                    &bark.roughness,
                ),
            ],
            1.0,
        )?;
    }
    scene.material(
        2,
        &scope,
        "Needles",
        &[
            (
                Input::Color { cut_out: true },
                "needles_color",
                &materials.needles.color,
            ),
            (Input::Normal, "needles_normal", &materials.needles.normal),
        ],
        0.75,
    )?;
    for (i, card) in cards.iter().enumerate() {
        let file = format!("billboard_{}", i + 1);
        scene.material(
            2,
            &scope,
            &format!("Billboard{}", i + 1),
            &[(Input::Color { cut_out: true }, &file, &card.color)],
            0.9,
        )?;
    }
    scene.line(1, "}");

    // Side by side, so that the variations do not overlap.
    let spacing = 1.1
        * trees
            .iter()
            .map(|(_, tree)| tree.crown_diameter())
            .fold(0.0, f32::max);
    let mut levels = Vec::new();
    for (i, (tree_params, full)) in trees.iter().enumerate() {
        let depth = if count == 1 {
            1
        } else {
            scene.line(1, "");
            scene.line(1, format_args!("def Xform \"Tree{}\" (", i + 1));
            level_variants(&mut scene, 2);
            scene.line(1, ")");
            scene.line(1, "{");
            let at = scene.point(Vec3::X * spacing * i as f32);
            scene.line(
                2,
                format_args!("double3 xformOp:translate = ({}, {}, {})", at.x, at.y, at.z),
            );
            scene.line(2, "uniform token[] xformOpOrder = [\"xformOp:translate\"]");
            2
        };
        scene.line(depth, "variantSet \"lod\" = {");
        let meshed = [
            ("lod0", true, Detail::Full),
            ("lod1", settings.lod1, Detail::Reduced),
            ("lod2", settings.lod2, Detail::Low),
        ];
        for (name, wanted, detail) in meshed {
            if !wanted {
                continue;
            }
            let reduced;
            let mesh = if detail == Detail::Full {
                full
            } else {
                reduced = grown(tree_params, detail);
                &reduced
            };
            scene.line(depth + 1, format_args!("\"{name}\" {{"));
            let (bark, needles) = mesh.indices.split_at(mesh.needle_start);
            if split {
                let (trunk, branches) = bark.split_at(mesh.branch_start);
                for (name, indices) in [("Trunk", trunk), ("Branches", branches)] {
                    let material = format!("{scope}/{name}");
                    scene.mesh(depth + 2, name, &material, mesh, indices, false);
                }
            } else {
                let material = format!("{scope}/Bark");
                scene.mesh(depth + 2, "Bark", &material, mesh, bark, false);
            }
            let material = format!("{scope}/Needles");
            scene.mesh(depth + 2, "Foliage", &material, mesh, needles, true);
            scene.line(depth + 1, "}");
            if i == 0 {
                levels.push((name, mesh.triangle_count()));
            }
        }
        if let Some(card) = cards.get(i) {
            scene.line(depth + 1, "\"billboard\" {");
            let material = format!("{scope}/Billboard{}", i + 1);
            let mesh = &card.mesh;
            scene.mesh(depth + 2, "Card", &material, mesh, &mesh.indices, true);
            scene.line(depth + 1, "}");
            if i == 0 {
                levels.push(("billboard", mesh.triangle_count()));
            }
        }
        scene.line(depth, "}");
        if count > 1 {
            scene.line(1, "}");
        }
    }
    scene.line(0, "}");

    // The scene is the first file of a package.
    let mut files = vec![("tree.usda".to_string(), scene.text.into_bytes())];
    files.append(&mut scene.files);
    Ok(Package {
        bytes: zip::archive(&files),
        levels,
    })
}

/// The lines that declare the levels of detail of a tree, inside the
/// parentheses of its definition.
fn level_variants(scene: &mut Scene, depth: usize) {
    scene.line(depth, "variants = {");
    scene.line(depth + 1, "string lod = \"lod0\"");
    scene.line(depth, "}");
    scene.line(depth, "prepend variantSets = \"lod\"");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ecs::id::MaterialId, models::picture, trees::params::PRESETS};

    /// The bark of a material stands in its file as the picture of the library does.
    #[test]
    fn the_file_of_a_bark_has_the_upper_end_first() {
        let mut params = PRESETS[0].1;
        params.trunk_material = MaterialId::from_bits(1);
        // The lower end first, as a branch takes it.
        let texture = Texture {
            size: [1, 2],
            rgba: vec![20, 0, 0, 255, 10, 0, 0, 255],
        };
        let mut bark = Materials::new(&params, [None, None]).bark[TRUNK].clone();
        bark.maps.color = texture;
        bark.assigned = true;
        let package = package(&params, [Some(bark), None], ExportSettings::default());
        let bytes = package.expect("the tree is packaged").bytes;
        // The scene names the file too, but no picture follows it there.
        let name = b"textures/trunk_color.png";
        let start = bytes
            .windows(name.len())
            .enumerate()
            .filter(|(_, window)| window == name)
            .find_map(|(at, _)| {
                let after = &bytes[at + name.len()..];
                let near = &after[..after.len().min(100)];
                let png = near.windows(4).position(|window| window == b"\x89PNG")?;
                Some(at + name.len() + png)
            })
            .expect("the colour of the trunk is in the package");
        let decoded = picture::decode(&bytes[start..]).expect("a PNG");
        assert_eq!([decoded.rgba[0], decoded.rgba[4]], [10, 20]);
    }
}
