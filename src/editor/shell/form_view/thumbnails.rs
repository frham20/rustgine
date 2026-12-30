//! The small squares that show what a control refers to. The pictures of the textures
//! are made in the background, the first time that they show.

use crate::{editor::ui::form::Thumbnail, textures};
use component::ActiveTheme as _;
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, sync::Arc};

/// A texture file, its revision and the side of the picture in pixels.
type Key = (PathBuf, u64, u32);

/// `None` while a picture is being made, or if it could not be.
#[derive(Default)]
struct Pictures(RefCell<HashMap<Key, Option<Arc<Image>>>>);

impl Global for Pictures {}

/// Makes room for the pictures. Goes before the first `thumbnail`.
pub fn init(cx: &mut App) {
    cx.set_global(Pictures::default());
}

/// A square of `side` units.
pub fn thumbnail(
    thumbnail: &Thumbnail,
    side: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let square = div()
        .flex_none()
        .size(px(side))
        .rounded(px(3.0))
        .border_1()
        .border_color(cx.theme().border)
        .overflow_hidden();
    match thumbnail {
        Thumbnail::Empty => square.bg(cx.theme().muted).into_any_element(),
        &Thumbnail::Color([r, g, b]) => square.bg(Rgba { r, g, b, a: 1.0 }).into_any_element(),
        Thumbnail::Texture(file) => {
            // Inside the border, one pixel of the picture for each of the screen.
            let pixels = ((side - 2.0) * window.scale_factor()).round().max(1.0) as u32;
            let image = picture((file.path.clone(), file.revision, pixels), cx);
            square
                .bg(cx.theme().muted)
                .when_some(image, |square, image| square.child(img(image).size_full()))
                .into_any_element()
        }
    }
}

fn picture(key: Key, cx: &mut App) -> Option<Arc<Image>> {
    let mut pictures = cx.global::<Pictures>().0.borrow_mut();
    if let Some(image) = pictures.get(&key) {
        return image.clone();
    }
    // Those of an older file are of no more use.
    pictures.retain(|old, _| old.0 != key.0 || old.1 == key.1);
    pictures.insert(key.clone(), None);
    drop(pictures);
    let (path, pixels) = (key.0.clone(), key.2);
    let made = cx
        .background_executor()
        .spawn(async move { textures::thumbnail::png(&path, pixels) });
    cx.spawn(async move |cx| {
        let Ok(bytes) = made.await else {
            return;
        };
        let image = Arc::new(Image::from_bytes(ImageFormat::Png, bytes));
        cx.update(|cx| {
            let mut pictures = cx.global::<Pictures>().0.borrow_mut();
            if let Some(place) = pictures.get_mut(&key) {
                *place = Some(image);
            }
            drop(pictures);
            cx.refresh_windows();
        });
    })
    .detach();
    None
}
