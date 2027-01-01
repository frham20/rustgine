//! The 3D view: the image of the scene, and the camera controls, which work as
//! in Unreal Editor. The right button flies the camera; the left one belongs to
//! the tools. The other way to move the camera is in `camera_mode`.

use super::{
    camera_mode::{self, CameraMode, Orbit},
    drop_asset,
    form::{Panel, Ui},
    icons::Icon,
    panels::{self, button_grid, ToolButton},
    scene_panel, Shell,
};
use crate::editor::{
    tools::{paint_tool, tree_tool},
    EditorState, ViewState,
};
use crate::{
    camera::Camera,
    ecs::{
        component::{Camera as EntityCamera, Light, LightKind, Model},
        id::EntityId,
        world::World,
    },
    interface::{MouseButton, Sketch, Texture, VK_A, VK_D, VK_E, VK_F1, VK_Q, VK_S, VK_W, VK_X},
    renderer::{Models, RenderMode, SceneView},
    scene::{Frame, ModelInstance, SceneLight, Spot},
    terrain::floor::Floor,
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
    /// The button that moves the camera went down over the view and is still held: the
    /// right one, or the middle one in the Orbit mode.
    pub flying: bool,
    /// The same for the middle button in the Asset Library, where it always turns the camera.
    pub orbiting: bool,
    /// The same for the left button.
    stroke: bool,
}

/// The part of the window that a view covers.
#[derive(Clone, Copy)]
pub struct Area {
    /// In whole pixels.
    pub pixels: [u32; 2],
    /// In interface units.
    pub min: Vec2,
    pub size: Vec2,
}

/// The view of a window: where the interface left room for it, and what the user does in
/// it.
pub struct Pane {
    /// Physical pixels per interface unit.
    pub scale: f32,
    /// The place in the window, in physical pixels: left, top, right, bottom. `None` while
    /// the interface shows no view.
    pub rect: Option<[f32; 4]>,
    /// Mouse movement in pixels while the cursor is held for mouse look.
    pub look: Option<Vec2>,
    pub input: ViewInput,
    /// The size in pixels of the scene that this frame shows, if it shows one.
    pub size: Option<[u32; 2]>,
}

impl Default for Pane {
    fn default() -> Self {
        Self {
            scale: 1.0,
            rect: None,
            look: None,
            input: ViewInput::default(),
            size: None,
        }
    }
}

impl Pane {
    /// The place of the view, if there is one. It goes a little under the panels around it,
    /// rather than leave a gap.
    pub fn area(&self) -> Option<Area> {
        let [left, top, right, bottom] = self.rect?;
        let min = Vec2::new(left, top).floor();
        let size = Vec2::new(right, bottom).ceil() - min;
        (size.min_element() >= 1.0).then(|| Area {
            pixels: [size.x as u32, size.y as u32],
            min: min / self.scale,
            size: size / self.scale,
        })
    }
}

impl Area {
    pub fn max(&self) -> Vec2 {
        self.min + self.size
    }

    pub fn contains(&self, point: Vec2) -> bool {
        point.cmpge(self.min).all() && point.cmplt(self.max()).all()
    }

    /// Shows an image over the whole area.
    pub fn show(&self, sketch: &Sketch, texture: Texture) {
        let (min, max) = (self.min.to_array(), self.max().to_array());
        sketch.image(texture, min, max, [0.0, 0.0, 1.0, 1.0]);
    }
}

/// The rendering modes of the view, in the order that F1 cycles them.
const MODES: [(RenderMode, Icon, &str, &str); 3] = [
    (
        RenderMode::Normal,
        Icon::Standard,
        "Standard",
        "Standard: the lit scene. F1 cycles the three modes.",
    ),
    (
        RenderMode::WireframeOverlay,
        Icon::Wireframe,
        "Wireframe",
        "Wireframe: the lit scene with the wireframe over it.",
    ),
    (
        RenderMode::WireframeOnly,
        Icon::WireframeOnly,
        "Wireframe only",
        "Wireframe only: the wireframe alone on an empty background.",
    ),
];
/// The ways to move the camera, in the order of their buttons.
const CAMERAS: [(CameraMode, Icon, &str, &str); 2] = [
    (
        CameraMode::Fly,
        Icon::FlyCamera,
        "Fly camera",
        "Fly camera: hold the right button to look around, with WASD and Q/E to move and the \
         wheel to set the speed.",
    ),
    (
        CameraMode::Orbit,
        Icon::OrbitCamera,
        "Orbit camera",
        "Orbit camera: the middle button turns around the selected entity, or slides the view \
         with Shift, and the wheel goes toward the entity. With no entity selected, the middle \
         button looks around and the wheel moves forward and back.",
    ),
];
const TOOLBAR_HEIGHT: f32 = 32.0;

/// A row of buttons above the image that sets the rendering mode. F1 cycles
/// the same modes, so both stay in step.
pub(super) fn toolbar(ui: &Ui, mode: &mut RenderMode) {
    ui.panel(Panel::ViewBar, || mode_buttons(ui, mode));
}

/// The same row over the scene, with the kind of camera and the button that frames the
/// selected entity.
pub(super) fn scene_toolbar(ui: &Ui, state: &EditorState, shell: &mut Shell, models: &Models) {
    ui.panel(Panel::ViewBar, || {
        mode_buttons(ui, &mut shell.render_mode);
        ui.same_line();
        ui.space();
        ui.same_line();
        camera_buttons(ui, shell);
        ui.same_line();
        ui.space();
        ui.same_line();
        let selected = scene_panel::selected_entity(state, shell);
        let _disabled = ui.disabled(selected.is_none());
        let button = ToolButton {
            name: "Frame the selection",
            help: "Frame the selection: moves the camera to see the whole selected entity, \
                   with what is under it in the tree (X).",
            active: false,
            icon: Some(Icon::FrameSelection),
        };
        let pressed = button_grid(ui, "##frame", [button], TOOLBAR_HEIGHT).is_some();
        if let Some(id) = selected.filter(|_| pressed) {
            frame_entity(state, shell, models, id);
        }
    });
}

fn mode_buttons(ui: &Ui, current: &mut RenderMode) {
    let buttons = MODES.map(|(mode, icon, name, help)| ToolButton {
        name,
        help,
        active: *current == mode,
        icon: Some(icon),
    });
    if let Some(picked) = button_grid(ui, "##mode", buttons, TOOLBAR_HEIGHT) {
        *current = MODES[picked].0;
    }
}

fn camera_buttons(ui: &Ui, shell: &mut Shell) {
    let buttons = CAMERAS.map(|(mode, icon, name, help)| ToolButton {
        name,
        help,
        active: shell.camera_mode == mode,
        icon: Some(icon),
    });
    if let Some(picked) = button_grid(ui, "##camera_mode", buttons, TOOLBAR_HEIGHT) {
        shell.camera_mode = CAMERAS[picked].0;
        shell.orbit = Orbit::default();
    }
}

/// X does what the button does. Not while flying, while text is being typed, or while a
/// field or a handle is held.
pub(super) fn frame_key(sketch: &Sketch, state: &EditorState, shell: &mut Shell, models: &Models) {
    let input = sketch.input;
    if shell.pane.input.flying || sketch.busy || input.ctrl() || input.alt() {
        return;
    }
    if sketch.is_key_pressed(VK_X) {
        if let Some(id) = scene_panel::selected_entity(state, shell) {
            frame_entity(state, shell, models, id);
        }
    }
}

/// Moves the editor's camera to see an entity and its descendants.
fn frame_entity(state: &EditorState, shell: &mut Shell, models: &Models, id: EntityId) {
    /// The least that is framed: an entity without a model has no size, and the eyes
    /// stay too high above the ground to come close to a small one.
    const MIN_RADIUS_M: f32 = 1.5;
    let Some((min, max)) = entity_box(state, models, id) else {
        return;
    };
    let radius = (0.5 * min.distance(max)).max(MIN_RADIUS_M);
    let [width, height] = shell.pane.size.unwrap_or([1, 1]);
    // The editor's camera moves, so the view comes back to it.
    shell.through = None;
    shell.orbit = Orbit::default();
    shell.camera.frame_sphere(
        0.5 * (min + max),
        radius,
        width as f32 / height as f32,
        &Floor::new(&state.map),
    );
}

/// The box of the world that holds an entity and its descendants, if any of them has a
/// place.
pub(super) fn entity_box(
    state: &EditorState,
    models: &Models,
    id: EntityId,
) -> Option<(Vec3, Vec3)> {
    let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    extend_box(&state.entities, models, id, &mut min, &mut max);
    (min.is_finite() && max.is_finite()).then_some((min, max))
}

/// Grows a box of the world to hold an entity and its descendants: their models, or
/// the places of those that show none. An entity that only groups others does not count.
fn extend_box(world: &World, models: &Models, id: EntityId, min: &mut Vec3, max: &mut Vec3) {
    let groups = world.is_folder(id)
        || world.children(id).next().is_some()
            && world.get::<Model>(id).is_none()
            && world.get::<Light>(id).is_none()
            && world.get::<EntityCamera>(id).is_none();
    if let Some(matrix) = world.world_matrix(id).filter(|_| !groups) {
        let model = world.get::<Model>(id).and_then(|model| model.model);
        let (low, high) = model
            .and_then(|model| models.bounds(model))
            .unwrap_or_default();
        for x in [low.x, high.x] {
            for y in [low.y, high.y] {
                for z in [low.z, high.z] {
                    let corner = matrix.transform_point3(Vec3::new(x, y, z));
                    *min = min.min(corner);
                    *max = max.max(corner);
                }
            }
        }
    }
    for child in world.children(id) {
        extend_box(world, models, child, min, max);
    }
}

/// The key that goes with the toolbar.
pub(super) fn cycle_mode(sketch: &Sketch, mode: &mut RenderMode) {
    if sketch.is_key_pressed(VK_F1) {
        *mode = mode.next();
    }
}

/// The image of the scene, with the camera controls.
pub fn draw(
    sketch: &Sketch,
    state: &mut EditorState,
    shell: &mut Shell,
    models: &Models,
    curve: f32,
) {
    cycle_mode(sketch, &mut shell.render_mode);
    let Some(area) = shell.pane.area() else {
        return;
    };
    let scene_size = area.pixels;
    shell.pane.size = Some(scene_size);
    area.show(sketch, Texture::View);
    let mut mouse = sketch.mouse();
    let held = shell.held.clone();
    if let Some(held) = &held {
        // The interface keeps the mouse for itself during the drag.
        mouse = held.at / shell.pane.scale;
    }
    let hovered = area.contains(mouse);

    // Only once the button is down: the click frame still holds the mouse
    // movement that led to it.
    let moving = shell.pane.input.flying;
    let brushing = hovered && !moving && state.tool_active();
    if shell.camera_mode == CameraMode::Orbit {
        // The wheel is the brush's, and a view through a camera entity stays as it is,
        // until the button moves the camera.
        let free = hovered && !brushing && !shell.pane.input.stroke && shell.through.is_none();
        let wheel = if moving || free {
            sketch.input.wheel()
        } else {
            0.0
        };
        camera_mode::update(sketch, state, shell, models, &area, wheel);
    } else if moving {
        fly(sketch, shell.pane.look, &mut shell.camera);
    }
    if brushing {
        resize_brush(sketch, state);
    }
    let input = &mut shell.pane.input;
    let button = shell.camera_mode.button();
    input.flying &= sketch.is_mouse_down(button);
    input.stroke &= sketch.is_mouse_down(MouseButton::Left);
    if !input.flying && !input.stroke && hovered {
        if sketch.is_mouse_clicked(button) {
            input.flying = true;
            // The editor's camera moves, so the view comes back to it.
            shell.through = None;
        } else if sketch.is_mouse_clicked(MouseButton::Left) {
            input.stroke = true;
        }
    }

    // The same matrix as the one the renderer draws this frame with.
    let (pressed, moving) = (input.stroke, input.flying);
    let seen = shell.view_camera(&state.entities);
    let frame = Frame::new(scene_size, &seen, shell.animation, 0.0, false, 80.0, 80.0);
    let mut view = ViewState {
        view_projection: Mat4::from_cols_array(&frame.view_projection),
        eye: seen.eye,
        curve,
        position: area.min.to_array(),
        size: area.size.to_array(),
        ray: None,
        pressed,
    };
    view.ray = (hovered && !moving).then(|| view.ray_through(mouse));
    match shell.through.and_then(|id| state.entities.name(id)) {
        // Seen through a camera the view is a picture: no tool works on it.
        Some(name) => frame_of_camera(sketch, &area, name, button),
        None => {
            state.view = Some(view);
            if let Some(held) = held.filter(|_| hovered) {
                drop_asset::over(sketch, state, shell, &view, held, mouse);
            }
        }
    }
}

const CAMERA_FRAME: [f32; 4] = [1.0, 0.78, 0.25, 1.0];

/// The frame and the label that show the view is through a camera.
fn frame_of_camera(sketch: &Sketch, area: &Area, name: &str, button: MouseButton) {
    let button = format!("{button:?}").to_lowercase();
    let label = format!("Camera: {name}   (Esc or the {button} button to leave)");
    let inset = Vec2::splat(1.5);
    let (min, max) = (area.min + inset, area.max() - inset);
    sketch.rect(min.to_array(), max.to_array(), CAMERA_FRAME, 3.0);
    let corner = area.min + Vec2::splat(10.0);
    let far = corner + sketch.text_size(&label) + Vec2::new(16.0, 10.0);
    let ground = [0.06, 0.06, 0.07, 0.85];
    sketch.rect_filled(corner.to_array(), far.to_array(), ground, 4.0);
    let at = corner + Vec2::new(8.0, 5.0);
    sketch.text(at.to_array(), CAMERA_FRAME, &label);
}

/// The wheel over the view sizes the brush of the active tool.
fn resize_brush(sketch: &Sketch, state: &mut EditorState) {
    let wheel = sketch.input.wheel();
    if wheel == 0.0 {
        return;
    }
    let factor = WHEEL_BRUSH_STEP.powf(wheel);
    let (radius, range) = if state.trees.is_active() {
        (
            &mut state.trees.settings.radius_m,
            tree_tool::MIN_RADIUS_M..=tree_tool::MAX_RADIUS_M,
        )
    } else if state.ground.mode != paint_tool::Mode::Off {
        (
            &mut state.ground.radius_m,
            paint_tool::MIN_RADIUS_M..=paint_tool::MAX_RADIUS_M,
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
pub(super) fn fly(sketch: &Sketch, held: Option<Vec2>, camera: &mut Camera) {
    let input = sketch.input;
    let seconds = sketch.seconds.min(0.1);
    // Physical pixels: from the held cursor, or else from the interface.
    let look = held.unwrap_or(input.mouse_delta());
    let wheel = input.wheel();
    let boost = input.shift();
    // Ctrl combinations are shortcuts, not movement.
    let ctrl = input.ctrl();
    let axis = |positive, negative| {
        if ctrl {
            0.0
        } else {
            f32::from(u8::from(input.is_key_down(positive)))
                - f32::from(u8::from(input.is_key_down(negative)))
        }
    };
    if wheel != 0.0 {
        camera.speed_kmh = (camera.speed_kmh * WHEEL_SPEED_STEP.powf(wheel))
            .clamp(MIN_CAMERA_SPEED_KMH, MAX_CAMERA_SPEED_KMH);
    }
    let movement = Vec2::new(axis(VK_D, VK_A), axis(VK_W, VK_S));
    camera.update(movement, look, seconds, boost);
    camera.rise(axis(VK_E, VK_Q), seconds, boost);
}

/// The renderer's description of the view that this frame's interface shows, seen
/// from `camera`.
pub fn scene_view<'a>(
    shell: &'a Shell,
    camera: &'a Camera,
    lights: &'a [SceneLight],
    models: &'a [ModelInstance],
) -> Option<SceneView<'a>> {
    shell.pane.size.map(|size| SceneView {
        size,
        camera,
        animation: shell.animation,
        mode: shell.render_mode,
        lights,
        models,
        effects: shell.effects.frame(),
        guides: &shell.guides,
        road_marks: &shell.road_marks,
        ground_highlight: shell.ground_highlight,
    })
}

/// Puts into `lights` those of the entities, as the renderer takes them: at the entity's
/// place in the world, a spot along its -Z axis. The list keeps its room from one frame
/// to the next.
pub fn scene_lights(world: &World, lights: &mut Vec<SceneLight>) {
    lights.clear();
    let shining = world.components::<Light>().filter_map(|(id, light)| {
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
    });
    lights.extend(shining);
}

/// Puts into `shown` the models that the entities show, as the renderer takes them, but
/// for those of the entities `without`. `moves` says which ones a game may move.
pub fn scene_models(
    world: &World,
    without: &[EntityId],
    moves: impl Fn(EntityId) -> bool,
    shown: &mut Vec<ModelInstance>,
) {
    shown.clear();
    let models = world
        .components::<Model>()
        .filter(|(id, _)| !without.contains(id))
        .filter_map(|(id, model)| {
            Some(ModelInstance {
                model: model.model?,
                world: world.world_matrix(id)?,
                cast_shadows: model.cast_shadows,
                pose: None,
                moving: moves(id),
            })
        });
    shown.extend(models);
}
