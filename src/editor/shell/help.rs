//! The boxes of text that show when the mouse rests on a control.

use component::{tooltip::Tooltip, ActiveTheme as _};
use gpui_kit::*;

const WIDTH: f32 = 340.0;

/// Builds the box, for `tooltip`.
pub fn help(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |window, cx| {
        let text = text.clone();
        Tooltip::element(move |_, _| div().max_w(px(WIDTH)).child(text.clone())).build(window, cx)
    }
}

/// What follows the mouse while something is dragged, in the window that it comes from:
/// the others do not know where the mouse is.
pub struct Dragged {
    pub name: SharedString,
    pub source: AnyWindowHandle,
}

impl Render for Dragged {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.window_handle() != self.source {
            return div();
        }
        div()
            .px_2()
            .py_1()
            .rounded(cx.theme().radius)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .text_sm()
            .child(self.name.clone())
    }
}
