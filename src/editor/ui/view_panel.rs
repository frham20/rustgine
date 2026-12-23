//! The 3D view: the image of the scene, and the camera controls, which work as
//! in Unreal Editor. The right button flies the camera; the left one belongs to
//! the tools.

use super::{
    icons::Icon,
    model_panel, panels,
    panels::{button_grid, ToolButton},
    scene_panel, Shell,
};
use crate::editor::{tools::tree_tool, EditorState, ViewState};
use crate::{
    camera::Camera,
    ecs::{
        component::{Light, LightKind, Model},
        id::ModelId,
        world::World,
    },
    renderer::{view_texture, RenderMode, SceneView},
    scene::{Frame, ModelInstance, SceneLight, Spot},
};
use dear_imgui_rs::{
    DragDropTargetFlags, InvisibleButtonMouseButtons, InvisibleButtonOptions, Key, MouseButton,
    StyleVar, Ui, WindowFlags, WindowHoveredFlags, WindowKey,
};
use glam::{Mat4, Vec2, Vec3};

pub const MIN_CAMERA_SPEED_KMH: f32 = 10.0;
pub const MAX_CAMERA_SPEED_KMH: f32 = 5_000.0;
// One notch of the wheel while flying.
const WHEEL_SPEED_STEP: f32 = 1.2;
const WHEEL_BRUSH_STEP: f32 = 1.1;

/// What the view keeps from one frame to the next.
#[derive(Default)]
pub struct ViewInput {
    /// The right button went down over the view and is still held.
    pub flying: bool,
    /// The same for the left button.
    stroke: bool,
}

pub fn draw(ui: &Ui, key: &WindowKey, state: &mut EditorState, shell: &mut Shell, curve: f32) {
    state.view = None;
    shell.scene_size = None;
    let mut open = shell.panels.view;
    if open {
        let _padding = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        ui.window(key)
            .opened(&mut open)
            .flags(
                WindowFlags::NO_SCROLLBAR
                    | WindowFlags::NO_SCROLL_WITH_MOUSE
                    | WindowFlags::NO_COLLAPSE
                    | WindowFlags::NO_NAV_INPUTS,
            )
            .build(|| {
                toolbar(ui, shell);
                contents(ui, key, state, shell, curve);
            });
        shell.panels.view = open;
    }
    if shell.scene_size.is_none() {
        shell.view_input = ViewInput::default();
    }
}

/// The rendering modes of the view, in the order that F1 cycles them.
const MODES: [(RenderMode, Icon, &str, &str); 3] = [
    (
        RenderMode::Normal,
        Icon::Standard,
        "Standard",
        "The lit scene. F1 cycles the three modes.",
    ),
    (
        RenderMode::WireframeOverlay,
        Icon::Wireframe,
        "Wireframe",
        "The lit scene with the wireframe over it.",
    ),
    (
        RenderMode::WireframeOnly,
        Icon::WireframeOnly,
        "Wireframe only",
        "The wireframe alone on an empty background.",
    ),
];
const TOOLBAR_MARGIN: f32 = 6.0;
const TOOLBAR_BUTTON_SIDE: f32 = 32.0;

/// A row of buttons above the image that sets the rendering mode. F1 cycles
/// the same modes, so both stay in step.
pub(super) fn toolbar(ui: &Ui, shell: &mut Shell) {
    if ui.is_key_pressed_with_repeat(Key::F1, false) {
        shell.render_mode = shell.render_mode.next();
    }
    // The cursor starts below the tab bar of the docked window.
    let [left, top] = ui.cursor_pos();
    ui.set_cursor_pos([left + TOOLBAR_MARGIN, top + TOOLBAR_MARGIN]);
    let buttons = MODES.map(|(mode, icon, name, help)| ToolButton {
        name,
        help,
        active: shell.render_mode == mode,
        icon: Some(icon),
    });
    // In a narrow panel the buttons wrap onto further rows.
    let width = ui.content_region_avail()[0] - TOOLBAR_MARGIN;
    if let Some(picked) = button_grid(ui, &buttons, width, TOOLBAR_BUTTON_SIDE) {
        shell.render_mode = MODES[picked].0;
    }
    let below = ui.cursor_pos()[1] + TOOLBAR_MARGIN;
    ui.set_cursor_pos([left, below]);
}

/// The image of the scene in what is left of the current window, with the camera
/// controls.
pub(in crate::editor) fn contents(
    ui: &Ui,
    key: &WindowKey,
    state: &mut EditorState,
    shell: &mut Shell,
    curve: f32,
) {
    // The image covers whole pixels, so that the scene is shown one to one.
    let scale = shell.scale;
    let corner = Vec2::from(ui.cursor_screen_pos());
    let available = Vec2::from(ui.content_region_avail());
    let min = (corner * scale).ceil();
    let pixels = ((corner + available) * scale).floor() - min;
    if pixels.x < 1.0 || pixels.y < 1.0 {
        return;
    }
    let (position, size) = (min / scale, pixels / scale);
    let scene_size = [pixels.x as u32, pixels.y as u32];
    shell.scene_size = Some(scene_size);
    ui.with_window_draw_list(|list| {
        list.add_image(
            view_texture(),
            position.to_array(),
            (position + size).to_array(),
            [0.0, 0.0],
            [1.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
        );
    });
    ui.set_cursor_screen_pos(position.to_array());
    // Taking every button also ends text editing in another panel.
    let options = InvisibleButtonOptions::new().mouse_buttons(InvisibleButtonMouseButtons::all());
    ui.invisible_button_options("##scene", size.to_array(), options);
    let held = held_model(ui);
    let hovered = ui.is_item_hovered();
    let mouse = Vec2::from(ui.mouse_pos());
    let over = ui
        .is_window_hovered_with_flags(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
        && mouse.cmpge(position).all()
        && mouse.cmplt(position + size).all();

    // Only once the button is down: the click frame still holds the mouse
    // movement that led to it.
    if shell.view_input.flying {
        fly(ui, shell.look, shell.scale, &mut shell.camera);
    }
    if hovered && !shell.view_input.flying && state.tool_active() {
        resize_brush(ui, state);
    }
    let input = &mut shell.view_input;
    input.flying &= ui.is_mouse_down(MouseButton::Right);
    input.stroke &= ui.is_mouse_down(MouseButton::Left);
    if !input.flying && !input.stroke {
        if over && ui.is_mouse_clicked(MouseButton::Right) {
            input.flying = true;
            // The editor's camera flies, so the view comes back to it.
            shell.through = None;
            // Keys go to the camera, not to a field that was being edited.
            ui.set_window_focus(Some(&format!(
                "{}###{}",
                key.default_title(),
                key.stable_id()
            )));
        } else if hovered && ui.is_mouse_clicked(MouseButton::Left) {
            input.stroke = true;
        }
    }

    // The same matrix as the one the renderer draws this frame with.
    let (pressed, flying) = (input.stroke, input.flying);
    let seen = shell.view_camera(&state.entities);
    let frame = Frame::new(scene_size, &seen, shell.animation, 0.0, false, 80.0, 80.0);
    let mut view = ViewState {
        view_projection: Mat4::from_cols_array(&frame.view_projection),
        eye: seen.eye,
        curve,
        position: position.to_array(),
        size: size.to_array(),
        ray: None,
        pressed,
    };
    view.ray = (hovered && !flying).then(|| view.ray_through(mouse));
    match shell.through.and_then(|id| state.entities.name(id)) {
        // Seen through a camera the view is a picture: no tool works on it.
        Some(name) => frame_of_camera(ui, position, size, name),
        None => {
            state.view = Some(view);
            if let Some((model, dropped)) = held {
                let (eye, direction) = view.ray_through(mouse);
                let at = scene_panel::placement_along(state, eye, direction);
                if dropped {
                    scene_panel::add_model(state, shell, model, Some(at));
                } else {
                    // The view shows it where it would go.
                    shell.dropping = Some(ModelInstance {
                        model,
                        world: Mat4::from_translation(at),
                        cast_shadows: true,
                    });
                }
            }
        }
    }
}

/// The model that is dragged over the image that was just drawn, and whether it was let
/// go there.
fn held_model(ui: &Ui) -> Option<(ModelId, bool)> {
    let flags = DragDropTargetFlags::BEFORE_DELIVERY
        | DragDropTargetFlags::NO_DRAW_DEFAULT_RECT
        | DragDropTargetFlags::NO_PREVIEW_TOOLTIP;
    let target = ui.drag_drop_target()?;
    let payload = target.accept_payload::<ModelId, _>(model_panel::DRAG_NAME, flags)?;
    let held = payload.ok()?;
    Some((held.data, held.delivery))
}

const CAMERA_FRAME: [f32; 4] = [1.0, 0.78, 0.25, 1.0];

/// The frame and the label that show the view is through a camera.
fn frame_of_camera(ui: &Ui, position: Vec2, size: Vec2, name: &str) {
    let label = format!("Camera: {name}   (Esc or the right button to leave)");
    let text = Vec2::from(ui.calc_text_size(&label));
    ui.with_window_draw_list(|list| {
        let (min, max) = (
            position + Vec2::splat(1.5),
            position + size - Vec2::splat(1.5),
        );
        list.add_rect(min.to_array(), max.to_array(), CAMERA_FRAME)
            .thickness(3.0)
            .build();
        let corner = position + Vec2::splat(10.0);
        list.add_rect(
            corner.to_array(),
            (corner + text + Vec2::new(16.0, 10.0)).to_array(),
            [0.06, 0.06, 0.07, 0.85],
        )
        .filled(true)
        .rounding(4.0)
        .build();
        list.add_text(
            (corner + Vec2::new(8.0, 5.0)).to_array(),
            CAMERA_FRAME,
            &label,
        );
    });
}

/// The wheel over the view sizes the brush of the active tool.
fn resize_brush(ui: &Ui, state: &mut EditorState) {
    let wheel = ui.io().mouse_wheel();
    if wheel == 0.0 {
        return;
    }
    let factor = WHEEL_BRUSH_STEP.powf(wheel);
    let (radius, range) = if state.trees.is_active() {
        (
            &mut state.trees.settings.radius_m,
            tree_tool::MIN_RADIUS_M..=tree_tool::MAX_RADIUS_M,
        )
    } else {
        (
            &mut state.brush.radius_m,
            panels::MIN_RADIUS_M..=panels::MAX_RADIUS_M,
        )
    };
    *radius = (*radius * factor).clamp(*range.start(), *range.end());
}

/// Moves `camera` with the mouse and the keys of this frame. `held` is the
/// movement of the mouse in pixels while the cursor is held, if it is.
pub(super) fn fly(ui: &Ui, held: Option<Vec2>, scale: f32, camera: &mut Camera) {
    let io = ui.io();
    let seconds = io.delta_time().min(0.1);
    // Physical pixels: from the held cursor, or else from the interface.
    let look = held.unwrap_or_else(|| Vec2::from(io.mouse_delta()) * scale);
    let wheel = io.mouse_wheel();
    let boost = io.key_shift();
    // Ctrl combinations are shortcuts, not movement.
    let ctrl = io.key_ctrl();
    let axis = |positive, negative| {
        if ctrl {
            0.0
        } else {
            f32::from(u8::from(ui.is_key_down(positive)))
                - f32::from(u8::from(ui.is_key_down(negative)))
        }
    };
    if wheel != 0.0 {
        camera.speed_kmh = (camera.speed_kmh * WHEEL_SPEED_STEP.powf(wheel))
            .clamp(MIN_CAMERA_SPEED_KMH, MAX_CAMERA_SPEED_KMH);
    }
    let movement = Vec2::new(axis(Key::D, Key::A), axis(Key::W, Key::S));
    camera.update(movement, look, seconds, boost);
    camera.rise(axis(Key::E, Key::Q), seconds, boost);
}

/// The renderer's description of the view that this frame's interface shows, seen
/// from `camera`.
pub fn scene_view<'a>(
    shell: &'a Shell,
    camera: &'a Camera,
    lights: &'a [SceneLight],
    models: &'a [ModelInstance],
) -> Option<SceneView<'a>> {
    shell.scene_size.map(|size| SceneView {
        size,
        camera,
        animation: shell.animation,
        mode: shell.render_mode,
        lights,
        models,
        guides: &shell.guides,
    })
}

/// The lights of the entities, as the renderer takes them: at the entity's place in
/// the world, a spot along its -Z axis.
pub fn scene_lights(world: &World) -> Vec<SceneLight> {
    world
        .components::<Light>()
        .filter_map(|(id, light)| {
            let matrix = world.world_matrix(id)?;
            let spot = match light.kind {
                LightKind::Point => None,
                LightKind::Spot => Some(Spot {
                    direction: world.world_rotation(id)? * Vec3::NEG_Z,
                    angle_deg: light.spot_angle_deg,
                }),
            };
            Some(SceneLight {
                position: matrix.w_axis.truncate(),
                color: light.color,
                intensity: light.intensity,
                range_m: light.range_m,
                spot,
            })
        })
        .collect()
}

/// The models that the entities show, as the renderer takes them.
pub fn scene_models(world: &World) -> Vec<ModelInstance> {
    world
        .components::<Model>()
        .filter_map(|(id, model)| {
            Some(ModelInstance {
                model: model.model?,
                world: world.world_matrix(id)?,
                cast_shadows: model.cast_shadows,
            })
        })
        .collect()
}
