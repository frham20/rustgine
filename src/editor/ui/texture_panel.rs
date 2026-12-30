//! The panel of a texture of the library: what it holds, how the GPU keeps it, and its
//! mip levels. A change is written to its file as it is made.

use super::{
    file_menu::{choose_path, Dialog},
    form::{Panel, Ui},
    panels::{file_row, heading, label, section, slider, toggle, tooltip, value_column, FileAsked},
};
use crate::{
    content,
    editor::{assets::Asset, texture_library::TextureLibrary, EditorState},
    materials::PICTURE_EXTENSIONS,
    textures::{Compression, Format, Kind, Texture, KINDS},
};
use windows::Win32::Foundation::HWND;

fn memory(bytes: u64) -> String {
    let bytes = bytes as f64;
    if bytes < 1024.0 * 1024.0 {
        format!("{:.0} KB", bytes / 1024.0)
    } else {
        format!("{:.1} MB", bytes / (1024.0 * 1024.0))
    }
}

/// The name of a compression in the list, where `Auto` says what it chooses.
fn compression_name(texture: &Texture, compression: Compression) -> String {
    let format = Texture {
        compression,
        ..texture.clone()
    }
    .format();
    match compression {
        Compression::Auto => format!("Automatic ({})", format.name()),
        Compression::Bc1 => "BC1".into(),
        Compression::Bc3 => "BC3".into(),
        Compression::Bc4 => "BC4".into(),
        Compression::Bc5 => "BC5".into(),
        Compression::Bc7 => "BC7".into(),
        Compression::Uncompressed => "None".into(),
    }
}

/// The facts of a texture in one line, for the status bar.
pub fn summary(texture: &Texture) -> String {
    let [width, height] = texture.size;
    format!(
        "{width} x {height}   |   {}   |   {}   |   {} mip levels   |   {}",
        texture.kind.name(),
        texture.format().name(),
        texture.levels(),
        memory(texture.gpu_bytes()),
    )
}

pub fn draw(ui: &Ui, library: &mut TextureLibrary) {
    ui.panel(Panel::Texture, || {
        let chosen = library.selected();
        let Some((id, name)) = chosen.and_then(|id| Some((id, library.name(id)?.to_owned())))
        else {
            ui.text_dim("No texture is open.");
            return;
        };
        ui.text(name);
        ui.space();
        // Before the texture is read, for a path that leads nowhere to be set right.
        let picture = library.picture(id).unwrap_or_default().to_owned();
        heading(ui, "Picture");
        match file_row(
            ui,
            &format!("texture{}", id.bits()),
            &picture,
            "",
            "Choose another PNG or JPEG picture. One from outside the content folder is \
             copied beside the texture. The materials that have the texture then wear it.",
        ) {
            Some(FileAsked::Choose) => library.choose_asked = true,
            Some(FileAsked::Typed(text)) => library.path_typed = Some((id, text)),
            None => {}
        }
        let old = match library.texture() {
            Some(Ok(texture)) => texture.clone(),
            Some(Err(error)) => {
                ui.text_wrapped(error);
                return;
            }
            None => return,
        };
        let mut texture = old.clone();
        let column = value_column(ui, &["Cutout coverage"]);
        settings(ui, column, &mut texture);
        facts(ui, column, &texture);
        if texture != old {
            library.set(texture);
        }
        // Once the slider is let go.
        library.save_asked |= library.changed && ui.held.get().is_none();
    });
}

/// What the user chooses of a texture.
fn settings(ui: &Ui, column: f32, texture: &mut Texture) {
    if !section(ui, "Settings##texture_settings", true) {
        return;
    }
    label(ui, column, "Type");
    let mut kind = KINDS.iter().position(|&k| k == texture.kind).unwrap_or(0);
    if ui.combo("##texture_kind", &mut kind, &KINDS.map(Kind::name)) {
        texture.set_kind(KINDS[kind]);
    }
    tooltip(
        ui,
        "What the texture holds, which says how it is filtered and which compression \
         suits it. Color is in sRGB; the others are numbers.",
    );
    label(ui, column, "Compression");
    let choices = texture.kind.compressions();
    let names: Vec<String> = choices
        .iter()
        .map(|&compression| compression_name(texture, compression))
        .collect();
    let mut chosen = choices
        .iter()
        .position(|&c| c == texture.compression)
        .unwrap_or(0);
    if ui.combo("##texture_compression", &mut chosen, &names) {
        texture.compression = choices[chosen];
    }
    tooltip(
        ui,
        "How the GPU keeps the texture. Automatic takes BC1 for an opaque color, BC7 \
         for one with an alpha and for packed channels, BC5 for a normal map and BC4 \
         for a grayscale.",
    );
    toggle(
        ui,
        column,
        "Mipmaps",
        "##texture_mipmaps",
        &mut texture.mipmaps,
    );
    tooltip(
        ui,
        "Whether smaller levels are made, down to one texel, for the surfaces that are \
         seen from far.",
    );
    if texture.kind == Kind::Color && texture.has_alpha {
        let _flat = ui.disabled(!texture.mipmaps);
        label(ui, column, "Cutout coverage");
        slider(
            ui,
            "##texture_coverage",
            0.0,
            1.0,
            "%.2f",
            &mut texture.coverage,
        );
        tooltip(
            ui,
            "For a texture that a material cuts out: the alpha that it cuts at. The \
             smaller levels then keep as much of it as the first one. 0 for none.",
        );
    }
    if !texture.fits_blocks() && texture.compression != Compression::Uncompressed {
        ui.text_warning("Its sides are not multiples of 4: it is kept uncompressed.");
    }
    if texture.format() == Format::Bc1 && texture.has_alpha {
        ui.text_warning("BC1 drops the alpha.");
    }
}

/// What is made of the texture.
fn facts(ui: &Ui, column: f32, texture: &Texture) {
    let row = |name: &str, value: String| {
        label(ui, column, name);
        ui.text_wrapped(value);
    };
    if section(ui, "On the GPU##texture_gpu", true) {
        let format = texture.format();
        let srgb = if texture.kind == Kind::Color {
            " sRGB"
        } else {
            ""
        };
        row("Format", format!("{}{srgb}", format.name()));
        row("Video memory", memory(texture.gpu_bytes()));
        row("Alpha", if texture.has_alpha { "Yes" } else { "No" }.into());
    }
    if section(ui, "Mip levels##texture_levels", true) {
        for level in 0..texture.levels() {
            let size = texture.level_size(level);
            let [width, height] = size;
            row(
                &format!("Level {level}"),
                format!(
                    "{width} x {height}, {}",
                    memory(texture.format().level_bytes(size))
                ),
            );
        }
    }
}

/// Saves and chooses what was asked for. Call it between frames, as the file dialog
/// runs a message loop of its own.
pub fn perform(hwnd: HWND, state: &mut EditorState) -> Result<(), String> {
    let textures = &mut state.textures;
    let mut result = Ok(());
    if std::mem::take(&mut textures.save_asked) {
        result = textures.save();
    }
    let kind = ("Picture", PICTURE_EXTENSIONS.as_slice());
    if std::mem::take(&mut textures.choose_asked) {
        let current = textures
            .selected()
            .and_then(|id| content::file_of(textures.picture(id)?));
        let chosen = choose_path(hwnd, Dialog::Choose, current.as_deref(), kind);
        result = result.and(chosen.and_then(|path| match path {
            Some(path) => textures.set_picture(&path),
            None => Ok(()),
        }));
    }
    let typed = textures.path_typed.take();
    if let Some((_, text)) = typed.filter(|(id, text)| {
        // Not for another texture that was chosen meanwhile, and no path at all
        // leaves the one that is there.
        textures.selected() == Some(*id) && !text.trim().is_empty()
    }) {
        let root = content::root().ok_or_else(|| "There is no content folder.".into());
        result =
            result.and(root.and_then(|root| textures.set_picture(&content::typed(&root, &text))));
    }
    if std::mem::take(&mut textures.import_asked) {
        let folder = state.texture_into.take();
        let chosen = choose_path(hwnd, Dialog::Open, None, kind);
        result = result.and(chosen.and_then(|path| {
            let Some(path) = path else {
                return Ok(());
            };
            let before = state.textures.entries().len();
            let id = state.textures.import_guessed(&path)?;
            state.textures.select(id);
            // One that the library already had stays where it is.
            match state.textures.entries().len() > before {
                true => state.place_asset(&Asset::Texture(id), folder),
                false => Ok(()),
            }
        }));
    }
    result
}
