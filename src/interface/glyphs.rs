//! The letters of the text over the views: Windows draws each one once, into a
//! picture that the renderer keeps as a texture.

use std::collections::HashMap;
use windows::{
    core::w,
    Win32::{
        Foundation::{COLORREF, SIZE},
        Graphics::Gdi::*,
    },
};

/// The side of the picture, in pixels.
pub const ATLAS_SIDE: u32 = 1024;
/// The em of the font and the pitch of the lines, in interface units.
const FONT_SIZE: f32 = 14.0;
pub const LINE_HEIGHT: f32 = 19.0;
/// The clear pixels around a letter, for what sticks out of its advance.
const MARGIN: i32 = 2;
/// The opaque square in the corner of the picture, for what has no texture.
const OPAQUE: u32 = 4;

#[derive(Clone, Copy)]
pub struct Glyph {
    /// Its cell in the picture, in pixels: left, top, width, height.
    pub cell: [u32; 4],
    /// How far the next letter is, in pixels.
    pub advance: f32,
}

pub struct Glyphs {
    context: HDC,
    font: HFONT,
    scale: f32,
    height: i32,
    known: HashMap<char, Glyph>,
    /// Where the next letter goes.
    next: [u32; 2],
    /// The coverage of each pixel.
    pub pixels: Vec<u8>,
    /// The picture changed since the renderer last took it.
    pub changed: bool,
    full: bool,
}

impl Glyphs {
    pub fn new() -> Self {
        let mut glyphs = Self {
            context: unsafe { CreateCompatibleDC(None) },
            font: HFONT::default(),
            scale: 0.0,
            height: 0,
            known: HashMap::new(),
            next: [0; 2],
            pixels: Vec::new(),
            changed: false,
            full: false,
        };
        glyphs.clear();
        glyphs
    }

    fn clear(&mut self) {
        self.known.clear();
        self.pixels = vec![0; (ATLAS_SIDE * ATLAS_SIDE) as usize];
        for y in 0..OPAQUE {
            let start = (y * ATLAS_SIDE) as usize;
            self.pixels[start..start + OPAQUE as usize].fill(255);
        }
        self.next = [2 * OPAQUE, 0];
        self.changed = true;
        self.full = false;
    }

    /// Takes the letters again for another display scale, or once the picture is full.
    /// The letters that the last frame drew are gone then.
    pub fn begin(&mut self, scale: f32) {
        if self.scale != scale {
            self.scale = scale;
            unsafe { self.load_font() };
            self.clear();
        } else if self.full {
            self.clear();
        }
    }

    unsafe fn load_font(&mut self) {
        let font = CreateFontW(
            -(FONT_SIZE * self.scale).round() as i32,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0.into(),
            OUT_TT_PRECIS.0.into(),
            CLIP_DEFAULT_PRECIS.0.into(),
            ANTIALIASED_QUALITY.0.into(),
            0,
            w!("Segoe UI"),
        );
        SelectObject(self.context, font);
        if !self.font.is_invalid() {
            let _ = DeleteObject(self.font);
        }
        self.font = font;
        let mut metrics = TEXTMETRICW::default();
        let _ = GetTextMetricsW(self.context, &mut metrics);
        self.height = metrics.tmHeight;
    }

    /// The middle of the opaque square, as texture coordinates.
    pub fn opaque() -> [f32; 2] {
        [OPAQUE as f32 * 0.5 / ATLAS_SIDE as f32; 2]
    }

    /// The pixels from the edge of a cell to where its letter starts.
    pub fn margin() -> f32 {
        MARGIN as f32
    }

    pub fn get(&mut self, letter: char) -> Glyph {
        if let Some(&glyph) = self.known.get(&letter) {
            return glyph;
        }
        let glyph = unsafe { self.draw(letter) }.unwrap_or(Glyph {
            cell: [0; 4],
            advance: 0.0,
        });
        self.known.insert(letter, glyph);
        glyph
    }

    /// `None` if there is no room left for it, or if Windows cannot draw it.
    unsafe fn draw(&mut self, letter: char) -> Option<Glyph> {
        let mut units = [0; 2];
        let text = letter.encode_utf16(&mut units);
        let mut extent = SIZE::default();
        GetTextExtentPoint32W(self.context, text, &mut extent)
            .as_bool()
            .then_some(())?;
        let (width, height) = (extent.cx + 2 * MARGIN, self.height);
        let [mut x, mut y] = self.next;
        if x + width as u32 > ATLAS_SIDE {
            (x, y) = (0, y + height as u32 + 1);
        }
        if y + height as u32 > ATLAS_SIDE {
            self.full = true;
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: the first row is the top one.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap =
            CreateDIBSection(self.context, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let before = SelectObject(self.context, bitmap);
        SetBkMode(self.context, TRANSPARENT);
        SetTextColor(self.context, COLORREF(0x00FF_FFFF));
        let _ = TextOutW(self.context, MARGIN, 0, text);
        let _ = GdiFlush();
        let drawn = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), (width * height) as usize);
        for (row, line) in drawn.chunks_exact(width as usize).enumerate() {
            let start = ((y + row as u32) * ATLAS_SIDE + x) as usize;
            for (pixel, [_, green, ..]) in self.pixels[start..].iter_mut().zip(line) {
                *pixel = *green;
            }
        }
        SelectObject(self.context, before);
        let _ = DeleteObject(bitmap);
        self.changed = true;
        self.next = [x + width as u32 + 1, y];
        Some(Glyph {
            cell: [x, y, width as u32, height as u32],
            advance: extent.cx as f32,
        })
    }
}

impl Drop for Glyphs {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.context);
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font);
            }
        }
    }
}
