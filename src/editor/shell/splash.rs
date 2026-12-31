//! The splash screen: a window of its own with the icon and the name of the program, over
//! the main window while the editor builds it, then faded out. It has a thread of its own,
//! so that it lives on while the others are busy.

use std::{
    ffi::c_void,
    io::Cursor,
    mem::size_of,
    ptr,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::{BOOL, COLORREF, HWND, POINT, RECT, SIZE},
        Graphics::{
            Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK},
            Gdi::*,
        },
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

const TITLE: &str = "Rustgine Editor";
const FADE: Duration = Duration::from_secs(2);
/// Between two steps of the fade, and two looks at the messages of the window.
const STEP: Duration = Duration::from_millis(15);

// The sizes of the card and of what it holds, at 96 dots per inch.
const CARD: [f32; 2] = [400.0, 260.0];
const CORNER: f32 = 12.0;
const ICON_TOP: f32 = 34.0;
const ICON_SIDE: f32 = 128.0;
const TITLE_TOP: f32 = 182.0;
const TITLE_HEIGHT: f32 = 34.0;

// Red, green and blue.
const FILL: [f32; 3] = [24.0, 24.0, 27.0];
const BORDER: [f32; 3] = [58.0, 58.0, 64.0];
const TEXT: [u32; 3] = [236, 236, 240];

/// The icon of the program, as `build.rs` puts it in.
const ICO: &[u8] = include_bytes!("../../../assets/app/rustgine.ico");

/// The splash screen, from the moment it shows until it is told to fade. Dropping it
/// before that closes it at once.
pub struct Splash {
    fade: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Splash {
    pub fn show() -> Self {
        let (fade, asked) = mpsc::channel();
        let thread = thread::spawn(move || {
            // The editor opens without it.
            if let Err(error) = unsafe { run(&asked) } {
                eprintln!("The splash screen could not show: {error}");
            }
        });
        Self {
            fade: Some(fade),
            thread: Some(thread),
        }
    }

    /// Fades it out. It then closes by itself.
    pub fn fade(mut self) {
        if let Some(fade) = self.fade.take() {
            let _ = fade.send(());
        }
        self.thread = None;
    }
}

impl Drop for Splash {
    fn drop(&mut self) {
        self.fade = None;
        // A message box that follows has to be seen.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Keeps a window off the screen, or lets it show. Unlike a hidden window, a cloaked one
/// goes on drawing, so that it is whole when it appears.
pub unsafe fn cloak(hwnd: HWND, cloaked: bool) {
    let value = BOOL::from(cloaked);
    // A window that stays in sight behind the splash screen does no harm.
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_CLOAK,
        ptr::from_ref(&value).cast(),
        size_of::<BOOL>() as u32,
    );
}

/// The thread of the splash screen.
unsafe fn run(asked: &Receiver<()>) -> Result<()> {
    let window = open()?;
    let shown = hold(window, asked);
    let _ = DestroyWindow(window);
    shown
}

/// Shows the card until it is asked to fade, and fades it.
unsafe fn hold(window: HWND, asked: &Receiver<()>) -> Result<()> {
    paint(window)?;
    loop {
        pump();
        match asked.recv_timeout(STEP) {
            Ok(()) => break,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
    // The editor under it takes the mouse while it fades.
    let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
    SetWindowLongPtrW(window, GWL_EXSTYLE, style | WS_EX_TRANSPARENT.0 as isize);
    let started = Instant::now();
    loop {
        pump();
        let left = 1.0 - started.elapsed().as_secs_f32() / FADE.as_secs_f32();
        if left <= 0.0 {
            return Ok(());
        }
        let blend = blend((left * 255.0).round() as u8);
        UpdateLayeredWindow(
            window,
            None,
            None,
            None,
            None,
            None,
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )?;
        thread::sleep(STEP);
    }
}

unsafe fn pump() {
    let mut message = MSG::default();
    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
        DispatchMessageW(&message);
    }
}

fn blend(alpha: u8) -> BLENDFUNCTION {
    BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    }
}

/// The middle of the screen that the mouse is on, without its taskbar.
unsafe fn middle() -> POINT {
    let mut mouse = POINT::default();
    let _ = GetCursorPos(&mut mouse);
    let mut screen = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ = GetMonitorInfoW(
        MonitorFromPoint(mouse, MONITOR_DEFAULTTOPRIMARY),
        &mut screen,
    );
    let work = screen.rcWork;
    POINT {
        x: (work.left + work.right) / 2,
        y: (work.top + work.bottom) / 2,
    }
}

/// A window without a frame, above the others and out of the taskbar, which shows
/// nothing until it is painted.
unsafe fn open() -> Result<HWND> {
    let at = middle();
    CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        w!("STATIC"),
        w!("Rustgine Editor"),
        WS_POPUP,
        at.x,
        at.y,
        1,
        1,
        None,
        None,
        None,
        None,
    )
}

/// Draws the card and shows the window with it.
unsafe fn paint(window: HWND) -> Result<()> {
    let scale = GetDpiForWindow(window).max(96) as f32 / 96.0;
    let size = CARD.map(|side| (side * scale).round() as i32);
    let middle = middle();
    let corner = POINT {
        x: middle.x - size[0] / 2,
        y: middle.y - size[1] / 2,
    };

    let dc = CreateCompatibleDC(None);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size[0],
            // From the top.
            biHeight: -size[1],
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = ptr::null_mut();
    let bitmap = match CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) {
        Ok(bitmap) => bitmap,
        Err(error) => {
            let _ = DeleteDC(dc);
            return Err(error);
        }
    };
    let before = SelectObject(dc, bitmap);
    // Blue, green, red and alpha.
    let pixels =
        std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), (size[0] * size[1]) as usize);
    background(pixels, size, scale);
    icon(pixels, size, scale);
    title(dc, size, scale);
    // GDI draws late, and leaves no alpha where it writes.
    let _ = GdiFlush();
    round(pixels, size, scale);

    let extent = SIZE {
        cx: size[0],
        cy: size[1],
    };
    let drawn = UpdateLayeredWindow(
        window,
        None,
        Some(&corner),
        Some(&extent),
        dc,
        Some(&POINT::default()),
        COLORREF(0),
        Some(&blend(255)),
        ULW_ALPHA,
    );
    SelectObject(dc, before);
    let _ = DeleteObject(bitmap);
    let _ = DeleteDC(dc);
    drawn?;
    let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
    Ok(())
}

/// How far the middle of the pixel `at` is outside the rounded card, in pixels. Negative
/// inside.
fn outside(at: [i32; 2], size: [i32; 2], radius: f32) -> f32 {
    let [x, y] = [0, 1].map(|axis| {
        let half = size[axis] as f32 / 2.0;
        (at[axis] as f32 + 0.5 - half).abs() - (half - radius)
    });
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - radius
}

/// The fill of the card and the line around it.
fn background(pixels: &mut [[u8; 4]], size: [i32; 2], scale: f32) {
    let width = size[0] as usize;
    for (index, pixel) in pixels.iter_mut().enumerate() {
        let at = [(index % width) as i32, (index / width) as i32];
        let line = (outside(at, size, CORNER * scale) + scale.round() + 0.5).clamp(0.0, 1.0);
        let [red, green, blue] = [0, 1, 2].map(|c| (FILL[c] + (BORDER[c] - FILL[c]) * line) as u8);
        *pixel = [blue, green, red, 255];
    }
}

/// Cuts the corners: alpha follows the shape, and the colours are multiplied by it, as a
/// layered window wants them.
fn round(pixels: &mut [[u8; 4]], size: [i32; 2], scale: f32) {
    let width = size[0] as usize;
    for (index, pixel) in pixels.iter_mut().enumerate() {
        let at = [(index % width) as i32, (index / width) as i32];
        let cover = (0.5 - outside(at, size, CORNER * scale)).clamp(0.0, 1.0);
        for channel in &mut pixel[..3] {
            *channel = (f32::from(*channel) * cover).round() as u8;
        }
        pixel[3] = (cover * 255.0).round() as u8;
    }
}

/// The largest picture of the icon, in red, green, blue and alpha, and its side.
fn largest_icon() -> Option<(Vec<u8>, usize)> {
    let word = |at: usize| Some(u32::from_le_bytes(ICO.get(at..at + 4)?.try_into().ok()?) as usize);
    // Six bytes of header, the last two of which count the pictures, then sixteen bytes
    // for each. A side of 0 stands for 256.
    let count = usize::from(u16::from_le_bytes([*ICO.get(4)?, *ICO.get(5)?]));
    let entry = (0..count)
        .map(|index| 6 + 16 * index)
        .find(|&entry| ICO.get(entry) == Some(&0))?;
    let (length, offset) = (word(entry + 8)?, word(entry + 12)?);
    let file = ICO.get(offset..offset + length)?;
    let mut reader = png::Decoder::new(Cursor::new(file)).read_info().ok()?;
    let mut picture = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut picture).ok()?;
    let rgba = frame.color_type == png::ColorType::Rgba && frame.bit_depth == png::BitDepth::Eight;
    (rgba && frame.width == frame.height).then_some((picture, frame.width as usize))
}

/// Lays the icon over the card, each of its pixels the mean of those that it covers in the
/// picture.
fn icon(pixels: &mut [[u8; 4]], size: [i32; 2], scale: f32) {
    let Some((picture, side)) = largest_icon() else {
        return;
    };
    // Never larger than the picture.
    let wide = ((ICON_SIDE * scale).round() as usize).min(side);
    let left = (size[0] as usize - wide) / 2;
    let top = (ICON_TOP * scale).round() as usize;
    let step = side as f32 / wide as f32;
    // The pixels of the picture under one of the icon, along an axis, and how much of each.
    let under = |at: usize| {
        let (from, to) = (at as f32 * step, (at + 1) as f32 * step);
        (from as usize..(to.ceil() as usize).min(side)).map(move |source| {
            (
                source,
                to.min(source as f32 + 1.0) - from.max(source as f32),
            )
        })
    };
    for y in 0..wide {
        for x in 0..wide {
            // Red, green and blue multiplied by alpha, then alpha, from 0 to 1.
            let mut mean = [0.0f32; 4];
            for (row, tall) in under(y) {
                for (column, broad) in under(x) {
                    let source = &picture[(row * side + column) * 4..][..4];
                    let alpha = f32::from(source[3]) / 255.0;
                    let weight = tall * broad / (step * step);
                    for c in 0..3 {
                        mean[c] += f32::from(source[c]) * alpha * weight;
                    }
                    mean[3] += alpha * weight;
                }
            }
            let pixel = &mut pixels[(top + y) * size[0] as usize + left + x];
            for (c, channel) in [2, 1, 0].into_iter().zip(pixel.iter_mut()) {
                *channel = (mean[c] + f32::from(*channel) * (1.0 - mean[3])).round() as u8;
            }
        }
    }
}

/// Writes the name of the program under the icon.
unsafe fn title(dc: HDC, size: [i32; 2], scale: f32) {
    let font = CreateFontW(
        // The height of the letters, not of their line.
        -(26.0 * scale).round() as i32,
        0,
        0,
        0,
        FW_SEMIBOLD.0 as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET.0.into(),
        OUT_DEFAULT_PRECIS.0.into(),
        CLIP_DEFAULT_PRECIS.0.into(),
        // ClearType would leave colour fringes in a picture that is blended later.
        ANTIALIASED_QUALITY.0.into(),
        0,
        w!("Segoe UI"),
    );
    let before = SelectObject(dc, font);
    let [red, green, blue] = TEXT;
    SetTextColor(dc, COLORREF(red | green << 8 | blue << 16));
    SetBkMode(dc, TRANSPARENT);
    let mut text: Vec<u16> = TITLE.encode_utf16().collect();
    let top = (TITLE_TOP * scale).round() as i32;
    let mut line = RECT {
        left: 0,
        top,
        right: size[0],
        bottom: top + (TITLE_HEIGHT * scale).round() as i32,
    };
    DrawTextW(dc, &mut text, &mut line, DT_CENTER | DT_SINGLELINE);
    SelectObject(dc, before);
    let _ = DeleteObject(font);
}
