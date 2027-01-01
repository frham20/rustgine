//! The pictures of the buttons.

use crate::{
    editor::ui::{form::Picture, icons::Icon},
    renderer::{icon_pixels, ICON_ATLAS_SIZE},
};
use gpui_kit::{App, Global, Image, ImageFormat};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

/// The side of the pictures that the interface is given, in texels. They are smaller
/// than the cells of the atlas, since GPUI shrinks a picture without smoothing it.
const SIDE: usize = 64;

pub fn path(picture: Picture) -> &'static str {
    match picture {
        Picture::Play => "icons/play.svg",
        Picture::Select => "icons/mouse-pointer.svg",
        Picture::Move => "icons/move.svg",
        Picture::Rotate => "icons/rotate-cw.svg",
        Picture::Scale => "icons/scaling.svg",
        Picture::Folder => "icons/folder.svg",
        Picture::FolderOpen => "icons/folder-open.svg",
        Picture::NewFolder => "icons/folder-plus.svg",
        Picture::Back => "icons/arrow-left.svg",
        Picture::Forward => "icons/arrow-right.svg",
        Picture::Trash => "icons/trash.svg",
        Picture::Clear => "icons/close.svg",
        Picture::Edit => "icons/pencil.svg",
        Picture::Import => "icons/import.svg",
        Picture::Browse => "icons/ellipsis.svg",
        Picture::Open => "icons/external-link.svg",
        Picture::Up => "icons/arrow-up.svg",
        Picture::Down => "icons/arrow-down.svg",
        Picture::Duplicate => "icons/copy.svg",
        Picture::Reset => "icons/rotate-ccw.svg",
        Picture::Eye => "icons/eye.svg",
        Picture::Unlink => "icons/unlink.svg",
        Picture::Dice => "icons/dices.svg",
        Picture::Tree => "icons/tree-pine.svg",
        Picture::Biome => "icons/trees.svg",
        Picture::Model => "icons/box.svg",
        Picture::Material => "icons/palette.svg",
        Picture::Texture => "icons/image.svg",
        Picture::Effect => "icons/flame.svg",
    }
}

#[derive(Default)]
struct Images(RefCell<HashMap<Icon, Option<Arc<Image>>>>);

impl Global for Images {}

/// Makes room for the pictures. Goes before the first `image`.
pub fn init(cx: &mut App) {
    cx.set_global(Images::default());
}

pub fn image(icon: Icon, cx: &App) -> Option<Arc<Image>> {
    let mut images = cx.global::<Images>().0.borrow_mut();
    images.entry(icon).or_insert_with(|| cut(icon)).clone()
}

/// Cuts a cell out of the atlas, at a smaller size.
fn cut(icon: Icon) -> Option<Arc<Image>> {
    let atlas = icon_pixels().ok()?;
    let [left, top] = icon.corner();
    let (width, step) = (ICON_ATLAS_SIZE[0] as usize, Icon::CELL / SIDE);
    let mut pixels = Vec::with_capacity(4 * SIDE * SIDE);
    for index in 0..SIDE * SIDE {
        let (x, y) = (left + index % SIDE * step, top + index / SIDE * step);
        // The colours count as much as they show.
        let mut sum = [0usize; 4];
        for texel in 0..step * step {
            let at = 4 * ((y + texel / step) * width + x + texel % step);
            let alpha = usize::from(atlas[at + 3]);
            for channel in 0..3 {
                sum[channel] += usize::from(atlas[at + channel]) * alpha;
            }
            sum[3] += alpha;
        }
        let alpha = sum[3];
        pixels.extend([0, 1, 2].map(|channel| (sum[channel] / alpha.max(1)) as u8));
        pixels.push((alpha / (step * step)) as u8);
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, SIDE as u32, SIDE as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixels).ok()?;
    writer.finish().ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
}
