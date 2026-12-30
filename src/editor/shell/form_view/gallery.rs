//! The list that a reference is chosen from. Only the lines that show are built, so that
//! only their pictures are made.

use super::{icons, thumbnails, FormView, ROW};
use crate::editor::ui::form::{Action, Candidate, Event, Id};
use component::{
    scroll::ScrollableElement as _, ActiveTheme as _, Icon as Symbol, Sizable as _, StyledExt as _,
};
use gpui_kit::*;
use std::rc::Rc;

/// The height of a line with a thumbnail, and of the thumbnail.
const TALL: f32 = 56.0;
const PICTURE: f32 = 48.0;
/// The lines with thumbnails that show at once, and those without.
const TALL_SHOWN: usize = 7;
const SHOWN: usize = 14;

impl FormView {
    /// `current` is the place of what is chosen already, among the `total` candidates.
    pub fn gallery(
        &mut self,
        id: Id,
        items: &[(usize, Candidate)],
        current: Option<usize>,
        total: usize,
        tall: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (height, shown) = if tall {
            (TALL, TALL_SHOWN)
        } else {
            (ROW, SHOWN)
        };
        // The list keeps its height while the search shortens it.
        let room = px(height * total.clamp(1, shown) as f32);
        if items.is_empty() {
            return div()
                .h(room)
                .px_2()
                .text_color(cx.theme().muted_foreground)
                .child("Nothing matches.")
                .into_any_element();
        }
        let scroll = match &self.gallery {
            Some((owner, scroll)) if *owner == id => scroll.clone(),
            _ => {
                let scroll = UniformListScrollHandle::new();
                if let Some(at) = items.iter().position(|&(at, _)| Some(at) == current) {
                    scroll.scroll_to_item(at, ScrollStrategy::Center);
                }
                self.gallery = Some((id, scroll.clone()));
                scroll
            }
        };
        let items: Rc<[(usize, Candidate)]> = items.into();
        let link = self.shared.link.clone();
        let count = items.len();
        let list = uniform_list(("gallery", id), count, move |range, window, cx| {
            range
                .map(|line| {
                    let (at, candidate) = &items[line];
                    let (at, link) = (*at, link.clone());
                    let thumbnail = candidate
                        .thumbnail
                        .as_ref()
                        .map(|thumbnail| thumbnails::thumbnail(thumbnail, PICTURE, window, cx));
                    let picture = candidate.picture.map(|picture| {
                        Symbol::empty()
                            .path(icons::path(picture))
                            .small()
                            .flex_none()
                            .text_color(cx.theme().muted_foreground)
                    });
                    let hover = cx.theme().list_hover;
                    let row = div()
                        .id(("candidate", at))
                        .h_flex()
                        .h(px(height))
                        .w_full()
                        .gap_2()
                        .px_2()
                        .rounded(cx.theme().radius)
                        .children(thumbnail)
                        .children(picture)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(candidate.name.clone()),
                        )
                        .on_click(move |_, _, _| {
                            link.event(Event {
                                id,
                                action: Action::Index(at),
                            });
                        });
                    if current == Some(at) {
                        row.bg(cx.theme().list_active)
                    } else {
                        row.hover(move |style| style.bg(hover))
                    }
                })
                .collect()
        })
        .track_scroll(&scroll)
        .size_full();
        div()
            .h(room)
            .w_full()
            .child(list)
            .vertical_scrollbar(&scroll)
            .into_any_element()
    }
}
