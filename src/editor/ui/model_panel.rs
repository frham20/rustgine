//! The panel of a model of the library: its levels of detail and how far each is drawn,
//! what it is made of, and the materials that it refers to.

use super::{
    file_menu::{choose_path, Dialog},
    form::{Candidate, Panel, Picture, Scale, Ui},
    panels::{
        file_row, heading, label, logarithmic, section, toggle, tooltip, value_column, FileAsked,
    },
    thumbnails,
};
use crate::{
    content,
    ecs::id::{MaterialId, ModelId},
    editor::{
        assets::Asset,
        import_names::{Existing, Question},
        material_library::{Deposit, MaterialLibrary},
        model_library::{Facts, ModelLibrary},
        texture_library::TextureLibrary,
        EditorState,
    },
    models::{
        lods::{self, Auto, Lod, Origin, ATLAS_WIDTHS},
        model::{Distances, MAX_DISTANCE_M, MAX_LEVELS},
        solid::{Collision, Found, Mode, Shape, MARGIN_M, MOST_SHAPES, RADIUS_M, SIDE_M},
        usd,
        voxels::{Grid, Voxels, MOST_A_SIDE},
    },
};
use glam::{Vec2, Vec3};
use windows::Win32::Foundation::HWND;

/// The least distance that can be set, in metres.
const MIN_DISTANCE_M: f32 = 1.0;
/// Where the choices start in the dialog about the names that the library has.
const NAME_COLUMN: f32 = 190.0;

/// The levels of detail of the chosen model, how far each is drawn and what it is made of. Returns the material
/// that is asked to be opened.
pub fn draw(
    ui: &Ui,
    library: &mut ModelLibrary,
    materials: &MaterialLibrary,
    textures: &TextureLibrary,
) -> Option<MaterialId> {
    let mut open = None;
    ui.panel(Panel::Model, || {
        let chosen = library.selected();
        let Some((id, name)) = chosen.and_then(|id| Some((id, library.name(id)?))) else {
            ui.text_dim("No model is open.");
            return;
        };
        ui.text(name);
        ui.space();
        let busy = library.is_busy(id);
        let working = library.working().is_some();
        let source = library.source(id).unwrap_or_default().to_owned();
        let folder = library.folder_written(id);
        // Before the model is read, for a path that leads nowhere to be set right.
        heading(ui, "Model file");
        let file_asked = {
            let _busy = ui.disabled(working);
            file_row(
                ui,
                &format!("model{}", id.bits()),
                &source,
                "",
                "Choose a .usd, .usda, .usdc or .usdz file for the model, or the same one \
                 to read it again. One from outside the content folder is copied beside \
                 the model. The entities that show the model keep it, and its distances \
                 stay.",
            )
        };
        match file_asked {
            Some(FileAsked::Choose) => library.source_asked = true,
            Some(FileAsked::Typed(text)) => library.path_typed = Some((id, 0, text)),
            None => {}
        }
        let facts = match library.facts() {
            Some(Ok(facts)) => facts,
            Some(Err(error)) => {
                ui.text_wrapped(error);
                return;
            }
            None => return,
        };
        let (changed, asked_level) = sections(ui, facts, (id, &folder), busy || working);
        let asked = material_rows(ui, facts, materials, textures, busy);
        // A model with bones is taken to be that of a vehicle.
        let rigged = !facts.bones.is_empty();
        let solid = collision_rows(ui, &facts.found, &facts.collision, rigged, busy || working);
        if let Some(Asked::Open(material)) = asked {
            open = Some(material);
        } else if let Some(Asked::Assign(index, material)) = asked {
            library.assign_asked = Some((index, material));
        }
        if let Some(changed) = changed {
            library.set_distances(changed);
        }
        if let Some(solid) = solid {
            library.set_collision(solid);
        }
        match asked_level {
            Some(AskedLevel::Lods(lods, distances)) => library.lods_asked = Some((lods, distances)),
            Some(AskedLevel::Settings(lods)) => library.edit_lods(lods),
            Some(AskedLevel::File(at)) => library.level_file_asked = Some(at),
            Some(AskedLevel::Typed(at, text)) => library.path_typed = Some((id, at, text)),
            None => {}
        }
        // Once the slider is let go.
        let changed = library.distances_changed || library.collision_changed;
        library.save_asked |= changed && ui.held.get().is_none();
        if library.lods_edited && ui.held.get().is_none() {
            library.save_lods();
        }
    });
    open
}

const MODES: [(Mode, &str); 3] = [
    (Mode::Auto, "Automatic"),
    (Mode::None, "None"),
    (Mode::Manual, "Manual"),
];

/// What the vehicles run into of a copy of the model in the forest. Returns what it is to
/// be, if that was changed.
fn collision_rows(
    ui: &Ui,
    found: &Found,
    current: &Collision,
    rigged: bool,
    busy: bool,
) -> Option<Collision> {
    if !section(ui, "Collision##model_collision", true) {
        return None;
    }
    let _busy = ui.disabled(busy);
    let column = value_column(ui, &["Position", "Foliage"]);
    let mut collision = current.clone();
    let mut mode = MODES
        .iter()
        .position(|&(mode, _)| mode == collision.mode)
        .unwrap_or(0);
    label(ui, column, "Solid");
    if ui.combo("##model_solid", &mut mode, &MODES.map(|(_, name)| name)) {
        collision.mode = MODES[mode.min(MODES.len() - 1)].0;
        // A list set by hand starts from what is found.
        // The relief of a vehicle would say nothing of its body.
        if collision.mode == Mode::Manual && collision.shapes.is_empty() && !rigged {
            collision.shapes = found.shapes();
        }
    }
    tooltip(
        ui,
        "What the vehicles run into of the copies of this model in the forest. Automatic: \
         the trunks and the foliage of a tree, or the shape of a rock, as found in the mesh. \
         Manual: the shapes of the list. On the model of a vehicle, the capsules and boxes of a \
         manual list replace the shapes of its body.",
    );
    if rigged {
        let own = !(collision.mode == Mode::Manual
            && (collision.shapes.iter()).any(|shape| !matches!(shape, Shape::Relief { .. })));
        ui.text_wrapped(if own {
            "Driven or flown, it keeps the shapes of its physics. Add a capsule or a box in \
             Manual to replace them."
        } else {
            "Driven or flown, these shapes replace those of its physics."
        });
    }
    match collision.mode {
        // What is found is that of a copy in the forest, which a vehicle is not.
        Mode::Auto if !rigged => {
            let solids = found.solids(&collision);
            ui.text_wrapped(match (solids.trunks.len(), solids.rocks.len()) {
                (0, 0) => "Nothing is found solid: the vehicles go through it.".into(),
                (0, _) => "Found: the shape of a rock.".into(),
                (1, _) => "Found: a trunk, and foliage that the aircraft meet.".to_owned(),
                (trunks, _) => format!("Found: {trunks} trunks, and foliage."),
            });
        }
        Mode::Auto | Mode::None => {}
        Mode::Manual => {
            shape_rows(ui, column, found, &mut collision.shapes);
            if found.tree.crown.is_some() {
                toggle(
                    ui,
                    column,
                    "Foliage",
                    "##model_foliage",
                    &mut collision.foliage,
                );
                tooltip(
                    ui,
                    "Whether the aircraft meet the foliage found in the mesh.",
                );
            }
        }
    }
    (collision != *current).then_some(collision)
}

/// The shapes set by hand, and the buttons that add one.
fn shape_rows(ui: &Ui, column: f32, found: &Found, shapes: &mut Vec<Shape>) {
    let mut removed = None;
    for (at, shape) in shapes.iter_mut().enumerate() {
        let name = match shape {
            Shape::Capsule { .. } => "capsule",
            Shape::Box { .. } => "box",
            Shape::Relief { .. } => "relief",
        };
        heading(ui, &format!("Shape {}: {name}", at + 1));
        ui.same_line();
        if ui.icon_button(&format!("Remove##model_shape{at}"), Picture::Trash) {
            removed = Some(at);
        }
        tooltip(ui, "Remove this shape.");
        shape_row(ui, column, at, shape);
    }
    if let Some(at) = removed {
        shapes.remove(at);
    }
    ui.space();
    let _full = ui.disabled(shapes.len() >= MOST_SHAPES);
    let mut added = None;
    if ui.wide_button("Add capsule##model_shapes") {
        added = Some(Shape::Capsule {
            at: Vec2::ZERO,
            bottom: 0.0,
            top: 2.0,
            radius: 0.3,
        });
    }
    tooltip(ui, "An upright post, as for a trunk.");
    if ui.wide_button("Add box##model_shapes") {
        added = Some(Shape::Box {
            center: Vec3::new(0.0, 0.5, 0.0),
            size: Vec3::ONE,
            turn_deg: 0.0,
        });
    }
    tooltip(ui, "A box, solid from its top down to the ground.");
    {
        let _open = ui.disabled(found.relief.is_none());
        if ui.wide_button("Add relief##model_shapes") {
            added = Some(Shape::Relief { margin: 0.0 });
        }
    }
    tooltip(ui, "The top of the mesh, as for a rock.");
    shapes.extend(added.filter(|_| shapes.len() < MOST_SHAPES));
}

/// The numbers of the shape at `at`.
fn shape_row(ui: &Ui, column: f32, at: usize, shape: &mut Shape) {
    // `step` is what the number changes by for each unit that the mouse is dragged.
    let dragged = |name: &str, values: &mut [&mut f32], limits: [f32; 2], step, format: &str| {
        label(ui, column, name);
        for (i, value) in values.iter_mut().enumerate() {
            if i > 0 {
                ui.same_line();
            }
            let id = format!("##model_{name}{at}_{i}");
            ui.slider(&id, limits, Scale::Drag(step), format, value);
        }
    };
    let row = |name: &str, values: &mut [&mut f32], limits: [f32; 2], format: &str| {
        dragged(name, values, limits, 0.02, format);
    };
    const PLACES: [f32; 2] = [-100.0, 200.0];
    match shape {
        Shape::Capsule {
            at: place,
            bottom,
            top,
            radius,
        } => {
            row("Radius", &mut [radius], RADIUS_M, "%.2f m");
            row("Bottom", &mut [bottom], PLACES, "%.2f m");
            row("Top", &mut [top], PLACES, "%.2f m");
            row(
                "Position",
                &mut [&mut place.x, &mut place.y],
                PLACES,
                "%.2f",
            );
        }
        Shape::Box {
            center,
            size,
            turn_deg,
        } => {
            let [x, y, z] = [&mut center.x, &mut center.y, &mut center.z];
            row("Center", &mut [x, y, z], PLACES, "%.2f");
            let [x, y, z] = [&mut size.x, &mut size.y, &mut size.z];
            row("Size", &mut [x, y, z], SIDE_M, "%.2f");
            dragged("Turn", &mut [turn_deg], [-180.0, 180.0], 0.5, "%.0f deg");
        }
        Shape::Relief { margin } => {
            row("Margin", &mut [margin], MARGIN_M, "%.2f m");
        }
    }
}

/// What a row of a material was asked for.
enum Asked {
    Open(MaterialId),
    /// The material at this place among those of the model is to be that one.
    Assign(usize, MaterialId),
}

/// The material of the library that each material of the model refers to.
fn material_rows(
    ui: &Ui,
    facts: &Facts,
    library: &MaterialLibrary,
    textures: &TextureLibrary,
    busy: bool,
) -> Option<Asked> {
    if !section(ui, "Materials##model_materials", true) {
        return None;
    }
    let entries = library.entries();
    let candidates: Vec<Candidate> = thumbnails::materials(library, textures).collect();
    let mut asked = None;
    for (index, (name, link)) in facts.materials.iter().enumerate() {
        let found = link.and_then(|id| entries.iter().position(|entry| entry.id == id));
        // What shows while the material is none of the library.
        let current = found.ok_or(match link {
            None => "In the model",
            Some(_) => "Missing material",
        });
        heading(ui, name);
        if let Some(found) = found {
            ui.same_line();
            if ui.icon_button(&format!("Edit##model_material{index}"), Picture::Edit) {
                asked = Some(Asked::Open(entries[found].id));
            }
            tooltip(ui, "Open the material.");
        }
        {
            let _busy = ui.disabled(busy);
            let id = format!("##model_material{index}");
            if let Some(picked) = ui.reference(&id, "Select a material", &candidates, current) {
                asked = Some(Asked::Assign(index, entries[picked].id));
            }
        }
        tooltip(
            ui,
            "The material of the library that this part of the model wears.",
        );
    }
    if facts.materials.iter().any(|(_, link)| link.is_none()) {
        ui.text_wrapped("Choosing the file again puts the materials of the model in the library.");
    }
    asked
}

/// What the levels of detail were asked for.
enum AskedLevel {
    /// The model is to have this list of levels, drawn this far.
    Lods(Vec<Lod>, Distances),
    /// The levels are to be made otherwise, once the slider that says how is let go.
    Settings(Vec<Lod>),
    /// The file of the level at this place is to be chosen.
    File(usize),
    /// The path of the file of the level at this place was typed over with this one.
    Typed(usize, String),
}

/// The groups of the Model window. Returns the distances if a slider or a box changed them
/// or what they say of the shadows, and what was asked of the levels; both are held while
/// `busy`, as an import is about to write them.
fn sections(
    ui: &Ui,
    facts: &Facts,
    model: (ModelId, &str),
    busy: bool,
) -> (Option<Distances>, Option<AskedLevel>) {
    let mut distances = facts.distances;
    let mut asked = None;
    let count = facts.lods.len();
    if section(ui, "Levels of detail##model_levels", true) {
        let _busy = ui.disabled(busy);
        asked = levels(ui, facts, model);
    }
    if section(ui, "Levels of detail distances##model_distances", true) {
        let _busy = ui.disabled(busy);
        let radius = 0.5 * (facts.max - facts.min).length();
        distance_rows(ui, count, &mut distances, Distances::for_radius(radius));
    }
    if section(ui, "Shadows##library_shadows", true) {
        let _busy = ui.disabled(busy);
        let column = value_column(ui, &["Cast shadows"]);
        shadow_rows(ui, column, count, &mut distances);
    }
    let changed = (distances != facts.distances).then_some(distances);
    if section(ui, "Infos##model_infos", true) {
        info_rows(ui, facts);
    }
    if !facts.bones.is_empty() && section(ui, "Bones##model_bones", false) {
        for bone in &facts.bones {
            ui.text_wrapped(bone);
        }
    }
    (changed, asked)
}

/// The size of the model, that of its pictures, and what each level is made of.
fn info_rows(ui: &Ui, facts: &Facts) {
    let column = value_column(ui, &["Pictures"]);
    let row = |name: &str, value: String| {
        label(ui, column, name);
        ui.text_wrapped(value);
    };
    let [width, height, depth] = (facts.max - facts.min).to_array();
    row(
        "Size",
        format!("{width:.2} x {height:.2} x {depth:.2} m (width, height, depth)"),
    );
    let sizes: Vec<String> = facts
        .pictures
        .iter()
        .map(|[width, height]| format!("{width} x {height}"))
        .collect();
    // Those of the materials that are still in the model, and of its billboards.
    if !sizes.is_empty() {
        row("Pictures", sizes.join(", "));
    }
    for (at, (lod, &[vertices, triangles])) in facts.lods.iter().zip(&facts.levels).enumerate() {
        let made_of = match (lod.auto, facts.voxels[at]) {
            (Some(Auto::Billboard), _) => "One quad turned to the camera".into(),
            (Some(Auto::Voxels), count) if count > 0 => {
                format!("{count} voxels in one box")
            }
            _ => format!("{triangles} triangles, {vertices} vertices"),
        };
        row(&format!("LOD {at}"), made_of);
    }
}

/// Each level of detail: how it is made, or the file that it comes from. `model` is the
/// identity of the model and the path of its folder.
fn levels(ui: &Ui, facts: &Facts, (id, folder): (ModelId, &str)) -> Option<AskedLevel> {
    let column = value_column(ui, &["Coverage"]);
    let radius = 0.5 * (facts.max - facts.min).length();
    let mut asked = None;
    let count = facts.lods.len();
    for (at, lod) in facts.lods.iter().enumerate() {
        label(ui, column, &format!("LOD {at}"));
        // The finest level is the one that the others are made from.
        if at == 0 {
            ui.text_dim("The mesh of the model file");
            continue;
        }
        let mut changed = lod.clone();
        made_row(ui, at, &mut changed);
        if ui.icon_button(&format!("Remove##model_lod{at}"), Picture::Trash) {
            let mut lods = facts.lods.clone();
            lods.remove(at);
            let distances = lods::without(facts.distances, count, at);
            asked = Some(AskedLevel::Lods(lods, distances));
        }
        tooltip(
            ui,
            "Remove this level, and the copy of its file if it has one. The level \
             before is drawn in its place.",
        );
        if lod.auto == Some(Auto::Billboard) {
            atlas_row(ui, column, at, &mut changed.atlas);
        }
        if lod.auto == Some(Auto::Voxels) {
            voxel_rows(ui, column, at, &mut changed.voxels, [facts.min, facts.max]);
        }
        if changed != *lod {
            let mut lods = facts.lods.clone();
            lods[at] = changed;
            asked = Some(AskedLevel::Settings(lods));
        }
        // The file of the finest level is that of the model, at the top of the panel.
        if lod.auto.is_none() {
            let (path, hint) = match &lod.origin {
                Origin::File(name) => (format!("{folder}{name}"), String::new()),
                Origin::Path(path) => (path.clone(), String::new()),
                Origin::Level(level) if *level < facts.source_levels => {
                    (String::new(), format!("Level {level} of {}", facts.source))
                }
                Origin::Level(_) | Origin::None => (
                    String::new(),
                    format!("Nothing yet: LOD {} is drawn", at - 1),
                ),
            };
            label(ui, column, "From");
            match file_row(
                ui,
                &format!("lod{at}_{}", id.bits()),
                &path,
                &hint,
                "Choose a .usd, .usda, .usdc or .usdz file for this level, whose finest \
                 mesh is taken. One from outside the content folder is copied beside the \
                 model.",
            ) {
                Some(FileAsked::Choose) => asked = Some(AskedLevel::File(at)),
                Some(FileAsked::Typed(text)) => asked = Some(AskedLevel::Typed(at, text)),
                None => {}
            }
        }
    }
    ui.space();
    let add = {
        let _full = ui.disabled(count >= MAX_LEVELS);
        ui.wide_button("Add LOD##model_lods")
    };
    tooltip(
        ui,
        "One more level after the last, up to eight in all. It starts as a mesh made from \
         LOD 0.",
    );
    if add && count < MAX_LEVELS {
        let mut lods = facts.lods.clone();
        lods.push(Lod::made(Auto::Mesh));
        let distances = lods::with_one_more(facts.distances, count, radius);
        asked = Some(AskedLevel::Lods(lods, distances));
    }
    asked
}

/// Whether a model of `levels` levels casts shadows, and with which of them.
fn shadow_rows(ui: &Ui, column: f32, levels: usize, distances: &mut Distances) {
    toggle(
        ui,
        column,
        "Cast shadows",
        "##model_casts",
        &mut distances.cast_shadows,
    );
    tooltip(
        ui,
        "Whether the model casts shadows at all. Unticked, none of its copies does, whatever \
         their entities ask.",
    );
    let _unused = ui.disabled(!distances.cast_shadows || levels < 2);
    label(ui, column, "LOD bias");
    ui.count(
        "##model_shadow_bias",
        [0, MAX_LEVELS as u32 - 1],
        "%u levels",
        &mut distances.shadow_lod_bias,
    );
    tooltip(
        ui,
        "How many levels of detail coarser than the one that is seen the shadow is drawn \
         with, up to the last one. 0 casts it with the level that is seen; more is cheaper.",
    );
}

/// On the line of the level `at`: whether the program makes it, and as what.
fn made_row(ui: &Ui, at: usize, lod: &mut Lod) {
    const AUTO_HELP: &str = "Whether the program makes this level from LOD 0, or it comes \
                             from a file.";
    let mut auto = lod.auto.is_some();
    ui.checkbox(&format!("##model_auto{at}"), &mut auto);
    tooltip(ui, AUTO_HELP);
    ui.same_line();
    // With nothing else on the line, the name takes its width.
    if auto {
        ui.text("Auto");
    } else {
        ui.text_wrapped("Auto");
    }
    tooltip(ui, AUTO_HELP);
    ui.same_line();
    if auto != lod.auto.is_some() {
        lod.auto = auto.then_some(Auto::Mesh);
        return;
    }
    let Some(kind) = lod.auto else {
        return;
    };
    const KINDS: [Auto; 3] = [Auto::Mesh, Auto::Billboard, Auto::Voxels];
    let mut current = KINDS.iter().position(|&k| k == kind).unwrap_or(0);
    if ui.combo(
        &format!("##model_type{at}"),
        &mut current,
        &["Mesh", "Billboard", "Voxels"],
    ) {
        lod.auto = Some(KINDS[current.min(KINDS.len() - 1)]);
    }
    tooltip(
        ui,
        "Mesh: LOD 0 with fewer triangles, simplified for the distance where this level \
         begins. Billboard: one quad turned to the camera, which wears views of LOD 0. \
         Voxels: LOD 0 cut into the cells of a grid, each of its own colour, and drawn as \
         one box.",
    );
    ui.same_line();
}

/// The size of the atlas of the billboard that is the level `at`.
fn atlas_row(ui: &Ui, column: f32, at: usize, atlas: &mut u32) {
    let names = ATLAS_WIDTHS.map(|width| format!("{width} x {}", width / 2));
    let mut current = ATLAS_WIDTHS
        .iter()
        .position(|&width| width == *atlas)
        .unwrap_or(0);
    label(ui, column, "Atlas");
    if ui.combo(&format!("##model_atlas{at}"), &mut current, &names) {
        *atlas = ATLAS_WIDTHS[current.min(ATLAS_WIDTHS.len() - 1)];
    }
    tooltip(
        ui,
        "The size of the two pictures that hold the views, 16 sides of the model by 4 \
         heights. In video memory they take about 1.4 MB, 5.6 MB, 22 MB or 89 MB.",
    );
}

/// How the voxels of the level `at` of a model in the box `bounds` are cut.
fn voxel_rows(ui: &Ui, column: f32, at: usize, voxels: &mut Voxels, [min, max]: [Vec3; 2]) {
    let mut cubes = matches!(voxels.grid, Grid::Cubes(_));
    toggle(
        ui,
        column,
        "Cubic",
        &format!("##model_cubes{at}"),
        &mut cubes,
    );
    tooltip(
        ui,
        "Cubes of one size, or else a count across, up and along, whatever the shape of the \
         voxels that it gives.",
    );
    ui.same_line();
    let counts = voxels.grid.layout(min, max).counts;
    if cubes != matches!(voxels.grid, Grid::Cubes(_)) {
        // The other way of saying it starts from the grid that there is.
        let longest = counts.into_iter().max().unwrap_or(1).max(2);
        voxels.grid = if cubes {
            Grid::Cubes(longest)
        } else {
            Grid::Counts(counts)
        };
    }
    match &mut voxels.grid {
        Grid::Cubes(most) => {
            ui.count(
                &format!("##model_voxels{at}"),
                [2, MOST_A_SIDE],
                "%u voxels",
                most,
            );
            tooltip(
                ui,
                "How many voxels there are along the longest side of the model. The other \
                 sides get as many cubes of that size as they need.",
            );
            let [width, height, depth] = voxels.grid.layout(min, max).counts;
            ui.same_line();
            ui.text_dim(format!("{width} x {height} x {depth}"));
            tooltip(ui, "The grid: voxels across, up and along the model.");
        }
        Grid::Counts(counts) => {
            let sides = ["across", "up", "along"];
            for (axis, (side, count)) in sides.into_iter().zip(counts).enumerate() {
                if axis > 0 {
                    ui.same_line();
                }
                ui.count(
                    &format!("##model_voxel_{side}{at}"),
                    [1, MOST_A_SIDE],
                    "%u",
                    count,
                );
                tooltip(ui, &format!("Voxels {side} the model."));
            }
        }
    }
    label(ui, column, "Coverage");
    ui.count(
        &format!("##model_coverage{at}"),
        [0, 100],
        "%u %%",
        &mut voxels.coverage,
    );
    tooltip(
        ui,
        "How much of the face of a voxel the surface in it must cover for the voxel to be \
         there. Low keeps thin parts and makes the model fatter, high removes them.",
    );
    let mut current = usize::from(voxels.smooth);
    label(ui, column, "Lighting");
    if ui.combo(
        &format!("##model_lighting{at}"),
        &mut current,
        &["Voxel faces", "Model surface"],
    ) {
        voxels.smooth = current == 1;
    }
    tooltip(
        ui,
        "Voxel faces: lit as the boxes that they are. Model surface: lit as LOD 0, which \
         changes less where this level takes over.",
    );
}

/// Where each of the `count` levels ends, and whether the model is hidden past the last.
fn distance_rows(ui: &Ui, count: usize, distances: &mut Distances, defaults: Distances) {
    let column = value_column(ui, &["LOD 0"]);
    let slider = |id: &str, value: &mut f32| {
        logarithmic(ui, id, MIN_DISTANCE_M, MAX_DISTANCE_M, "%.0f m", value);
    };
    let ends = distances.ends_m.iter_mut().take(count.saturating_sub(1));
    for (at, end) in ends.enumerate() {
        label(ui, column, &format!("LOD {at}"));
        slider(&format!("##model_end{at}"), end);
        tooltip(
            ui,
            "The distance from the camera at which this level gives way to the next one, \
             whatever the scale of the entity.",
        );
    }
    const HIDE_HELP: &str = "Whether the model stops being drawn past a distance. Its shadow \
                             goes with it.";
    label(ui, column, &format!("LOD {}", count.saturating_sub(1)));
    let mut hides = distances.hide_m.is_some();
    ui.checkbox("##model_hides", &mut hides);
    tooltip(ui, HIDE_HELP);
    ui.same_line();
    ui.text("Hide when far");
    tooltip(ui, HIDE_HELP);
    distances.hide_m = hides
        .then(|| distances.hide_m.or(defaults.hide_m))
        .flatten();
    if let Some(hide) = &mut distances.hide_m {
        ui.same_line();
        slider("##model_hide", hide);
        tooltip(
            ui,
            "The distance from the camera past which nothing is drawn.",
        );
    }
    if ui.wide_button("Default distances##model_default_distances") {
        *distances = Distances {
            cast_shadows: distances.cast_shadows,
            shadow_lod_bias: distances.shadow_lod_bias,
            ..defaults.fitted(count)
        };
    }
    tooltip(ui, "The distances that suit a model of this size.");
}

/// What the user chose in the dialog about the names that the library has.
pub enum Answer {
    Import,
    Cancel,
}

/// Asks, for each name that an import and the library both have, whether the asset of
/// the library is used or a new one is added. Returns what closes the dialog.
pub fn names_dialog(ui: &Ui, question: &mut Question) -> Option<Answer> {
    ui.dialog("Names already in the library", || {
        let use_all = ui.button("All existing");
        ui.same_line();
        let add_all = ui.button("All new");
        if use_all || add_all {
            question.choose_all(use_all);
        }
        let mut group = None;
        for at in 0..question.conflicts.len() {
            let conflict = &question.conflicts[at];
            let needed = conflict.is_needed(&question.conflicts);
            let title = match conflict.existing {
                Existing::Material(_) => "Materials",
                Existing::Texture(_) => "Textures",
            };
            if group.replace(title) != Some(title) {
                ui.separator(title);
            }
            let help = match (needed, conflict.same) {
                (false, _) => "Not imported: its material is the one of the library.",
                (true, true) => "The library holds the same under this name.",
                (true, false) => "The library holds something else under this name.",
            };
            let choices = ["Existing".into(), format!("New: {}", conflict.new_name)];
            let mut current = usize::from(!conflict.reuse);
            label(ui, NAME_COLUMN, &conflict.name);
            let _unused = ui.disabled(!needed);
            if ui.combo(&format!("##name_conflict{at}"), &mut current, &choices) {
                question.choose(at, current == 0);
            }
            tooltip(ui, help);
        }
        ui.separator("");
        let import = ui.button("Import");
        ui.same_line();
        if ui.button("Cancel") || ui.dismissed() {
            Some(Answer::Cancel)
        } else {
            import.then_some(Answer::Import)
        }
    })
}

/// Takes in the import that has ended, if one has: the model that it made is chosen,
/// and put in the folder that was asked for.
pub fn take_in_import(state: &mut EditorState) -> Option<Result<(), String>> {
    let mut result = state.models.finish_import()?;
    // The import may have added some, even if it failed.
    state.textures.scan();
    state.materials.scan();
    let folder = state.import_into.take();
    if let (true, Some(id), Some(_)) = (result.is_ok(), state.models.selected(), folder) {
        result = state.place_asset(&Asset::Model(id), folder);
    }
    Some(result)
}

/// Takes in the import that has ended, and saves and starts what was asked for. Call
/// it between frames, as the file dialog runs a message loop of its own.
pub fn perform(hwnd: HWND, state: &mut EditorState) -> Result<(), String> {
    let mut result = take_in_import(state).unwrap_or(Ok(()));
    let models = &mut state.models;
    let materials = &mut state.materials;
    // An import of the interface asks about the names that the library has already.
    let deposit = |textures: &TextureLibrary| materials.deposit(textures).map(Deposit::asking);
    if std::mem::take(&mut models.save_asked) {
        // The distances last, as they can have the model made again.
        if models.collision_changed {
            result = result.and(models.save_collision());
        }
        if models.distances_changed {
            result = result.and(models.save_distances());
        }
    }
    if let Some((lods, distances)) = models.lods_asked.take() {
        result = result.and(models.set_lods(lods, distances));
    }
    if let Some((index, material)) = models.assign_asked.take() {
        result = result.and(models.assign(index, material, materials));
    }
    let kind = ("USD model", usd::EXTENSIONS.as_slice());
    if std::mem::take(&mut models.source_asked) {
        let current = models
            .selected()
            .and_then(|id| content::file_of(models.source(id)?));
        let chosen = choose_path(hwnd, Dialog::Choose, current.as_deref(), kind);
        result = result.and(chosen.and_then(|path| match path {
            Some(path) => models.set_source(&path, deposit(&state.textures)?),
            None => Ok(()),
        }));
    }
    if let Some(at) = models.level_file_asked.take() {
        // The folder of the model, for a level that has no file yet.
        let current = models.selected().and_then(|id| models.path(id));
        let chosen = choose_path(hwnd, Dialog::Choose, current.as_deref(), kind);
        result = result.and(chosen.and_then(|path| match path {
            Some(path) => models.import_level(at, &path, deposit(&state.textures)?),
            None => Ok(()),
        }));
    }
    let typed = models.path_typed.take();
    // Not for another model that was chosen meanwhile.
    if let Some((_, at, text)) = typed.filter(|(id, ..)| models.selected() == Some(*id)) {
        let typed_deposit = deposit(&state.textures);
        result = result.and(typed_deposit.and_then(|deposit| {
            match at {
                // A model is not without its file.
                0 if text.trim().is_empty() => Ok(()),
                0 => models
                    .typed(&text)
                    .and_then(|file| models.set_source(&file, deposit)),
                _ => models.set_level_path(at, &text, deposit),
            }
        }));
    }
    if std::mem::take(&mut models.import_asked) {
        let chosen = choose_path(hwnd, Dialog::Open, None, kind);
        let started = chosen.and_then(|path| match path {
            Some(path) => models.import(&path, deposit(&state.textures)?),
            None => {
                state.import_into = None;
                Ok(())
            }
        });
        if started.is_err() {
            state.import_into = None;
        }
        result = result.and(started);
    }
    result
}
