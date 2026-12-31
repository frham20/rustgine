//! Reads a model from a USD file: `.usda`, `.usdc`, `.usd` or `.usdz`.
//!
//! The meshes of the scene become one model, in metres and `y` up, in the pose of
//! the first frame, but for those that a skeleton moves: they are in the pose that they
//! were bound to it in, and keep its bones. The levels of detail are the ones that the file gives, in
//! any of these ways: a variant set named `lod`; prims with the `LODRootAPI`,
//! whose children are the levels; names that end in `LOD0`, `LOD1`... A mesh that
//! belongs to no level is in them all.
//!
//! This file, `materials` and `skeleton` are the only ones that know the `openusd` crate.

mod materials;
mod skeleton;

use super::{
    model::{
        bounds, Distances, Level, Model, Part, Skin, Vertex, MAX_LEVELS, MAX_MATERIALS,
        MAX_TRIANGLES, MAX_WARNINGS,
    },
    simplify,
    triangulate::{area_normal, triangles},
};
use crate::ecs::id::ModelId;
use glam::{DMat3, DMat4, DVec3, Vec3};
use materials::Materials;
use openusd::{
    gf, sdf,
    usd::{self, SchemaBase},
    vt::{self, FromValueCast},
};
use openusd_schemas::{
    geom::{
        self, GprimSchema, ImageableExt, Interpolation, MeshSchema, PointBasedExt,
        PointBasedSchema, SubsetSchema,
    },
    shade::MaterialBindingAPI,
};
use skeleton::Skeletons;
use std::{
    collections::{BTreeMap, HashMap},
    error::Error,
    path::Path,
};

/// How the remark about the levels that were made starts. It no longer holds once a
/// list says what the levels are.
pub const MADE_REMARK: &str = "The file has one level of detail";

/// The extensions of the files that are read.
pub const EXTENSIONS: [&str; 4] = ["usd", "usda", "usdc", "usdz"];

type Outcome<T> = Result<T, Box<dyn Error>>;

/// What was left out, each once.
#[derive(Default)]
struct Warnings(Vec<String>);

impl Warnings {
    fn add(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.0.len() < MAX_WARNINGS && !self.0.contains(&text) {
            self.0.push(text);
        }
    }
}

/// Imports the model in the file at `path` as the model `id`. The flag says whether that
/// file holds all of it: one that takes meshes from other files cannot be kept alone.
/// The pictures of the materials named in `replaced`, which wear those of the library,
/// need not be there.
pub fn import(path: &Path, id: ModelId, replaced: Vec<String>) -> Result<(Model, bool), String> {
    read(path, id, replaced).map_err(|error| error.to_string())
}

fn read(path: &Path, id: ModelId, replaced: Vec<String>) -> Outcome<(Model, bool)> {
    let source = path.to_str().ok_or("The path is not valid Unicode.")?;
    let stage = usd::Stage::builder()
        .schema_registry(openusd_schemas::schema_registry())
        .open(source)?;
    let unit_m = geom::stage_meters_per_unit(&stage)?;
    if !(unit_m.is_finite() && unit_m > 0.0) {
        return Err("The unit of length of the file is not valid.".into());
    }
    let turn = match geom::stage_up_axis(&stage)? {
        geom::UpAxis::Z => DMat3::from_cols(DVec3::X, DVec3::NEG_Z, DVec3::Y),
        _ => DMat3::IDENTITY,
    };
    let time = usd::TimeCode::new(stage.start_time_code());
    let mut reader = Reader {
        time,
        to_model: DMat4::from_mat3(turn * unit_m),
        materials: Materials::new(stage.clone(), time, replaced),
        skeletons: Skeletons::default(),
        warnings: Warnings::default(),
        stage,
    };
    let variants = reader.lod_variants()?;
    let mut levels: Vec<Level> = Vec::new();
    let mut thresholds = Vec::new();
    // How many levels the file has, known once the first one has been read.
    let mut wanted = variants.iter().map(|v| v.names.len()).max().unwrap_or(1);
    let mut index = 0;
    while index < wanted.min(MAX_LEVELS) {
        for variant in &variants {
            let name = &variant.names[index.min(variant.names.len() - 1)];
            variant.prim.variant_set(&variant.set).set_selection(name)?;
        }
        let scene = reader.scene()?;
        wanted = scene
            .groups
            .iter()
            .map(|group| group.numbers.len())
            .fold(wanted, usize::max);
        if thresholds.is_empty() {
            thresholds = scene.thresholds.iter().map(|t| t * unit_m as f32).collect();
        }
        let level = reader.level(&scene, index)?;
        if level.indices.is_empty() {
            reader
                .warnings
                .add(format!("Level of detail {index} has nothing to draw."));
        } else {
            levels.push(level);
        }
        index += 1;
    }
    if wanted > MAX_LEVELS {
        reader.warnings.add(format!(
            "The file has {wanted} levels of detail, only the first {MAX_LEVELS} are kept."
        ));
    }
    let broken = reader.stage.composition_errors();
    if !broken.is_empty() {
        reader.warnings.add(format!(
            "Files that the scene refers to could not be read: {}.",
            broken.len()
        ));
    }
    let bones = reader.skeletons.finish();
    if bones.is_empty() {
        for level in &mut levels {
            level.skins = Vec::new();
        }
    }
    let finest = levels.first().ok_or("The file has no mesh to draw.")?;
    let (min, max) = bounds(finest);
    let mut distances = Distances::for_radius((max - min).length() * 0.5);
    for (end, threshold) in distances.ends_m.iter_mut().zip(thresholds) {
        *end = threshold;
    }
    reader.materials.tell_glass_apart(&levels);
    let (materials, pictures) = reader.materials.finish();
    let mut made_levels = 0;
    if let [finest] = &levels[..] {
        let made = simplify::coarser(finest, &materials, (max - min).length() * 0.5);
        made_levels = made.len();
        if !made.is_empty() {
            reader
                .warnings
                .add(format!("{MADE_REMARK}: {} more were made.", made.len()));
        }
        for (end, (start, level)) in distances.ends_m.iter_mut().zip(made) {
            *end = start;
            levels.push(level);
        }
    }
    // The layers that were opened: that of the file, and that of the session if any.
    let alone = reader.stage.layer_count() <= 1 + usize::from(reader.stage.has_session_layer())
        || path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("usdz"));
    let model = Model {
        id,
        source: source.to_owned(),
        warnings: reader.warnings.0,
        distances: distances.ordered(),
        min,
        max,
        bones,
        levels,
        materials,
        pictures,
        made_levels,
    };
    Ok((model, alone))
}

/// A variant set that holds levels of detail, its variants the finest first.
struct LodVariants {
    prim: usd::Prim,
    set: String,
    names: Vec<String>,
}

/// Prims of which one at a time is drawn: the numbers of its levels, in order.
struct Group {
    name: String,
    numbers: Vec<usize>,
}

/// A mesh, and the group and the number of the level that it is of.
struct Found {
    prim: usd::Prim,
    level: Option<(usize, usize)>,
}

#[derive(Default)]
struct Scene {
    meshes: Vec<Found>,
    groups: Vec<Group>,
    /// Where the levels change, in the unit of the file, if it says so.
    thresholds: Vec<f32>,
}

impl Scene {
    fn tag(&mut self, group: String, number: usize) -> (usize, usize) {
        let index = self
            .groups
            .iter()
            .position(|known| known.name == group)
            .unwrap_or_else(|| {
                self.groups.push(Group {
                    name: group,
                    numbers: Vec::new(),
                });
                self.groups.len() - 1
            });
        let numbers = &mut self.groups[index].numbers;
        if let Err(at) = numbers.binary_search(&number) {
            numbers.insert(at, number);
        }
        (index, number)
    }
}

/// The digits that a name ends with, as a number, and what is before them.
fn trailing_number(name: &str) -> Option<(&str, usize)> {
    let start = name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    Some((&name[..start], name[start..].parse().ok()?))
}

/// The number of the level that a name such as `Rock_LOD2` tells, and the rest.
fn lod_suffix(name: &str) -> Option<(&str, usize)> {
    let (stem, number) = trailing_number(name)?;
    let base = stem.get(..stem.len().checked_sub(3)?)?;
    let marked = stem[base.len()..].eq_ignore_ascii_case("lod");
    (marked && (base.is_empty() || base.ends_with('_'))).then_some((base, number))
}

/// Where a variant goes among the levels of detail.
fn variant_rank(name: &str) -> (bool, usize) {
    let name = name.to_ascii_lowercase();
    let flat = ["billboard", "impostor", "imposter"]
        .iter()
        .any(|word| name.contains(word));
    let rank = match trailing_number(&name) {
        Some((_, number)) => number,
        None if name.contains("high") => 0,
        None if name.contains("med") || name.contains("mid") => 1,
        None if name.contains("low") => 2,
        None => 3,
    };
    (flat, rank)
}

/// Values of a mesh and which part of it each is for.
struct Spread<T> {
    values: Vec<T>,
    by: Interpolation,
}

impl<T: Copy> Spread<T> {
    fn at(&self, face: usize, point: usize, corner: usize) -> Option<T> {
        let index = match self.by {
            Interpolation::Constant => 0,
            Interpolation::Uniform => face,
            Interpolation::Varying | Interpolation::Vertex => point,
            Interpolation::FaceVarying => corner,
        };
        self.values.get(index).copied()
    }
}

/// How a mesh is cut into faces.
struct Topology {
    counts: Vec<usize>,
    /// The point of each corner.
    corners: Vec<usize>,
    points: usize,
}

impl Topology {
    /// The faces, each the index of its first corner and how many it has.
    fn faces(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.counts.iter().scan(0, |first, &count| {
            let face = (*first, count);
            *first += count;
            Some(face)
        })
    }

    /// `values`, unless there are not as many as the mesh needs.
    fn spread<T>(&self, values: Vec<T>, by: Interpolation) -> Option<Spread<T>> {
        let needed = match by {
            Interpolation::Constant => 1,
            Interpolation::Uniform => self.counts.len(),
            Interpolation::Varying | Interpolation::Vertex => self.points,
            Interpolation::FaceVarying => self.corners.len(),
        };
        (values.len() >= needed).then_some(Spread { values, by })
    }
}

/// A corner of a triangle, and what moves it.
type Corner = (Vertex, Skin);

/// A level under construction, in which equal corners are one.
#[derive(Default)]
struct Builder {
    vertices: Vec<Vertex>,
    skins: Vec<Skin>,
    known: HashMap<([u32; 8], Skin), u32>,
    by_material: BTreeMap<u32, Vec<u32>>,
    triangles: usize,
}

impl Builder {
    fn vertex(&mut self, (vertex, skin): Corner) -> u32 {
        let [[px, py, pz], [nx, ny, nz]] = [vertex.position, vertex.normal];
        let key = [px, py, pz, nx, ny, nz, vertex.uv[0], vertex.uv[1]].map(f32::to_bits);
        *self.known.entry((key, skin)).or_insert_with(|| {
            self.vertices.push(vertex);
            self.skins.push(skin);
            self.vertices.len() as u32 - 1
        })
    }

    fn triangle(&mut self, material: u32, corners: [Corner; 3]) -> Outcome<()> {
        let [a, b, c] = corners.map(|corner| self.vertex(corner));
        if a == b || b == c || c == a {
            return Ok(());
        }
        self.triangles += 1;
        if self.triangles > MAX_TRIANGLES {
            return Err(format!("A level has more than {MAX_TRIANGLES} triangles.").into());
        }
        self.by_material
            .entry(material)
            .or_default()
            .extend([a, b, c]);
        Ok(())
    }

    fn finish(self) -> Level {
        let mut level = Level {
            vertices: self.vertices,
            skins: self.skins,
            ..Level::default()
        };
        for (material, indices) in self.by_material {
            level.parts.push(Part {
                material,
                first: level.indices.len() as u32,
                count: indices.len() as u32,
            });
            level.indices.extend(indices);
        }
        level
    }
}

struct Reader {
    stage: usd::Stage,
    time: usd::TimeCode,
    /// From the axes and the unit of the file to the model's.
    to_model: DMat4,
    materials: Materials,
    skeletons: Skeletons,
    warnings: Warnings,
}

/// The value of an attribute, of the kind `T` or one that turns into it.
fn value<T: FromValueCast>(attribute: &usd::Attribute, time: usd::TimeCode) -> Outcome<Option<T>> {
    let raw = attribute.get_at::<vt::Value>(time)?;
    Ok(raw.and_then(|raw| T::cast_from(raw).ok()))
}

impl Reader {
    fn lod_variants(&self) -> Outcome<Vec<LodVariants>> {
        let mut found = Vec::new();
        let mut paths: Vec<sdf::Path> = Vec::new();
        // An instance has no selections of its own below its root.
        self.stage
            .traverse(usd::PrimPredicate::DEFAULT, |path| paths.push(path.clone()))?;
        for path in paths {
            let prim = self.stage.prim(path)?;
            for set in prim.variant_sets().names()? {
                if !set.eq_ignore_ascii_case("lod") {
                    continue;
                }
                let mut names = prim.variant_set(&set).names()?;
                names.sort_by_key(|name| variant_rank(name));
                if !names.is_empty() {
                    found.push(LodVariants {
                        prim: prim.clone(),
                        set,
                        names,
                    });
                }
            }
        }
        Ok(found)
    }

    /// The meshes to draw, with the variants that are selected now.
    fn scene(&mut self) -> Outcome<Scene> {
        let mut scene = Scene::default();
        let root = self.stage.prim(sdf::Path::abs_root())?;
        let mut stack: Vec<(usd::Prim, Option<(usize, usize)>)> = vec![(root, None)];
        while let Some((prim, level)) = stack.pop() {
            let kind = prim.type_name()?;
            match kind.as_ref().map_or("", |kind| kind.as_str()) {
                "SkelRoot" => {
                    self.skeletons
                        .bind(&prim, self.to_model, self.time, &mut self.warnings)?
                }
                "Mesh" => scene.meshes.push(Found {
                    prim: prim.clone(),
                    level,
                }),
                "PointInstancer" => {
                    self.warnings
                        .add("Copies placed by a PointInstancer are left out.");
                    continue;
                }
                shape @ ("Cube" | "Sphere" | "Cylinder" | "Cone" | "Capsule" | "Plane"
                | "BasisCurves" | "NurbsCurves" | "NurbsPatch" | "Points" | "TetMesh"
                | "Volume") => self
                    .warnings
                    .add(format!("A shape that is not a mesh is left out: {shape}.")),
                _ => {}
            }
            let is_root = prim
                .api_schemas()?
                .iter()
                .any(|name| name.as_str() == "LODRootAPI");
            if is_root && scene.thresholds.is_empty() {
                scene.thresholds = self.thresholds(&prim)?;
            }
            let mut children = prim.filtered_children(usd::PrimPredicate::DEFAULT_PROXIES)?;
            if is_root {
                let mut kept = Vec::new();
                for child in children {
                    let kind = child.type_name()?;
                    if !kind.is_some_and(|kind| kind.as_str().ends_with("Heuristic")) {
                        kept.push(child);
                    }
                }
                children = kept;
            }
            // The last on the stack is the first to be visited.
            for (number, child) in children.into_iter().enumerate().rev() {
                let parent = prim.path().as_str();
                let name = child.path().name().unwrap_or_default().to_owned();
                let level = match (level, lod_suffix(&name)) {
                    (Some(level), _) => Some(level),
                    (None, _) if is_root => Some(scene.tag(parent.to_owned(), number)),
                    (None, Some((base, number))) => {
                        Some(scene.tag(format!("{parent}/{base}"), number))
                    }
                    (None, None) => None,
                };
                stack.push((child, level));
            }
        }
        Ok(scene)
    }

    /// The distances at which the levels of an `LODRootAPI` prim change.
    fn thresholds(&self, root: &usd::Prim) -> Outcome<Vec<f32>> {
        for target in root.relationship("lod:heuristics").forwarded_targets()? {
            let heuristic = self.stage.prim(target)?;
            let kind = heuristic.type_name()?;
            if kind.is_some_and(|kind| kind.as_str() == "LODDistanceHeuristic") {
                let thresholds = value(&heuristic.attribute("thresholds"), self.time)?;
                return Ok(thresholds.unwrap_or_default());
            }
        }
        Ok(Vec::new())
    }

    fn level(&mut self, scene: &Scene, index: usize) -> Outcome<Level> {
        let mut builder = Builder::default();
        // The transforms follow the variants that are selected.
        let mut transforms = geom::XformCache::new(self.time);
        for found in &scene.meshes {
            let drawn = found.level.is_none_or(|(group, number)| {
                let numbers = &scene.groups[group].numbers;
                numbers[index.min(numbers.len() - 1)] == number
            });
            if drawn {
                self.mesh(&found.prim, &mut transforms, &mut builder)?;
            }
        }
        if self.materials.count() > MAX_MATERIALS {
            return Err(format!("The file has more than {MAX_MATERIALS} materials.").into());
        }
        Ok(builder.finish())
    }

    /// How the points of the mesh are joined, `None` if it makes no sense.
    fn topology(&self, mesh: &geom::Mesh, points: usize) -> Outcome<Option<Topology>> {
        let counts: Vec<i32> = mesh
            .face_vertex_counts_attr()
            .get_at(self.time)?
            .unwrap_or_default();
        let corners: Vec<i32> = mesh
            .face_vertex_indices_attr()
            .get_at(self.time)?
            .unwrap_or_default();
        let counts: Option<Vec<usize>> = counts.iter().map(|&n| usize::try_from(n).ok()).collect();
        let corners: Option<Vec<usize>> = corners
            .iter()
            .map(|&i| usize::try_from(i).ok().filter(|&i| i < points))
            .collect();
        let (Some(counts), Some(corners)) = (counts, corners) else {
            return Ok(None);
        };
        // Each count is an `i32`, so the sum of a list in memory cannot overflow.
        let sound = counts.iter().sum::<usize>() == corners.len();
        Ok(sound.then_some(Topology {
            counts,
            corners,
            points,
        }))
    }

    fn mesh(
        &mut self,
        prim: &usd::Prim,
        transforms: &mut geom::XformCache,
        out: &mut Builder,
    ) -> Outcome<()> {
        let mesh = geom::Mesh::from_prim_unchecked(prim.clone());
        if mesh.compute_visibility(self.time)? == geom::Visibility::Invisible
            || matches!(
                mesh.compute_purpose()?,
                geom::Purpose::Proxy | geom::Purpose::Guide
            )
        {
            return Ok(());
        }
        let points: Vec<gf::Vec3f> = value(&mesh.points_attr(), self.time)?.unwrap_or_default();
        let Some(topology) = self.topology(&mesh, points.len())? else {
            self.warnings
                .add(format!("The mesh {} is not valid.", prim.path().as_str()));
            return Ok(());
        };
        // A skeleton holds its meshes where they were bound to it, wherever they are.
        let bound = self
            .skeletons
            .hold(prim, points.len(), self.time, &mut self.warnings)?;
        let (transform, skins) = match bound {
            Some((transform, skins)) => (transform, skins),
            None => {
                let world = transforms.local_to_world_transform(prim)?.0;
                (
                    self.to_model * DMat4::from_cols_array(&world),
                    vec![Skin::NONE; points.len()],
                )
            }
        };
        let points: Vec<Vec3> = points
            .iter()
            .map(|p| {
                transform
                    .transform_point3(DVec3::new(p.x.into(), p.y.into(), p.z.into()))
                    .as_vec3()
            })
            .collect();
        if !points.iter().all(|p| p.is_finite()) {
            self.warnings
                .add(format!("The mesh {} is not valid.", prim.path().as_str()));
            return Ok(());
        }
        let left_handed = mesh
            .orientation_attr()
            .get_at::<openusd::tf::Token>(self.time)?
            .is_some_and(|token| token.as_str() == "leftHanded");
        let linear = DMat3::from_mat4(transform);
        let flip = left_handed != (linear.determinant() < 0.0);
        let normals = self.normals(&mesh, &topology, linear)?;
        // USD smooths a subdivision surface, and leaves the others faceted.
        let smooth = mesh
            .subdivision_scheme_attr()
            .get_at::<openusd::tf::Token>(self.time)?
            .is_none_or(|scheme| scheme.as_str() != "none");
        let mut point_normals = vec![Vec3::ZERO; points.len()];
        if normals.is_none() && smooth {
            for (first, count) in topology.faces() {
                let face = &topology.corners[first..first + count];
                let outline: Vec<Vec3> = face.iter().map(|&p| points[p]).collect();
                let normal = area_normal(&outline) * if flip { -1.0 } else { 1.0 };
                for &point in face {
                    point_normals[point] += normal;
                }
            }
        }
        let materials = self.face_materials(&mesh, &topology)?;
        let mut coordinates: HashMap<Option<String>, Option<Spread<[f32; 2]>>> = HashMap::new();
        for (face, (first, count)) in topology.faces().enumerate() {
            let Some(material) = materials[face] else {
                continue;
            };
            let mut corners: Vec<usize> = (first..first + count).collect();
            if flip {
                corners.reverse();
            }
            let outline: Vec<Vec3> = corners
                .iter()
                .map(|&corner| points[topology.corners[corner]])
                .collect();
            let face_normal = area_normal(&outline).normalize_or_zero();
            let name = self.materials.coordinates(material);
            if !coordinates.contains_key(name) {
                let name = name.clone();
                let read = self.coordinates(prim, &topology, name.as_deref())?;
                coordinates.insert(name, read);
            }
            let uvs = coordinates[self.materials.coordinates(material)].as_ref();
            let vertex = |i: usize| {
                let point = topology.corners[corners[i]];
                let given = match &normals {
                    Some(normals) => normals.at(face, point, corners[i]),
                    None if smooth => Some(point_normals[point]),
                    None => None,
                };
                let normal = given
                    .and_then(Vec3::try_normalize)
                    .or(face_normal.try_normalize())
                    .unwrap_or(Vec3::Y);
                let [s, t] = uvs
                    .and_then(|uvs| uvs.at(face, point, corners[i]))
                    .filter(|uv| uv.iter().all(|value| value.is_finite()))
                    .unwrap_or_default();
                let vertex = Vertex {
                    position: outline[i].to_array(),
                    normal: normal.to_array(),
                    // `t` goes up the picture.
                    uv: [s, 1.0 - t],
                };
                (vertex, skins[point])
            };
            for triangle in triangles(&outline) {
                out.triangle(material, triangle.map(vertex))?;
            }
        }
        Ok(())
    }

    /// The normals that the file gives, in the axes of the model.
    fn normals(
        &mut self,
        mesh: &geom::Mesh,
        topology: &Topology,
        linear: DMat3,
    ) -> Outcome<Option<Spread<Vec3>>> {
        // As a primvar they win over the attribute.
        let primvar =
            geom::PrimvarsAPI::from_prim_unchecked(mesh.prim().clone()).primvar("normals")?;
        let (raw, by) = match primvar.flattened::<vt::Value>(self.time) {
            Ok(Some(raw)) => (Some(raw), primvar.interpolation()?),
            _ => (
                mesh.normals_attr().get_at::<vt::Value>(self.time)?,
                mesh.normals_interpolation()?,
            ),
        };
        let values = raw.and_then(|raw| Vec::<gf::Vec3f>::cast_from(raw).ok());
        let Some(values) = values.filter(|values| !values.is_empty()) else {
            return Ok(None);
        };
        // A flat scale has no inverse: the faces then give the normals.
        if linear.determinant() == 0.0 {
            return Ok(None);
        }
        let turn = linear.inverse().transpose();
        let values = values
            .iter()
            .map(|n| (turn * DVec3::new(n.x.into(), n.y.into(), n.z.into())).normalize_or_zero())
            .map(|n| n.as_vec3())
            .collect();
        let spread = topology.spread(values, by);
        if spread.is_none() {
            self.warnings
                .add("Normals that do not match their mesh are computed again.");
        }
        Ok(spread)
    }

    /// The texture coordinates `name` of a mesh, or else the ones it is likely to
    /// be drawn with.
    fn coordinates(
        &mut self,
        prim: &usd::Prim,
        topology: &Topology,
        name: Option<&str>,
    ) -> Outcome<Option<Spread<[f32; 2]>>> {
        let api = geom::PrimvarsAPI::from_prim_unchecked(prim.clone());
        let mut names: Vec<String> = name.into_iter().map(str::to_owned).collect();
        names.extend(["st".to_owned(), "UVMap".to_owned()]);
        for primvar in api.primvars_with_values()? {
            names.push(primvar.primvar_name().to_owned());
        }
        for name in names {
            let primvar = api.primvar(&name)?;
            let pair = |x: f32, y: f32| [x, y];
            let values = match primvar.flattened::<vt::Value>(self.time) {
                Ok(Some(vt::Value::Vec2fVec(v))) => v.iter().map(|v| pair(v.x, v.y)).collect(),
                Ok(Some(vt::Value::Vec2dVec(v))) => {
                    v.iter().map(|v| pair(v.x as f32, v.y as f32)).collect()
                }
                Ok(Some(vt::Value::Vec2hVec(v))) => {
                    v.iter().map(|v| pair(v.x.into(), v.y.into())).collect()
                }
                _ => continue,
            };
            if let Some(spread) = topology.spread(values, primvar.interpolation()?) {
                return Ok(Some(spread));
            }
            self.warnings
                .add("Texture coordinates that do not match their mesh are left out.");
        }
        Ok(None)
    }

    /// The material of each face, `None` for the faces that are holes.
    fn face_materials(
        &mut self,
        mesh: &geom::Mesh,
        topology: &Topology,
    ) -> Outcome<Vec<Option<u32>>> {
        let prim = mesh.prim();
        let two_sided = mesh.double_sided_attr().get_at(self.time)?.unwrap_or(false);
        let binding = MaterialBindingAPI::from_prim_unchecked(prim.clone());
        let mut of_face: Vec<Option<u32>> = vec![None; topology.counts.len()];
        for subset in binding.subsets()? {
            let faces: Vec<i32> = subset.indices_attr().get_at(self.time)?.unwrap_or_default();
            let bound = MaterialBindingAPI::from_prim_unchecked(subset.prim().clone())
                .bound_material("preview", true)?;
            let Some(bound) = bound else { continue };
            let material = self.materials.read(&bound, two_sided, &mut self.warnings)?;
            for face in faces {
                let slot = usize::try_from(face).ok().and_then(|f| of_face.get_mut(f));
                if let Some(slot) = slot {
                    *slot = Some(material);
                }
            }
        }
        if of_face.contains(&None) {
            let rest = match binding.bound_material("preview", true)? {
                Some(bound) => self.materials.read(&bound, two_sided, &mut self.warnings)?,
                None => {
                    let shown = mesh.display_color_attr();
                    let colors: Vec<gf::Vec3f> = value(&shown, self.time)?.unwrap_or_default();
                    let sum: Vec3 = colors.iter().map(|c| Vec3::new(c.x, c.y, c.z)).sum();
                    let color = (!colors.is_empty()).then(|| sum / colors.len() as f32);
                    self.materials.plain(color, two_sided)
                }
            };
            for slot in &mut of_face {
                slot.get_or_insert(rest);
            }
        }
        let holes: Vec<i32> = mesh
            .hole_indices_attr()
            .get_at(self.time)?
            .unwrap_or_default();
        for hole in holes {
            let slot = usize::try_from(hole).ok().and_then(|f| of_face.get_mut(f));
            if let Some(slot) = slot {
                *slot = None;
            }
        }
        Ok(of_face)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::file;

    /// A mirrored square in centimetres with `z` up, in two levels, faces up once
    /// it is in the model, and a saved model reads back the same.
    #[test]
    fn a_file_with_levels_is_imported_and_saved() {
        let level = |number: u32, faces: &str| {
            format!(
                "def Xform \"Slab_LOD{number}\" {{ def Mesh \"Geo\" {{
                    point3f[] points = [(0,0,50), (200,0,50), (200,100,50), (0,100,50)]
                    int[] faceVertexCounts = [{}]
                    int[] faceVertexIndices = [{faces}]
                    float3 xformOp:scale = (-1, 1, 1)
                    uniform token[] xformOpOrder = [\"xformOp:scale\"]
                }} }}\n",
                if number == 0 { "4" } else { "3" },
            )
        };
        let text = format!(
            "#usda 1.0\n(\nmetersPerUnit = 0.01\nupAxis = \"Z\"\n)\ndef Xform \"Root\" {{\n{}{}}}\n",
            level(0, "0, 1, 2, 3"),
            level(1, "0, 1, 2"),
        );
        let base = std::env::temp_dir().join(format!("rustgine-{}", std::process::id()));
        let (source, saved) = (base.with_extension("usda"), base.with_extension("rgmodel"));
        std::fs::write(&source, text).unwrap();
        let (model, alone) = import(&source, ModelId::random(), Vec::new()).unwrap();
        assert!(alone);
        file::save(&model, &saved).unwrap();
        let back = file::load(&saved);
        let _ = std::fs::remove_file(&source);
        let _ = std::fs::remove_file(&saved);
        assert_eq!(back, Ok(model.clone()));
        let triangles: Vec<usize> = model.levels.iter().map(Level::triangles).collect();
        assert_eq!(triangles, [2, 1]);
        assert!(model.min.abs_diff_eq(Vec3::new(-2.0, 0.5, -1.0), 1.0e-5));
        assert!(model.max.abs_diff_eq(Vec3::new(0.0, 0.5, 0.0), 1.0e-5));
        for level in &model.levels {
            for triangle in level.indices.as_chunks::<3>().0 {
                let [a, b, c] = triangle.map(|i| level.vertices[i as usize]);
                let points = [a, b, c].map(|v| Vec3::from(v.position));
                assert!(area_normal(&points).y > 0.0);
                assert!(a.normal[1] > 0.99);
            }
        }
    }

    /// Materials that share a picture whose alpha is mostly opaque: what each one wears of
    /// it says whether it is glass, not the whole picture.
    #[test]
    fn glass_is_told_by_the_texels_that_it_wears() {
        let base = std::env::temp_dir().join(format!("rustgine-glass-{}", std::process::id()));
        let (source, picture) = (base.with_extension("usda"), base.with_extension("png"));
        // Eight texels across, the last one partly transparent.
        let texels: Vec<u8> = (0..64)
            .flat_map(|i| [200, 200, 200, if i % 8 == 7 { 80 } else { 255 }])
            .collect();
        let mut encoder = png::Encoder::new(std::fs::File::create(&picture).unwrap(), 8, 8);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&texels).unwrap();
        writer.finish().unwrap();
        let file = picture.file_name().unwrap().to_str().unwrap();
        let pane = |name: &str, [u0, u1]: [f32; 2]| {
            format!(
                "def Mesh \"{name}\" (prepend apiSchemas = [\"MaterialBindingAPI\"]) {{
                    point3f[] points = [(0,0,0), (1,0,0), (1,1,0), (0,1,0)]
                    int[] faceVertexCounts = [4]
                    int[] faceVertexIndices = [0, 1, 2, 3]
                    texCoord2f[] primvars:st = [({u0},0), ({u1},0), ({u1},1), ({u0},1)] (
                        interpolation = \"vertex\"
                    )
                    rel material:binding = </Root/{name}Material>
                }}
                def Material \"{name}Material\" {{
                    token outputs:surface.connect = </Root/{name}Material/Surface.outputs:surface>
                    def Shader \"Surface\" {{
                        uniform token info:id = \"UsdPreviewSurface\"
                        float inputs:opacity.connect = </Root/{name}Material/Texture.outputs:a>
                        token outputs:surface
                    }}
                    def Shader \"Texture\" {{
                        uniform token info:id = \"UsdUVTexture\"
                        asset inputs:file = @./{file}@
                        float outputs:a
                    }}
                }}\n"
            )
        };
        let text = format!(
            "#usda 1.0\n(\nupAxis = \"Y\"\n)\ndef Xform \"Root\" {{\n{}{}}}\n",
            pane("Body", [0.0, 0.5]),
            pane("Glass", [0.875, 1.0]),
        );
        std::fs::write(&source, text).unwrap();
        let imported = import(&source, ModelId::random(), Vec::new());
        let _ = std::fs::remove_file(&source);
        let _ = std::fs::remove_file(&picture);
        let (model, _) = imported.unwrap();
        let of = |name: &str| {
            let material = model.materials.iter().find(|m| m.name == name).unwrap();
            (material.transparent, material.cutoff)
        };
        assert_eq!(of("GlassMaterial"), (true, 0.0));
        assert_eq!(of("BodyMaterial"), (false, 0.5));
    }
}
