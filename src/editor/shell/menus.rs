//! Fills the menus that open with the entries of the engine (`ui::form`): those of the
//! menu bar, and those of the right button.

use super::Link;
use crate::editor::ui::form::{Action, ContextEntry, Event, Id, Menu, MenuEntry};
use component::{
    menu::{PopupMenu, PopupMenuItem},
    ActiveTheme as _, StyledExt as _,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::sync::Arc;

/// Adds the entries of a menu of the menu bar.
pub fn fill_menu(popup: PopupMenu, menu: &Menu, link: &Arc<Link>) -> PopupMenu {
    menu.entries.iter().fold(popup, |popup, entry| match entry {
        MenuEntry::Separator => popup.separator(),
        MenuEntry::Item {
            id,
            name,
            shortcut,
            enabled,
            checked,
        } => popup.item(
            item(name.clone(), shortcut, *enabled, *id, Action::Press, link).checked(*checked),
        ),
    })
}

/// Adds the entries of the menu of the right button on the control `id`.
pub fn fill_context_menu(
    popup: PopupMenu,
    id: Id,
    entries: &[ContextEntry],
    link: &Arc<Link>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    entries.iter().fold(popup, |popup, entry| match entry {
        ContextEntry::Separator => popup.separator(),
        ContextEntry::Item {
            name,
            shortcut,
            enabled,
            choice,
        } => popup.item(item(
            *name,
            shortcut,
            *enabled,
            id,
            Action::Index(*choice),
            link,
        )),
        ContextEntry::Submenu { name, entries } => {
            let (entries, link) = (entries.clone(), link.clone());
            popup.submenu(*name, window, cx, move |popup, window, cx| {
                fill_context_menu(popup, id, &entries, &link, window, cx)
            })
        }
    })
}

/// An item with its shortcut at the right end, which sends `action` for `id`.
fn item(
    name: impl Into<SharedString>,
    shortcut: &'static str,
    enabled: bool,
    id: Id,
    action: Action,
    link: &Arc<Link>,
) -> PopupMenuItem {
    let (name, link) = (name.into(), link.clone());
    PopupMenuItem::element(move |_, cx| {
        div()
            .h_flex()
            .w_full()
            .gap_6()
            .justify_between()
            // As the controls of the panels: the grey of the theme alone is too light.
            .when(!enabled, |div| div.opacity(0.5))
            .child(name.clone())
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(shortcut),
            )
    })
    .disabled(!enabled)
    .on_click(move |_, _, _| {
        link.event(Event {
            id,
            action: action.clone(),
        });
    })
}
