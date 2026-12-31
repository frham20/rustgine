//! The panel of a material of the library: its textures and its numbers. A change
//! shows at once and is written to its file as it is made.

use super::{
    file_menu::{choose_path, Dialog},
    form::{Candidate, Panel, Picture, Thumbnail, Ui},
    panels::{heading, label, logarithmic, section, slider, toggle, tooltip, value_column},
    thumbnails,
};
use crate::{
    ecs::id::TextureId,
    editor::{material_library::MaterialLibrary, texture_library::TextureLibrary, EditorState},
    materials::{Params, Pbr, Slot, MAX_NORMAL_STRENGTH, PICTURE_EXTENSIONS, SLOTS, TILING_RANGE},
    textures::Kind,
};
use windows::Win32::Foundation::HWND;

const CHANNELS: [&str; 4] = ["Red", "Green", "Blue", "Alpha"];
/// The gamma that the colour of the picker is shown with.
const GAMMA: f32 = 2.2;

/// What the controls of the textures were asked for.
enum Asked {
    Choose(Slot),
    Set(Slot, Option<TextureId>),
    Channel(Slot, u8),
    Open(TextureId),
}

/// Returns the texture to open, if it was asked for.
pub fn draw(
    ui: &Ui,
    library: &mut MaterialLibrary,
    textures: &TextureLibrary,
    failed: &mut Option<String>,
) -> Option<TextureId> {
    let mut open = None;
    ui.panel(Panel::Material, || {
        let chosen = library.selected();
        let Some(name) = chosen.and_then(|id| library.name(id)).map(str::to_owned) else {
            ui.text_dim("No material is open.");
            return;
        };
        ui.text(name);
        ui.space();
        let material = match library.material() {
            Some(Ok(material)) => material,
            Some(Err(error)) => {
                ui.text_wrapped(error);
                return;
            }
            None => return,
        };
        let column = value_column(ui, &["Cut out under"]);
        label(ui, column, "Type");
        ui.text("PBR");
        let asked = slots(ui, column, material, textures);
        let params = numbers(ui, column, material);
        match asked {
            Some(Asked::Choose(slot)) => library.picture_asked = Some(slot),
            Some(Asked::Set(slot, texture)) => *failed = library.set_texture(slot, texture).err(),
            Some(Asked::Channel(slot, channel)) => library.set_channel(slot, channel),
            Some(Asked::Open(texture)) => open = Some(texture),
            None => {}
        }
        if let Some(params) = params {
            library.set_params(params);
        }
        // Once the slider is let go.
        library.save_asked |= library.changed && ui.held.get().is_none();
    });
    open
}

/// The textures of the material. Returns what was asked for.
fn slots(ui: &Ui, column: f32, material: &Pbr, textures: &TextureLibrary) -> Option<Asked> {
    let mut asked = None;
    if !section(ui, "Textures##material_textures", true) {
        return asked;
    }
    let entries = textures.entries();
    let none = Candidate::thumbnailed("None", Thumbnail::Empty);
    let candidates: Vec<Candidate> = std::iter::once(none)
        .chain(thumbnails::textures(textures))
        .collect();
    for slot in SLOTS {
        let name = slot.name();
        let map = material.map(slot);
        let known = map.and_then(|map| entries.iter().position(|e| e.id == map.texture));
        heading(ui, name);
        ui.same_line();
        if ui.icon_button(&format!("Import##{name}"), Picture::Import) {
            asked = Some(Asked::Choose(slot));
        }
        tooltip(
            ui,
            "Import a PNG or JPEG picture, which becomes a texture of the library and \
             goes here.",
        );
        ui.same_line();
        {
            let _none = ui.disabled(known.is_none());
            if ui.icon_button(&format!("Open##{name}"), Picture::Open) {
                asked = map.map(|map| Asked::Open(map.texture));
            }
        }
        tooltip(
            ui,
            "Open the texture: its type, compression and mip levels.",
        );
        ui.same_line();
        {
            let _none = ui.disabled(map.is_none());
            if ui.icon_button(&format!("Remove##{name}"), Picture::Clear) {
                asked = Some(Asked::Set(slot, None));
            }
        }
        tooltip(ui, "Take the texture out of this slot.");
        // One that the library no longer has is named as such.
        let current = match map {
            None => Ok(0),
            Some(_) => known.map(|at| at + 1).ok_or("Missing texture"),
        };
        let id = format!("##{name}_texture");
        let picked = ui.reference(&id, "Select a texture", &candidates, current);
        if let Some(picked) = picked.filter(|&picked| Ok(picked) != current) {
            let texture = picked.checked_sub(1).and_then(|at| entries.get(at));
            asked = Some(Asked::Set(slot, texture.map(|entry| entry.id)));
        }
        tooltip(ui, "The texture of the library that the material wears.");
        let kind = known.map(|at| entries[at].kind);
        if let (true, Some(map)) = (slot.is_single() && kind != Some(Kind::Grayscale), map) {
            label(ui, column, "Channel");
            let mut channel = usize::from(map.channel);
            if ui.combo(&format!("##{name}_channel"), &mut channel, &CHANNELS) {
                asked = Some(Asked::Channel(slot, channel as u8));
            }
            tooltip(
                ui,
                "The channel of the texture that is read, for one that packs several \
                 values.",
            );
        }
    }
    asked
}

/// The numbers of the material. Returns them if they were changed.
fn numbers(ui: &Ui, column: f32, material: &Pbr) -> Option<Params> {
    if !section(ui, "Parameters##material_parameters", true) {
        return None;
    }
    let mut params = material.params;
    label(ui, column, "Color");
    let mut shown = params.color.map(|value| value.powf(1.0 / GAMMA));
    if ui.color("##material_color", &mut shown) {
        params.color = shown.map(|value| value.powf(GAMMA));
    }
    tooltip(ui, "Multiplies the base color texture, if there is one.");
    label(ui, column, "Metallic");
    slider(ui, "##material_metal", 0.0, 1.0, "%.2f", &mut params.metal);
    tooltip(ui, "Multiplies the metallic texture, if there is one.");
    label(ui, column, "Roughness");
    slider(
        ui,
        "##material_roughness",
        0.0,
        1.0,
        "%.2f",
        &mut params.roughness,
    );
    tooltip(ui, "Multiplies the roughness texture, if there is one.");
    label(ui, column, "Specular");
    slider(
        ui,
        "##material_specular",
        0.0,
        1.0,
        "%.2f",
        &mut params.specular,
    );
    tooltip(
        ui,
        "How much of the highlights of the Sun and of the lights shows: 0 none. The \
         reflection of the sky on a model stays.",
    );
    let has_normal = material.map(Slot::Normal).is_some();
    {
        let _flat = ui.disabled(!has_normal);
        label(ui, column, "Relief");
        slider(
            ui,
            "##material_relief",
            0.0,
            MAX_NORMAL_STRENGTH,
            "%.2f",
            &mut params.normal_strength,
        );
        tooltip(ui, "How strong the normal texture is.");
        toggle(
            ui,
            column,
            "Green down",
            "##material_green",
            &mut params.flip_green,
        );
        tooltip(
            ui,
            "For a normal texture made for Direct3D, whose green goes down. Without it, \
             green goes up, as in OpenGL and USD.",
        );
    }
    let [least, most] = TILING_RANGE;
    for (axis, name) in ["Tiling across", "Tiling down"].into_iter().enumerate() {
        label(ui, column, name);
        logarithmic(
            ui,
            &format!("##material_tiling{axis}"),
            least,
            most,
            "%.2f",
            &mut params.tiling[axis],
        );
        tooltip(
            ui,
            "How many times the textures repeat across the coordinates of a mesh.",
        );
    }
    {
        let _opaque = ui.disabled(material.map(Slot::Color).is_none());
        label(ui, column, "Cut out under");
        slider(
            ui,
            "##material_cutoff",
            0.0,
            1.0,
            "%.2f",
            &mut params.cutoff,
        );
        tooltip(
            ui,
            "The parts of the base color texture whose alpha is under this are not drawn. \
             0 cuts nothing.",
        );
    }
    toggle(
        ui,
        column,
        "Two-sided",
        "##material_sides",
        &mut params.double_sided,
    );
    tooltip(ui, "Whether the surface is seen from behind too.");
    toggle(
        ui,
        column,
        "Transparent",
        "##material_transparent",
        &mut params.transparent,
    );
    tooltip(
        ui,
        "Seen through, as glass: it covers what is behind it by its opacity times the alpha \
         of the base color texture, and keeps what it mirrors. It casts no shadow.",
    );
    {
        let _opaque = ui.disabled(!params.transparent);
        label(ui, column, "Opacity");
        slider(
            ui,
            "##material_opacity",
            0.0,
            1.0,
            "%.2f",
            &mut params.opacity,
        );
        tooltip(ui, "How much of what is behind the surface it covers.");
    }
    (params != material.params).then_some(params)
}

/// Saves and chooses what was asked for. Call it between frames, as the file dialog
/// runs a message loop of its own.
pub fn perform(hwnd: HWND, state: &mut EditorState) -> Result<(), String> {
    let materials = &mut state.materials;
    let textures = &mut state.textures;
    let mut result = Ok(());
    if std::mem::take(&mut materials.save_asked) {
        result = materials.save();
    }
    if let Some(slot) = materials.picture_asked.take() {
        let kind = ("Picture", PICTURE_EXTENSIONS.as_slice());
        let chosen = choose_path(hwnd, Dialog::Open, None, kind);
        result = result.and(chosen.and_then(|path| match path {
            Some(path) => {
                let id = textures.import(&path, |_, picture| slot.kind_of(picture))?;
                materials.set_texture(slot, Some(id))
            }
            None => Ok(()),
        }));
    }
    result
}
