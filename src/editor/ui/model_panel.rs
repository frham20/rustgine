//! The panel of a model of the library: its levels of detail and how far each is drawn,
//! what it is made of, and the materials that it refers to.

use super::{
    file_menu::{choose_path, Dialog},
    form::{Panel, Ui},
    panels::{label, logarithmic, section, toggle, tooltip, value_column},
};
use crate::{
    ecs::id::MaterialId,
    editor::{
        assets::Asset,
        material_library::MaterialLibrary,
        model_library::{Facts, ModelLibrary},
        EditorState,
    },
    models::{
        lods::{self, Auto, Lod, Origin, ATLAS_WIDTHS},
        model::{Distances, MAX_DISTANCE_M, MAX_LEVELS},
        usd,
        voxels::{Grid, Voxels, COLOURS, MOST_A_SIDE},
    },
};
use glam::Vec3;
use windows::Win32::Foundation::HWND;

/// The least distance that can be set, in metres.
const MIN_DISTANCE_M: f32 = 1.0;

/// The levels of detail of the chosen model, how far each is drawn and what it is made of. Returns the material
/// that is asked to be opened.
pub fn draw(
    ui: &Ui,
    library: &mut ModelLibrary,
    materials: &MaterialLibrary,
) -> Option<MaterialId> {
    let mut open = None;
    ui.panel(Panel::Model, || {
        let chosen = library.selected();
        let Some(name) = chosen.and_then(|id| library.name(id)) else {
            ui.text_dim("No model is open.");
            return;
        };
        ui.text(name);
        ui.space();
        let busy = chosen.is_some_and(|id| library.is_busy(id));
        let working = library.working().is_some();
        if busy {
            ui.text_dim("The model is being changed...");
        }
        let facts = match library.facts() {
            Some(Ok(facts)) => facts,
            Some(Err(error)) => {
                ui.text_wrapped(error);
                return;
            }
            None => return,
        };
        let (changed, asked_level) = sections(ui, facts, busy || working);
        let asked = material_rows(ui, facts, materials, busy);
        if let Some(Asked::Open(material)) = asked {
            open = Some(material);
        } else if let Some(Asked::Assign(index, material)) = asked {
            library.assign_asked = Some((index, material));
        }
        if let Some(changed) = changed {
            library.set_distances(changed);
        }
        match asked_level {
            Some(AskedLevel::Lods(lods, distances)) => library.lods_asked = Some((lods, distances)),
            Some(AskedLevel::Settings(lods)) => library.edit_lods(lods),
            Some(AskedLevel::File(at)) => library.level_file_asked = Some(at),
            None => {}
        }
        // Once the slider is let go.
        library.save_asked |= library.distances_changed && ui.held.get().is_none();
        if library.lods_edited && ui.held.get().is_none() {
            library.save_lods();
        }
        ui.space();
        let again = {
            let _busy = ui.disabled(working);
            ui.wide_button("Import again")
        };
        tooltip(
            ui,
            "Reads the USD file again. The entities that show the model keep it, and its \
                 distances stay.",
        );
        if again {
            library.again_asked = true;
        }
    });
    open
}

/// What a row of a material was asked for.
enum Asked {
    Open(MaterialId),
    /// The material at this place among those of the model is to be that one.
    Assign(usize, MaterialId),
}

/// The material of the library that each material of the model refers to.
fn material_rows(ui: &Ui, facts: &Facts, library: &MaterialLibrary, busy: bool) -> Option<Asked> {
    /// A longer name is cut off, so that the choices keep their room.
    const WIDEST_COLUMN: f32 = 150.0;
    if !section(ui, "Materials##model_materials", true) {
        return None;
    }
    let names: Vec<&str> = facts.materials.iter().map(|(name, _)| &**name).collect();
    let column = value_column(ui, &names).min(WIDEST_COLUMN);
    let entries = library.entries();
    let mut asked = None;
    for (index, (name, link)) in facts.materials.iter().enumerate() {
        let found = link.and_then(|id| entries.iter().position(|entry| entry.id == id));
        // What the list says while the material is none of the library.
        let other = match (link, found) {
            (None, _) => Some("In the model"),
            (Some(_), None) => Some("Missing material"),
            (Some(_), Some(_)) => None,
        };
        let first = usize::from(other.is_some());
        let choices: Vec<&str> = other
            .into_iter()
            .chain(entries.iter().map(|entry| &*entry.name))
            .collect();
        let mut current = found.unwrap_or(0);
        label(ui, column, name);
        {
            let _busy = ui.disabled(busy);
            if ui.combo(&format!("##model_material{index}"), &mut current, &choices)
                && current >= first
            {
                asked = Some(Asked::Assign(index, entries[current - first].id));
            }
        }
        tooltip(
            ui,
            "The material of the library that this part of the model wears.",
        );
        if let Some(found) = found {
            label(ui, column, "");
            if ui.button(&format!("Edit##model_material{index}")) {
                asked = Some(Asked::Open(entries[found].id));
            }
            tooltip(ui, "Opens the material.");
        }
    }
    if facts.materials.iter().any(|(_, link)| link.is_none()) {
        ui.text_wrapped("Import again puts the materials of the model in the library.");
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
}

/// The groups of the Model window. Returns the distances if a slider changed them, and
/// what was asked of the levels; both are held while `busy`, as an import is about to
/// write them.
fn sections(ui: &Ui, facts: &Facts, busy: bool) -> (Option<Distances>, Option<AskedLevel>) {
    let column = value_column(ui, &["Auto-generated"]);
    let row = |name: &str, value: String| {
        label(ui, column, name);
        ui.text_wrapped(value);
    };
    let mut changed = None;
    let mut asked = None;
    if section(ui, "Levels of detail##model_levels", true) {
        let _busy = ui.disabled(busy);
        (changed, asked) = levels(ui, column, facts);
    }
    if section(ui, "Facts##model_facts", true) {
        let [width, height, depth] = (facts.max - facts.min).to_array();
        row("Source", facts.source.clone());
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
    }
    if !facts.bones.is_empty() && section(ui, "Bones##model_bones", false) {
        for bone in &facts.bones {
            ui.text_wrapped(bone);
        }
    }
    if !facts.warnings.is_empty() && section(ui, "Remarks of the import##model_remarks", true) {
        for warning in &facts.warnings {
            ui.text_wrapped(warning);
        }
    }
    (changed, asked)
}

/// Each level of detail: its mesh, what it is made of and where it ends.
fn levels(ui: &Ui, column: f32, facts: &Facts) -> (Option<Distances>, Option<AskedLevel>) {
    let radius = 0.5 * (facts.max - facts.min).length();
    let defaults = Distances::for_radius(radius);
    let mut distances = facts.distances;
    let mut asked = None;
    let count = facts.lods.len();
    for (at, (lod, &[vertices, triangles])) in facts.lods.iter().zip(&facts.levels).enumerate() {
        ui.separator(&format!("LOD {at}"));
        label(ui, column, "Mesh");
        ui.text_wrapped(match (lod.auto, facts.voxels[at]) {
            (Some(Auto::Billboard), _) => "One quad turned to the camera".into(),
            (Some(Auto::Voxels), count) if count > 0 => {
                format!("{count} voxels, {triangles} triangles")
            }
            _ => format!("{triangles} triangles, {vertices} vertices"),
        });
        // The finest level is the one that the others are made from.
        if at > 0 {
            if let Some(changed) = made_rows(ui, column, at, lod, [facts.min, facts.max]) {
                let mut lods = facts.lods.clone();
                lods[at] = changed;
                asked = Some(AskedLevel::Settings(lods));
            }
        }
        if lod.auto.is_none() {
            label(ui, column, "From");
            ui.text_wrapped(match &lod.origin {
                Origin::File(name) => name.clone(),
                Origin::Level(0) => facts.source.clone(),
                Origin::Level(level) if *level < facts.source_levels => {
                    format!("Level {level} of {}", facts.source)
                }
                Origin::Level(_) | Origin::None => {
                    format!("Nothing yet: LOD {} is drawn", at - 1)
                }
            });
            label(ui, column, "");
            if ui.button(&format!("Import...##model_lod{at}")) {
                asked = Some(AskedLevel::File(at));
            }
            tooltip(
                ui,
                if at == 0 {
                    "Reads another .usd, .usda, .usdc or .usdz file in place of that of the \
                     model."
                } else {
                    "Chooses a .usd, .usda, .usdc or .usdz file for this level, whose finest \
                     mesh is taken. A copy is kept beside the model."
                },
            );
        }
        distance_rows(ui, column, at, count, &mut distances, defaults);
        if at > 0 {
            label(ui, column, "");
            if ui.button(&format!("Remove##model_lod{at}")) {
                let mut lods = facts.lods.clone();
                lods.remove(at);
                let distances = lods::without(facts.distances, count, at);
                asked = Some(AskedLevel::Lods(lods, distances));
            }
            tooltip(
                ui,
                "Removes this level, and the copy of its file if it has one. The level \
                 before is drawn in its place.",
            );
        }
    }
    ui.space();
    let add = {
        let _full = ui.disabled(count >= MAX_LEVELS);
        ui.wide_button("Add LOD##model_lods")
    };
    tooltip(
        ui,
        "One more level after the last, up to four in all. It starts as a mesh made from \
         LOD 0.",
    );
    if add && count < MAX_LEVELS {
        let mut lods = facts.lods.clone();
        lods.push(Lod::made(Auto::Mesh));
        let distances = lods::with_one_more(facts.distances, count, radius);
        asked = Some(AskedLevel::Lods(lods, distances));
    }
    if ui.wide_button("Default distances##model_distances") {
        distances = defaults.fitted(count);
    }
    tooltip(ui, "The distances that suit a model of this size.");
    let changed = (distances != facts.distances).then_some(distances);
    (changed, asked)
}

/// Whether the level `at` is made by the program, and as what. Returns the level as it is
/// asked to be, if that changed.
fn made_rows(ui: &Ui, column: f32, at: usize, lod: &Lod, bounds: [Vec3; 2]) -> Option<Lod> {
    let mut asked = lod.clone();
    let mut auto = lod.auto.is_some();
    toggle(
        ui,
        column,
        "Auto-generated",
        &format!("##model_auto{at}"),
        &mut auto,
    );
    tooltip(
        ui,
        "Whether the program makes this level from LOD 0, or it comes from a file.",
    );
    if auto != lod.auto.is_some() {
        asked.auto = auto.then_some(Auto::Mesh);
    }
    if let Some(kind) = lod.auto {
        const KINDS: [Auto; 3] = [Auto::Mesh, Auto::Billboard, Auto::Voxels];
        let mut current = KINDS.iter().position(|&k| k == kind).unwrap_or(0);
        label(ui, column, "Type");
        if ui.combo(
            &format!("##model_type{at}"),
            &mut current,
            &["Mesh", "Billboard", "Voxels"],
        ) {
            asked.auto = Some(KINDS[current.min(KINDS.len() - 1)]);
        }
        tooltip(
            ui,
            "Mesh: LOD 0 with fewer triangles, simplified for the distance where this level \
             begins. Billboard: one quad turned to the camera, which wears views of LOD 0. \
             Voxels: LOD 0 cut into the boxes of a grid, each of one colour.",
        );
    }
    if lod.auto == Some(Auto::Voxels) {
        voxel_rows(ui, column, at, &mut asked.voxels, bounds);
    }
    if lod.auto == Some(Auto::Billboard) {
        let names = ATLAS_WIDTHS.map(|width| format!("{width} x {}", width / 2));
        let mut current = ATLAS_WIDTHS
            .iter()
            .position(|&width| width == lod.atlas)
            .unwrap_or(0);
        label(ui, column, "Atlas");
        if ui.combo(&format!("##model_atlas{at}"), &mut current, &names) {
            asked.atlas = ATLAS_WIDTHS[current.min(ATLAS_WIDTHS.len() - 1)];
        }
        tooltip(
            ui,
            "The size of the two pictures that hold the views, 16 sides of the model by 4 \
             heights. In video memory they take about 1.4 MB, 5.6 MB, 22 MB or 89 MB.",
        );
    }
    (asked != *lod).then_some(asked)
}

/// How the voxels of the level `at` of a model in the box `bounds` are cut.
fn voxel_rows(ui: &Ui, column: f32, at: usize, voxels: &mut Voxels, [min, max]: [Vec3; 2]) {
    let mut cubes = matches!(voxels.grid, Grid::Cubes(_));
    toggle(
        ui,
        column,
        "Cubic voxels",
        &format!("##model_cubes{at}"),
        &mut cubes,
    );
    tooltip(
        ui,
        "Cubes of one size, or else a count across, up and along, whatever the shape of the \
         voxels that it gives.",
    );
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
            label(ui, column, "Longest side");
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
            label(ui, column, "Grid");
            ui.text(format!("{width} x {height} x {depth}"));
        }
        Grid::Counts(counts) => {
            for (name, count) in ["Width", "Height", "Depth"].into_iter().zip(counts) {
                label(ui, column, name);
                ui.count(
                    &format!("##model_voxel_{name}{at}"),
                    [1, MOST_A_SIDE],
                    "%u voxels",
                    count,
                );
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
    let names = COLOURS.map(|count| match count {
        0 => "Each its own".to_owned(),
        count => count.to_string(),
    });
    let mut current = COLOURS
        .iter()
        .position(|&count| count == voxels.colours)
        .unwrap_or(0);
    label(ui, column, "Colours");
    if ui.combo(&format!("##model_colours{at}"), &mut current, &names) {
        voxels.colours = COLOURS[current.min(COLOURS.len() - 1)];
    }
    tooltip(
        ui,
        "How many colours the voxels have between them, at most. With fewer, more faces of \
         one colour are joined and the mesh is lighter.",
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
         changes less where this level takes over, with more triangles.",
    );
}

/// Where the level `at`, of `count`, ends.
fn distance_rows(
    ui: &Ui,
    column: f32,
    at: usize,
    count: usize,
    distances: &mut Distances,
    defaults: Distances,
) {
    let slider = |id: &str, value: &mut f32| {
        logarithmic(ui, id, MIN_DISTANCE_M, MAX_DISTANCE_M, "%.0f m", value);
    };
    if at + 1 < count {
        label(ui, column, "Until");
        slider(&format!("##model_end{at}"), &mut distances.ends_m[at]);
        tooltip(
            ui,
            "The distance from the camera at which this level gives way to the next one, \
             whatever the scale of the entity.",
        );
        return;
    }
    let mut hides = distances.hide_m.is_some();
    toggle(ui, column, "Hide when far", "##model_hides", &mut hides);
    tooltip(
        ui,
        "Whether the model stops being drawn past a distance. Its shadow goes with it.",
    );
    distances.hide_m = hides
        .then(|| distances.hide_m.or(defaults.hide_m))
        .flatten();
    if let Some(hide) = &mut distances.hide_m {
        label(ui, column, "Until");
        slider("##model_hide", hide);
        tooltip(
            ui,
            "The distance from the camera past which nothing is drawn.",
        );
    }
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
    if std::mem::take(&mut models.save_asked) {
        result = result.and(models.save_distances());
    }
    if let Some((lods, distances)) = models.lods_asked.take() {
        result = result.and(models.set_lods(lods, distances));
    }
    if let Some((index, material)) = models.assign_asked.take() {
        result = result.and(models.assign(index, material, materials));
    }
    if std::mem::take(&mut models.again_asked) {
        let deposit = materials.deposit(&state.textures);
        result = result.and(deposit.and_then(|deposit| models.import_again(deposit)));
    }
    let kind = ("USD model", usd::EXTENSIONS.as_slice());
    if let Some(at) = models.level_file_asked.take() {
        let chosen = choose_path(hwnd, Dialog::Open, None, kind);
        result = result.and(chosen.and_then(|path| match path {
            Some(path) => {
                let deposit = materials.deposit(&state.textures)?;
                if at == 0 {
                    models.replace_source(&path, deposit)
                } else {
                    models.import_level(at, &path, deposit)
                }
            }
            None => Ok(()),
        }));
    }
    if std::mem::take(&mut models.import_asked) {
        let chosen = choose_path(hwnd, Dialog::Open, None, kind);
        let started = chosen.and_then(|path| match path {
            Some(path) => models.import(&path, materials.deposit(&state.textures)?),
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
