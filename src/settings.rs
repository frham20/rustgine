use crate::{
    camera::Camera,
    fps::{DEFAULT_FPS_LIMIT, MAX_FPS_LIMIT, MIN_FPS_LIMIT},
    grass::{GrassSettings, MAX_DENSITY_PERCENT, MAX_DRAW_DISTANCE, MIN_DRAW_DISTANCE},
    renderer::{Renderer, SHADOW_MAP_SIZES},
    scene::{Animation, CloudQuality, SunShaftQuality},
};
use dear_imgui_rs::{
    internal::DataTypeKind, render::PendingFrame, Condition, ConfigFlags, Context, Key,
    MouseButton, NumericFormat, SliderFlags, Ui, WindowFlags,
};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Default)]
pub struct PanelInput {
    open: Cell<bool>,
    events: RefCell<Vec<(u32, WPARAM, LPARAM)>>,
    /// The mouse buttons that are down, one bit each.
    buttons: Cell<u8>,
}

// The `windows` crate keeps this with the common controls.
const WM_MOUSELEAVE: u32 = 0x02A3;

const MOUSE_BUTTONS: [MouseButton; 3] =
    [MouseButton::Left, MouseButton::Right, MouseButton::Middle];

/// Asks for `WM_MOUSELEAVE`, if the cursor is over the window. It is not for a
/// posted mouse message, and the request would then be answered at once.
unsafe fn track_leave(hwnd: HWND) {
    let mut cursor = POINT::default();
    if GetCursorPos(&mut cursor).is_ok() && WindowFromPoint(cursor) == hwnd {
        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        });
    }
}

/// The button of a mouse message, and whether it went down.
fn button_message(message: u32) -> Option<(usize, bool)> {
    Some(match message {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => (0, true),
        WM_LBUTTONUP => (0, false),
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => (1, true),
        WM_RBUTTONUP => (1, false),
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => (2, true),
        WM_MBUTTONUP => (2, false),
        _ => return None,
    })
}

impl PanelInput {
    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub unsafe fn set_open(&self, hwnd: HWND, open: bool) {
        self.open.set(open);
        if !open {
            self.buttons.set(0);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            self.events.borrow_mut().clear();
            self.events
                .borrow_mut()
                .push((WM_KILLFOCUS, WPARAM(0), LPARAM(0)));
        }
    }

    pub unsafe fn handle_message(
        &self,
        hwnd: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> Option<LRESULT> {
        match message {
            WM_CANCELMODE | WM_KILLFOCUS => {
                self.buttons.set(0);
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            // Without this, the last position stays hovered after the mouse
            // has left the window.
            WM_MOUSEMOVE => track_leave(hwnd),
            // A drag keeps its position until the buttons are released.
            WM_MOUSELEAVE if self.buttons.get() != 0 => return Some(LRESULT(0)),
            // Alt combinations arrive as system keys. The ones that the
            // interface does not take, such as Alt+F4, keep their meaning.
            WM_SYSKEYDOWN | WM_SYSKEYUP if panel_key(VIRTUAL_KEY(w.0 as u16)).is_none() => {
                return None;
            }
            // Alt with a character would otherwise beep. Alt+Space still opens
            // the window menu.
            WM_SYSCHAR if w.0 != usize::from(b' ') => return Some(LRESULT(0)),
            WM_MOUSELEAVE | WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_CAPTURECHANGED | WM_SETFOCUS
            | WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP | WM_CHAR => {}
            _ => {
                // The capture lasts while any button is down, so that a drag
                // ends even outside the window.
                let (button, down) = button_message(message)?;
                let bit = 1 << button;
                if down {
                    self.buttons.set(self.buttons.get() | bit);
                    if GetCapture() != hwnd {
                        SetCapture(hwnd);
                    }
                } else {
                    self.buttons.set(self.buttons.get() & !bit);
                    if self.buttons.get() == 0 && GetCapture() == hwnd {
                        let _ = ReleaseCapture();
                    }
                }
            }
        }
        self.events.borrow_mut().push((message, w, l));
        match message {
            WM_SETFOCUS | WM_KILLFOCUS | WM_CANCELMODE | WM_CAPTURECHANGED => None,
            _ => Some(LRESULT(0)),
        }
    }

    fn feed(&self, context: &mut Context, dpi_scale: f32) -> bool {
        let mut events = self.events.borrow_mut();
        let had_events = !events.is_empty();
        let io = context.io_mut();
        for (message, w, l) in events.drain(..) {
            let button = button_message(message);
            if message == WM_MOUSEMOVE || button.is_some() {
                let x = l.0 as i16;
                let y = (l.0 >> 16) as i16;
                io.add_mouse_pos_event([f32::from(x) / dpi_scale, f32::from(y) / dpi_scale]);
                if let Some((button, down)) = button {
                    io.add_mouse_button_event(MOUSE_BUTTONS[button], down);
                }
                continue;
            }
            match message {
                WM_MOUSELEAVE => io.add_mouse_pos_event([-f32::MAX, -f32::MAX]),
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                    let delta = f32::from((w.0 >> 16) as i16) / 120.0;
                    io.add_mouse_wheel_event(if message == WM_MOUSEWHEEL {
                        [0.0, delta]
                    } else {
                        [delta, 0.0]
                    });
                }
                WM_CAPTURECHANGED => {
                    for button in MOUSE_BUTTONS {
                        io.add_mouse_button_event(button, false);
                    }
                }
                WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                    if let Some(key) = panel_key(VIRTUAL_KEY(w.0 as u16)) {
                        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
                        io.add_key_event(key, down);
                    }
                }
                WM_CHAR if w.0 >= 32 => io.add_input_character_utf16(w.0 as u16),
                WM_KILLFOCUS | WM_SETFOCUS | WM_CANCELMODE => {
                    io.add_focus_event(message == WM_SETFOCUS);
                }
                _ => {}
            }
        }
        had_events
    }
}

const DIGIT_KEYS: [Key; 10] = [
    Key::Key0,
    Key::Key1,
    Key::Key2,
    Key::Key3,
    Key::Key4,
    Key::Key5,
    Key::Key6,
    Key::Key7,
    Key::Key8,
    Key::Key9,
];

const LETTER_KEYS: [Key; 26] = [
    Key::A,
    Key::B,
    Key::C,
    Key::D,
    Key::E,
    Key::F,
    Key::G,
    Key::H,
    Key::I,
    Key::J,
    Key::K,
    Key::L,
    Key::M,
    Key::N,
    Key::O,
    Key::P,
    Key::Q,
    Key::R,
    Key::S,
    Key::T,
    Key::U,
    Key::V,
    Key::W,
    Key::X,
    Key::Y,
    Key::Z,
];

fn panel_key(key: VIRTUAL_KEY) -> Option<Key> {
    // Digits and letters have the codes of their characters.
    let code = u8::try_from(key.0).unwrap_or_default();
    if code.is_ascii_digit() {
        return Some(DIGIT_KEYS[usize::from(code - b'0')]);
    }
    if code.is_ascii_uppercase() {
        return Some(LETTER_KEYS[usize::from(code - b'A')]);
    }
    Some(match key {
        VK_TAB => Key::Tab,
        VK_LEFT => Key::LeftArrow,
        VK_RIGHT => Key::RightArrow,
        VK_UP => Key::UpArrow,
        VK_DOWN => Key::DownArrow,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_DELETE => Key::Delete,
        VK_BACK => Key::Backspace,
        VK_SPACE => Key::Space,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_SHIFT => Key::ModShift,
        VK_CONTROL => Key::ModCtrl,
        VK_MENU => Key::ModAlt,
        _ => return None,
    })
}

pub struct SettingsPanel {
    pub context: Context,
    shadow_resize_failed: bool,
    cloud_resize_failed: bool,
    max_fps: u32,
}

impl SettingsPanel {
    pub fn new() -> Self {
        let mut context = Context::create();
        context
            .set_ini_filename(None::<String>)
            .expect("clearing the settings file cannot fail");
        let flags = context.io().config_flags() | ConfigFlags::NAV_ENABLE_KEYBOARD;
        context.io_mut().set_config_flags(flags);
        let style = context.style_mut();
        style.set_window_rounding(6.0);
        style.set_frame_rounding(3.0);
        style.set_window_padding([12.0, 12.0]);
        style.set_item_spacing([8.0, 8.0]);
        Self {
            context,
            shadow_resize_failed: false,
            cloud_resize_failed: false,
            max_fps: DEFAULT_FPS_LIMIT,
        }
    }

    pub fn max_fps(&self) -> u32 {
        self.max_fps
    }

    /// Builds one frame of an interface that is always shown, such as the
    /// editor's.
    pub fn interface_frame(
        &mut self,
        input: &PanelInput,
        display: [f32; 3],
        seconds: f32,
        renderer: &Renderer,
        build: impl FnOnce(&Ui),
    ) -> PendingFrame<'_> {
        input.feed(&mut self.context, display[2]);
        self.set_frame_io(display, seconds);
        build(self.context.frame());
        self.context.render(renderer.overlay_consumer())
    }

    fn set_frame_io(&mut self, [width, height, scale]: [f32; 3], seconds: f32) {
        let io = self.context.io_mut();
        io.set_display_size([width / scale, height / scale]);
        io.set_display_framebuffer_scale([scale; 2]);
        io.set_delta_time(seconds.max(0.000001));
    }

    pub fn frame(
        &mut self,
        input: &PanelInput,
        display: [f32; 3],
        seconds: f32,
        animation: &mut Animation,
        camera: &mut Camera,
        renderer: &mut Renderer,
    ) -> Option<PendingFrame<'_>> {
        let open = input.is_open();
        let had_events = input.feed(&mut self.context, display[2]);
        if !open && !had_events {
            return None;
        }
        self.set_frame_io(display, seconds);
        let ui = self.context.frame();
        if !open {
            // Consume the input without producing anything to draw.
            self.context.end_frame();
            return None;
        }
        let mut shadow_size = renderer.shadow_size();
        let mut clouds = renderer.cloud_quality();
        ui.window("Settings")
            .position([12.0, 56.0], Condition::FirstUseEver)
            .size([390.0, 350.0], Condition::FirstUseEver)
            .flags(WindowFlags::NO_COLLAPSE)
            .build(|| {
                let _width = ui.push_item_width(198.0);
                if let Some(_tabs) = ui.tab_bar("Settings sections") {
                    if let Some(_scene) = ui.tab_item("Scene") {
                        scene_settings(ui, animation, camera, &mut shadow_size, &mut self.max_fps);
                        if self.shadow_resize_failed {
                            ui.text_wrapped("Could not allocate the selected shadow map.");
                        }
                    }
                    if let Some(_clouds) = ui.tab_item("Clouds") {
                        cloud_settings(ui, &mut clouds);
                        if self.cloud_resize_failed {
                            ui.text_wrapped("Could not allocate the selected cloud resolution.");
                        }
                    }
                    if let Some(_grass) = ui.tab_item("Grass") {
                        if let Some(grass) = renderer.grass_settings() {
                            grass_settings(ui, grass);
                        } else {
                            ui.text_disabled("Grass rendering is disabled");
                        }
                    }
                    if let Some(_god_rays) = ui.tab_item("God rays") {
                        sun_shaft_settings(ui, renderer.sun_shaft_quality());
                    }
                }
            });
        if shadow_size != renderer.shadow_size() {
            let result = unsafe { renderer.set_shadow_size(shadow_size) };
            self.shadow_resize_failed = result.is_err();
            if let Err(error) = result {
                eprintln!("Shadow map resize failed: {error}");
            }
        }
        if clouds != renderer.cloud_quality() {
            let result = unsafe { renderer.set_cloud_quality(clouds) };
            self.cloud_resize_failed = result.is_err();
            if let Err(error) = result {
                eprintln!("Cloud target resize failed: {error}");
            }
        }
        Some(self.context.render(renderer.overlay_consumer()))
    }
}

// Every format here is a literal or a plain clock reading.
fn numeric<'a, T: DataTypeKind>(format: impl Into<Cow<'a, str>>) -> NumericFormat<'a, T> {
    NumericFormat::new(format).expect("valid slider format")
}

fn cloud_settings(ui: &Ui, clouds: &mut CloudQuality) {
    ui.text("Sky resolution");
    if ui.is_item_hovered() {
        ui.tooltip_text(
            "Fraction of the screen width and height. Higher values sharpen cloud edges.",
        );
    }
    for (index, (label, divisor)) in [("1/8", 8), ("1/4", 4), ("1/2", 2), ("Full", 1)]
        .into_iter()
        .enumerate()
    {
        if index > 0 {
            ui.same_line();
        }
        if ui.radio_button(label, clouds.resolution_divisor == divisor) {
            clouds.resolution_divisor = divisor;
        }
    }
    ui.slider_config("Ray samples", 12, 128)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .build(&mut clouds.view_steps);
    if ui.is_item_hovered() {
        ui.tooltip_text("More samples resolve finer shapes in the sky and reflected clouds.");
    }
    ui.slider_config("Lighting samples", 0, 8)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .build(&mut clouds.light_steps);
    if ui.is_item_hovered() {
        ui.tooltip_text("Samples toward the sun. Set to 0 to skip shading within clouds.");
    }
    ui.slider_config("Cloud shadow samples", 0, 48)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .build(&mut clouds.shadow_steps);
    if ui.is_item_hovered() {
        ui.tooltip_text("Samples for cloud shadows on land and water. Set to 0 to disable them.");
    }
    if ui.button("Reset cloud settings") {
        *clouds = CloudQuality::default();
    }
}

fn sun_shaft_settings(ui: &Ui, quality: &mut SunShaftQuality) {
    ui.slider_config("Radial samples", 0, SunShaftQuality::MAX_RADIAL_SAMPLES)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .build(&mut quality.radial_samples);
    if ui.is_item_hovered() {
        ui.tooltip_text(
            "More samples resolve smaller openings in clouds and terrain at a higher GPU cost. Set to 0 to disable god rays.",
        );
    }
    ui.slider_config("Edge refinement", 0, SunShaftQuality::MAX_EDGE_REFINEMENT)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .build(&mut quality.edge_refinement);
    if ui.is_item_hovered() {
        ui.tooltip_text(
            "More steps smooth shafts near silhouettes at a higher GPU cost. Set to 0 for a linear edge estimate.",
        );
    }
    if ui.button("Reset god rays settings") {
        *quality = SunShaftQuality::default();
    }
}

fn scene_settings(
    ui: &Ui,
    animation: &mut Animation,
    camera: &mut Camera,
    shadow_size: &mut u32,
    max_fps: &mut u32,
) {
    ui.text("Atmosphere");
    ui.separator();
    let mut minutes = animation.day_minutes() as i32;
    let time = format!("{:02}:{:02}", minutes / 60, minutes % 60);
    if ui
        .slider_config("Time of day", 0, 1439)
        .flags(SliderFlags::NO_INPUT)
        .display_format(numeric(time))
        .build(&mut minutes)
    {
        animation.set_day_minutes(f64::from(minutes));
    }
    ui.checkbox("Animate time of day", animation.time_of_day_running());
    ui.spacing();
    ui.text("Rendering");
    ui.separator();
    ui.slider_config("Max FPS", MIN_FPS_LIMIT, MAX_FPS_LIMIT)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(numeric("%u FPS"))
        .build(max_fps);
    let mut scene_km = camera.draw_distance / 1000.0;
    if ui
        .slider_config("Scene draw distance", 0.1, 18.0)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(numeric("%.2f km"))
        .build(&mut scene_km)
    {
        camera.draw_distance = scene_km * 1000.0;
    }
    let mut choice = SHADOW_MAP_SIZES
        .iter()
        .position(|&(size, _)| size == *shadow_size)
        .unwrap();
    let resolutions = SHADOW_MAP_SIZES.map(|(_, label)| label);
    if ui.combo_simple_string("Shadow map size", &mut choice, &resolutions) {
        *shadow_size = SHADOW_MAP_SIZES[choice].0;
    }
    ui.spacing();
    ui.text("Camera");
    ui.separator();
    ui.slider_config("Camera speed", 1.0, 500.0)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(numeric("%.0f km/h"))
        .build(&mut camera.speed_kmh);
}

fn grass_settings(ui: &Ui, grass: &mut GrassSettings) {
    ui.slider_config("Grass density", 0, MAX_DENSITY_PERCENT)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(numeric("%u%%"))
        .build(&mut grass.density_percent);
    ui.slider_config("Grass height", 10, 300)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(numeric("%u%%"))
        .build(&mut grass.height_percent);
    ui.color_edit3("Grass color", &mut grass.color);
    ui.slider_config("Grass draw distance", MIN_DRAW_DISTANCE, MAX_DRAW_DISTANCE)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(numeric("%.0f m"))
        .build(&mut grass.draw_distance);
    if ui.is_item_hovered() {
        ui.tooltip_text("Caps all grass geometry distances.");
    }
    ui.spacing();
    ui.text("LOD end distances");
    ui.separator();
    for (level, mut end) in grass.lod_ends().into_iter().enumerate() {
        let [min, max] = grass.lod_end_bounds(level);
        if ui
            .slider_config(format!("LOD {level}"), min, max)
            .flags(SliderFlags::ALWAYS_CLAMP)
            .display_format(numeric("%.0f m"))
            .build(&mut end)
        {
            grass.set_lod_end(level, end);
        }
    }
}
