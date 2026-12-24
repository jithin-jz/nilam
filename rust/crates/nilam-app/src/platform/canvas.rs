//! Drawing: Direct2D and DirectWrite, in software, onto per-pixel-alpha windows.
//!
//! In software on purpose. A graphics card would bring its driver into the
//! process, which costs far more memory than a few near-static cards are worth.
#![expect(unsafe_code, reason = "Direct2D, DirectWrite and GDI are COM and FFI")]

use std::cell::{OnceCell, RefCell};
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{COLORREF, D2DERR_RECREATE_TARGET, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT,
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_PROPERTIES, D2D1_CAP_STYLE_ROUND,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_DEFAULT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1CreateFactory, ID2D1Brush, ID2D1DCRenderTarget, ID2D1Factory, ID2D1Geometry, ID2D1PathGeometry,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_RENDERING_MODE_GDI_CLASSIC, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteFactory5, IDWriteFontCollection, IDWriteRenderingParams,
    IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BitBlt,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, HBITMAP, HDC,
    HGDIOBJ, SRCCOPY, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ULW_ALPHA, UPDATELAYEREDWINDOWINFO, UpdateLayeredWindow, UpdateLayeredWindowIndirect,
};
use windows::core::{BOOL, Error, HSTRING, Interface as _, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use super::shape::{Shape, Step};

use super::display::size_of_u32;
use super::imaging::Picture;
use super::shadow::{self, Shadow};
use super::window::PaintRequest;

const IDENTITY: Matrix3x2 = Matrix3x2 {
    m11: 1.0,
    m12: 0.0,
    m21: 0.0,
    m22: 1.0,
    m31: 0.0,
    m32: 0.0,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(D2D1_COLOR_F);

impl Color {
    /// From `0xAARRGGBB`, the way the original's markup writes colours.
    pub const fn argb(argb: u32) -> Self {
        const fn part(argb: u32, shift: u32) -> f32 {
            #[expect(clippy::cast_precision_loss, reason = "0 to 255")]
            let part = (argb >> shift & 0xff) as f32 / 255.0;
            part
        }
        Self(D2D1_COLOR_F {
            r: part(argb, 16),
            g: part(argb, 8),
            b: part(argb, 0),
            a: part(argb, 24),
        })
    }

    /// The same with only so much of it there, from 0 to 1.
    pub fn faded(self, there: f32) -> Self {
        let Self(color) = self;
        Self(D2D1_COLOR_F {
            a: color.a * there,
            ..color
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Font {
    pub family: Family,
    pub size: f32,
    pub weight: Weight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Segoe UI.
    Text,
    /// Windows' own icon font: Segoe Fluent Icons, or MDL2 Assets before Windows 11.
    Icons,
    /// A face from the app's `fonts` folder, by its family name.
    Bundled(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Weight {
    Thin = 100,
    Regular = 400,
    SemiBold = 600,
}

/// One line of text, measured and ready to draw.
pub struct Line {
    layout: IDWriteTextLayout,
    pub width: f32,
    pub height: f32,
    pub lines: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub const fn new(left: f32, top: f32, width: f32, height: f32) -> Self {
        Self {
            left,
            top,
            width,
            height,
        }
    }

    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        (self.left..self.left + self.width).contains(&x) && (self.top..self.top + self.height).contains(&y)
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.left < other.left + other.width
            && other.left < self.left + self.width
            && self.top < other.top + other.height
            && other.top < self.top + self.height
    }

    /// From pixels to the units everything is drawn in.
    pub fn divided(self, by: f32) -> Self {
        Self::new(self.left / by, self.top / by, self.width / by, self.height / by)
    }

    /// Smaller by `by` on every side.
    pub fn inset(self, by: f32) -> Self {
        Self::new(
            self.left + by,
            self.top + by,
            self.width - 2.0 * by,
            self.height - 2.0 * by,
        )
    }

    /// Grown to whole pixels.
    #[expect(clippy::cast_precision_loss, reason = "a place on a card")]
    fn on_pixels(self, scale: f32) -> Self {
        let at = self.pixels(scale);
        let (width, height) = (at.right - at.left, at.bottom - at.top);
        Self::new(
            at.left as f32 / scale,
            at.top as f32 / scale,
            width as f32 / scale,
            height as f32 / scale,
        )
    }

    /// The whole pixels this touches.
    #[expect(clippy::cast_possible_truncation, reason = "a place on a card")]
    pub fn pixels(self, scale: f32) -> RECT {
        RECT {
            left: (self.left * scale).floor() as i32,
            top: (self.top * scale).floor() as i32,
            right: ((self.left + self.width) * scale).ceil() as i32,
            bottom: ((self.top + self.height) * scale).ceil() as i32,
        }
    }

    fn rect(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.left,
            top: self.top,
            right: self.left + self.width,
            bottom: self.top + self.height,
        }
    }
}

impl From<RECT> for Area {
    #[expect(clippy::cast_precision_loss, reason = "a place in a window")]
    fn from(r: RECT) -> Self {
        Self::new(
            r.left as f32,
            r.top as f32,
            (r.right - r.left) as f32,
            (r.bottom - r.top) as f32,
        )
    }
}

/// What a line is drawn with.
#[derive(Clone, Copy, Debug)]
pub enum Ink {
    Solid(Color),
    /// From one colour at `left` to the other at `right`.
    Across {
        from: Color,
        to: Color,
        left: f32,
        right: f32,
    },
}

/// Where a card paints itself. Units are device-independent pixels from the
/// window's top left corner.
pub struct Canvas<'a> {
    target: &'a ID2D1DCRenderTarget,
    text: &'a Text,
    part: Option<Area>,
}

impl Canvas<'_> {
    /// Whether anything painted here will be seen. A card may leave out what
    /// will not.
    pub fn shows(&self, area: Area) -> bool {
        self.part.is_none_or(|part| part.overlaps(area))
    }

    pub(super) fn target(&self) -> &ID2D1DCRenderTarget {
        self.target
    }

    pub fn fill_rounded(&self, area: Area, radius: f32, color: Color) -> Result<()> {
        self.fill_oval_corners(area, (radius, radius), color)
    }

    /// Corners that are not round, as on a shape that was squashed.
    pub fn fill_oval_corners(&self, area: Area, radii: (f32, f32), color: Color) -> Result<()> {
        let (brush, shape) = (self.brush(color)?, rounded(area, radii));
        // SAFETY: the shape and the brush outlive the call.
        unsafe { self.target.FillRoundedRectangle(&raw const shape, &brush) };
        Ok(())
    }

    /// The middle of the stroke runs along the area's edge.
    pub fn stroke_rounded(&self, area: Area, radius: f32, width: f32, color: Color) -> Result<()> {
        let (brush, shape) = (self.brush(color)?, rounded(area, (radius, radius)));
        // SAFETY: as above; no stroke style is a solid line.
        unsafe {
            self.target
                .DrawRoundedRectangle(&raw const shape, &brush, width, None);
        };
        Ok(())
    }

    /// Fills a rounded square with a picture made for exactly its size.
    pub fn picture(&self, picture: &Picture, area: Area, radius: f32) -> Result<()> {
        let side = picture.side();
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let shape = rounded(area, (radius, radius));
        // SAFETY: a picture holds `side` rows of `side` pixels, four bytes each,
        // and Direct2D copies them before returning.
        unsafe {
            let pixel_size = D2D_SIZE_U {
                width: side,
                height: side,
            };
            let pixels = picture.pixels().as_ptr().cast();
            let bitmap =
                self.target
                    .CreateBitmap(pixel_size, Some(pixels), side * 4, &raw const properties)?;
            let brush = self.target.CreateBitmapBrush(&bitmap, None, None)?;
            #[expect(clippy::cast_precision_loss, reason = "a few hundred pixels")]
            let scale = area.width / side as f32;
            brush.SetTransform(&Matrix3x2 {
                m11: scale,
                m12: 0.0,
                m21: 0.0,
                m22: scale,
                m31: area.left,
                m32: area.top,
            });
            self.target.FillRoundedRectangle(&raw const shape, &brush);
        }
        Ok(())
    }

    /// A line through the points, with round ends.
    pub fn path(&self, start: Vector2, points: &[Vector2], width: f32, ink: Ink) -> Result<()> {
        let brush: ID2D1Brush = match ink {
            Ink::Solid(color) => self.brush(color)?.cast()?,
            Ink::Across {
                from,
                to,
                left,
                right,
            } => {
                let stops = [(0.0, from), (1.0, to)]
                    .map(|(position, Color(color))| D2D1_GRADIENT_STOP { position, color });
                let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { x: left, y: 0.0 },
                    endPoint: Vector2 { x: right, y: 0.0 },
                };
                // SAFETY: the stops and the line outlive the calls.
                unsafe {
                    let stops = self.target.CreateGradientStopCollection(
                        &stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    )?;
                    self.target
                        .CreateLinearGradientBrush(&raw const line, None, &stops)?
                        .cast()?
                }
            }
        };
        let ends = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            miterLimit: 10.0,
            ..Default::default()
        };
        // SAFETY: the figure is begun and ended before the sink is closed, and
        // everything passed by reference outlives its call.
        unsafe {
            let factory = self.target.GetFactory()?;
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLines(points);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            let style = factory.CreateStrokeStyle(&raw const ends, None)?;
            self.target.DrawGeometry(&path, &brush, width, &style);
        }
        Ok(())
    }

    /// Fills a shape. Where it overlaps itself there is a hole.
    pub fn fill(&self, shape: &Shape, color: Color) -> Result<()> {
        let (brush, geometry) = (self.brush(color)?, self.geometry(shape)?);
        // SAFETY: the geometry and the brush outlive the call.
        unsafe { self.target.FillGeometry(&geometry, &brush, None) };
        Ok(())
    }

    /// The middle of the stroke runs along the shape's edge.
    pub fn outline(&self, shape: &Shape, width: f32, color: Color) -> Result<()> {
        let (brush, geometry) = (self.brush(color)?, self.geometry(shape)?);
        // SAFETY: as above; no stroke style is a solid line.
        unsafe { self.target.DrawGeometry(&geometry, &brush, width, None) };
        Ok(())
    }

    fn geometry(&self, shape: &Shape) -> Result<ID2D1PathGeometry> {
        // SAFETY: every figure is ended before the next begins and before the sink
        // is closed; the points outlive the calls they are passed to.
        unsafe {
            let geometry = self.target.GetFactory()?.CreatePathGeometry()?;
            let sink = geometry.Open()?;
            let mut open = false;
            for step in &shape.0 {
                match *step {
                    Step::Move(to) => {
                        if std::mem::replace(&mut open, true) {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(to, D2D1_FIGURE_BEGIN_FILLED);
                    }
                    Step::Line(to) if open => sink.AddLine(to),
                    Step::Curve([point1, point2, point3]) if open => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1,
                        point2,
                        point3,
                    }),
                    Step::Close if std::mem::take(&mut open) => sink.EndFigure(D2D1_FIGURE_END_CLOSED),
                    // Not without a figure, which `Shape::parse` sees to.
                    Step::Line(_) | Step::Curve(_) | Step::Close => {}
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            Ok(geometry)
        }
    }

    /// Runs `draw` with everything it draws moved, turned or scaled.
    pub fn moved(&self, by: &Matrix3x2, draw: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        let mut before = IDENTITY;
        // SAFETY: the matrices are locals, and the old one is put back whatever
        // `draw` returns.
        unsafe {
            self.target.GetTransform(&raw mut before);
            let moved = *by * before;
            self.target.SetTransform(&raw const moved);
            let drawn = draw(self);
            self.target.SetTransform(&raw const before);
            drawn
        }
    }

    /// Runs `draw` with everything outside the shape cut off. The shape itself is
    /// moved by `at`.
    pub fn within(
        &self,
        shape: &Shape,
        at: &Matrix3x2,
        draw: impl FnOnce(&Self) -> Result<()>,
    ) -> Result<()> {
        const ANYWHERE: D2D_RECT_F = D2D_RECT_F {
            left: f32::MIN,
            top: f32::MIN,
            right: f32::MAX,
            bottom: f32::MAX,
        };
        let mask: ID2D1Geometry = self.geometry(shape)?.cast()?;
        let mut layer = D2D1_LAYER_PARAMETERS {
            contentBounds: ANYWHERE,
            geometricMask: ManuallyDrop::new(Some(mask)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: *at,
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        // SAFETY: the parameters outlive the calls, the layer is taken off again
        // whatever `draw` returns, and the mask is let go of once.
        unsafe {
            self.target.PushLayer(&raw const layer, None);
            let drawn = draw(self);
            self.target.PopLayer();
            ManuallyDrop::drop(&mut layer.geometricMask);
            drawn
        }
    }

    /// Runs `draw` with everything outside `area` cut off.
    pub fn clipped(&self, area: Area, draw: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        // SAFETY: the rectangle outlives the call, and the clip is taken off
        // again whatever `draw` returns.
        unsafe {
            self.target
                .PushAxisAlignedClip(&area.rect(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let drawn = draw(self);
            self.target.PopAxisAlignedClip();
            drawn
        }
    }

    /// Draws text that others lay out as [`Painter::opaque`] windows have theirs.
    pub fn with_sharp_text(&self, draw: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        let params = self.text.sharp()?;
        // SAFETY: the target keeps its own reference for as long as it needs it.
        unsafe { self.target.SetTextRenderingParams(&params) };
        let drawn = draw(self);
        // SAFETY: as above; without any, the target goes by the user's settings.
        unsafe { self.target.SetTextRenderingParams(None) };
        drawn
    }

    pub fn line(&self, text: &str, font: Font) -> Result<Line> {
        self.text.line(text, font, f32::MAX, Wrapping::Never)
    }

    /// Ends in an ellipsis if the text is wider than `width`.
    pub fn line_within(&self, text: &str, font: Font, width: f32) -> Result<Line> {
        self.text.line(text, font, width, Wrapping::Never)
    }

    /// As many lines as it takes. Its height is that of all of them.
    pub fn paragraph(&self, text: &str, font: Font, width: f32) -> Result<Line> {
        self.text.line(text, font, width, Wrapping::Words)
    }

    /// Whether the app's `fonts` folder has this face, with this letter in it.
    pub fn bundled_has(&self, family: &str, letter: char) -> bool {
        self.text.bundled_has(family, letter).unwrap_or(false)
    }

    pub fn draw(&self, line: &Line, x: f32, y: f32, color: Color) -> Result<()> {
        let brush = self.brush(color)?;
        // SAFETY: the layout and the brush outlive the call.
        unsafe {
            self.target.DrawTextLayout(
                Vector2 { x, y },
                &line.layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    fn brush(&self, color: Color) -> Result<ID2D1SolidColorBrush> {
        // SAFETY: the colour outlives the call.
        unsafe { self.target.CreateSolidColorBrush(&raw const color.0, None) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wrapping {
    Never,
    Words,
}

impl Font {
    /// Larger letters look better where they belong than on whole pixels.
    fn is_small(&self) -> bool {
        self.size < 20.0
    }
}

fn rounded(area: Area, (x, y): (f32, f32)) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: area.rect(),
        radiusX: x,
        radiusY: y,
    }
}

struct Text {
    factory: IDWriteFactory5,
    /// Letters on whole pixels, as Windows' own dialogs have them. For windows
    /// that are not transparent, where they can also have coloured edges.
    on_grid: Option<f32>,
    /// There are a handful of fonts, each used on every repaint.
    formats: RefCell<Vec<(Font, IDWriteTextFormat)>>,
    fonts_folder: Option<PathBuf>,
    bundled: OnceCell<Option<IDWriteFontCollection>>,
}

impl Text {
    fn format(&self, font: Font) -> Result<IDWriteTextFormat> {
        if let Some((_, format)) = self.formats.borrow().iter().find(|(f, _)| *f == font) {
            return Ok(format.clone());
        }
        let (family, collection) = match font.family {
            Family::Text => ("Segoe UI", None),
            Family::Icons if self.is_installed(w!("Segoe Fluent Icons")) => ("Segoe Fluent Icons", None),
            Family::Icons => ("Segoe MDL2 Assets", None),
            Family::Bundled(name) => (name, self.bundled()),
        };
        // SAFETY: the strings outlive the calls; no collection means the system's.
        let format = unsafe {
            let format = self.factory.CreateTextFormat(
                &HSTRING::from(family),
                collection,
                DWRITE_FONT_WEIGHT(font.weight as i32),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font.size,
                w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let ellipsis = self.factory.CreateEllipsisTrimmingSign(&format)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            format.SetTrimming(&raw const trimming, &ellipsis)?;
            format
        };
        self.formats.borrow_mut().push((font, format.clone()));
        Ok(format)
    }

    fn line(&self, text: &str, font: Font, width: f32, wrapping: Wrapping) -> Result<Line> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        let format = self.format(font)?;
        // SAFETY: DirectWrite copies the text; the metrics are writable.
        let layout = unsafe {
            let layout = match self.on_grid {
                Some(scale) if font.is_small() => self.factory.CreateGdiCompatibleTextLayout(
                    &units,
                    &format,
                    width,
                    f32::MAX,
                    scale,
                    None,
                    false,
                )?,
                _ => self.factory.CreateTextLayout(&units, &format, width, f32::MAX)?,
            };
            if wrapping == Wrapping::Words {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            }
            layout.GetMetrics(&raw mut metrics)?;
            layout
        };
        Ok(Line {
            layout,
            width: metrics.widthIncludingTrailingWhitespace,
            height: metrics.height,
            lines: metrics.lineCount as usize,
        })
    }

    /// The user's settings, with every letter on whole pixels.
    fn sharp(&self) -> Result<IDWriteRenderingParams> {
        // SAFETY: plain calls; the numbers come from Windows.
        unsafe {
            let user = self.factory.CreateRenderingParams()?;
            let factory: &IDWriteFactory = &self.factory;
            factory.CreateCustomRenderingParams(
                user.GetGamma(),
                user.GetEnhancedContrast(),
                user.GetClearTypeLevel(),
                user.GetPixelGeometry(),
                DWRITE_RENDERING_MODE_GDI_CLASSIC,
            )
        }
    }

    fn is_installed(&self, family: PCWSTR) -> bool {
        let (mut fonts, mut index, mut exists) = (None, 0, BOOL::default());
        // SAFETY: every out value is a local, and the name ends in a zero.
        unsafe {
            let _ = self.factory.GetSystemFontCollection(false, &raw mut fonts, false);
            if let Some(fonts) = fonts {
                let _ = fonts.FindFamilyName(family, &raw mut index, &raw mut exists);
            }
        }
        exists.as_bool()
    }

    /// The faces in the `fonts` folder, loaded from their files: nothing has to
    /// be installed. `None` when there are none, or none that can be read.
    fn bundled(&self) -> Option<&IDWriteFontCollection> {
        self.bundled
            .get_or_init(|| {
                self.fonts_folder
                    .as_deref()
                    .and_then(|folder| self.load(folder).ok())
            })
            .as_ref()
    }

    fn load(&self, folder: &Path) -> Result<IDWriteFontCollection> {
        // SAFETY: plain calls; the path outlives the one that reads it.
        unsafe {
            let builder = self.factory.CreateFontSetBuilder()?;
            for file in std::fs::read_dir(folder)?.flatten() {
                let path = file.path();
                let is_font = path.extension().is_some_and(|extension| {
                    ["ttf", "otf", "ttc"]
                        .iter()
                        .any(|known| extension.eq_ignore_ascii_case(known))
                });
                if is_font {
                    let file = self
                        .factory
                        .CreateFontFileReference(&HSTRING::from(&*path), None)?;
                    // One damaged file should not cost the others.
                    let _ = builder.AddFontFile(&file);
                }
            }
            let fonts = self
                .factory
                .CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?;
            fonts.cast()
        }
    }

    fn bundled_has(&self, family: &str, letter: char) -> Result<bool> {
        let Some(fonts) = self.bundled() else {
            return Ok(false);
        };
        let (mut index, mut exists) = (0, BOOL::default());
        // SAFETY: every out value is a local, and the name outlives the call.
        unsafe {
            fonts.FindFamilyName(&HSTRING::from(family), &raw mut index, &raw mut exists)?;
            Ok(exists.as_bool()
                && fonts
                    .GetFontFamily(index)?
                    .GetFont(0)?
                    .HasCharacter(u32::from(letter))?
                    .as_bool())
        }
    }
}

/// A memory bitmap Windows can blend onto the screen.
struct Bitmap {
    dc: HDC,
    handle: HBITMAP,
    previous: HGDIOBJ,
    size: SIZE,
    bits: *mut u8,
}

impl Bitmap {
    fn new(size: SIZE) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of_u32::<BITMAPINFOHEADER>(),
                biWidth: size.cx,
                biHeight: -size.cy, // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: the header describes a plain 32-bit bitmap, the DC is this
        // value's own, and both are released in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(Error::from_thread());
            }
            match CreateDIBSection(None, &raw const info, DIB_RGB_COLORS, &raw mut bits, None, 0) {
                Ok(bitmap) => Ok(Self {
                    dc,
                    handle: bitmap,
                    previous: SelectObject(dc, bitmap.into()),
                    size,
                    bits: bits.cast(),
                }),
                Err(error) => {
                    let _ = DeleteDC(dc);
                    Err(error)
                }
            }
        }
    }
}

impl Bitmap {
    /// The pixels, row after row, once everything drawn so far has landed.
    fn pixels(&mut self) -> &mut [u8] {
        let (width, height) = (self.size.cx.unsigned_abs(), self.size.cy.unsigned_abs());
        // SAFETY: the section is this many 32-bit pixels large and lives as long
        // as this value, which is borrowed for as long as the slice is.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, width as usize * height as usize * 4)
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: created together in `new`, and used by nothing else. The
        // bitmap has to leave the DC before it can be deleted.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.handle.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Paints windows. One bitmap, as large as the largest card, serves them all:
/// Windows keeps its own copy of what each window shows.
pub struct Painter {
    factory: ID2D1Factory,
    text: Text,
    target: Option<ID2D1DCRenderTarget>,
    bitmap: Option<Bitmap>,
    scale: f32,
}

impl Painter {
    /// For windows of which every pixel is painted. See [`Painter::paint_opaque`].
    pub fn opaque(scale: f64) -> Result<Self> {
        let mut painter = Self::new(scale, None)?;
        painter.text.on_grid = Some(painter.scale);
        Ok(painter)
    }

    /// `fonts_folder` holds the faces that come with the app.
    pub fn new(scale: f64, fonts_folder: Option<PathBuf>) -> Result<Self> {
        // SAFETY: plain factory creation; both are used on this thread only.
        let (factory, dwrite) = unsafe {
            (
                D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                DWriteCreateFactory::<IDWriteFactory5>(DWRITE_FACTORY_TYPE_SHARED)?,
            )
        };
        #[expect(clippy::cast_possible_truncation, reason = "a display scale, 1 to 5")]
        let scale = scale as f32;
        let text = Text {
            factory: dwrite,
            on_grid: None,
            formats: RefCell::default(),
            fonts_folder,
            bundled: OnceCell::new(),
        };
        Ok(Self {
            factory,
            text,
            target: None,
            bitmap: None,
            scale,
        })
    }

    /// Paints a window whose top left corner is at `at`, in physical pixels.
    /// `alpha` fades the whole window, 255 being opaque.
    pub fn paint(
        &mut self,
        window: HWND,
        at: POINT,
        size: SIZE,
        alpha: u8,
        shadow: Option<Shadow>,
        draw: impl Fn(&Canvas) -> Result<()>,
    ) -> Result<()> {
        self.render(size, None, &draw)?;
        let scale = self.scale;
        let Some(bitmap) = &mut self.bitmap else {
            return Ok(());
        };
        if let Some(shadow) = shadow {
            let stride = bitmap.size.cx.unsigned_abs() as usize;
            let shown = (size.cx.unsigned_abs() as usize, size.cy.unsigned_abs() as usize);
            shadow::cast(bitmap.pixels(), stride, shown, shadow.scaled(scale));
        }
        let blend = blend(alpha);
        // SAFETY: every pointer is to a local that outlives the call, and the
        // bitmap is at least `size` large.
        unsafe {
            UpdateLayeredWindow(
                window,
                None,
                Some(&raw const at),
                Some(&raw const size),
                Some(bitmap.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&raw const blend),
                ULW_ALPHA,
            )
        }
    }

    /// Paints a part of a window that was painted before. The rest stays as it is.
    pub fn paint_part(
        &mut self,
        window: HWND,
        size: SIZE,
        alpha: u8,
        part: Area,
        draw: impl Fn(&Canvas) -> Result<()>,
    ) -> Result<()> {
        self.render(size, Some(part), &draw)?;
        let Some(bitmap) = &self.bitmap else { return Ok(()) };
        let (corner, dirty, blend) = (POINT::default(), part.pixels(self.scale), blend(alpha));
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of_u32::<UPDATELAYEREDWINDOWINFO>(),
            psize: &raw const size,
            hdcSrc: bitmap.dc,
            pptSrc: &raw const corner,
            pblend: &raw const blend,
            dwFlags: ULW_ALPHA,
            prcDirty: &raw const dirty,
            ..Default::default()
        };
        // SAFETY: every pointer is to a local that outlives the call, and the
        // bitmap is at least `size` large.
        unsafe { UpdateLayeredWindowIndirect(window, &raw const info) }.ok()
    }

    /// Answers a window that asks to be painted. `size` is that of its inside.
    pub fn paint_opaque(
        &mut self,
        size: SIZE,
        request: &PaintRequest,
        draw: impl Fn(&Canvas) -> Result<()>,
    ) -> Result<()> {
        let RECT {
            left,
            top,
            right,
            bottom,
        } = request.part;
        let part = Area::from(request.part).divided(self.scale);
        self.render(size, Some(part), &draw)?;
        let Some(bitmap) = &self.bitmap else { return Ok(()) };
        // SAFETY: Windows made the context for this request, and the bitmap is at
        // least `size` large.
        unsafe {
            let _ = GdiFlush();
            BitBlt(
                request.context,
                left,
                top,
                right - left,
                bottom - top,
                Some(bitmap.dc),
                left,
                top,
                SRCCOPY,
            )
        }
    }

    /// How large text comes out, for windows that depend on it.
    pub fn paragraph(&self, text: &str, font: Font, width: f32) -> Result<Line> {
        self.text.line(text, font, width, Wrapping::Words)
    }

    /// Gives back the memory the largest window so far needed. The next one that
    /// is painted gets a bitmap of its own size.
    pub fn forget_bitmap(&mut self) {
        // The target holds on to the bitmap's context.
        self.target = None;
        self.bitmap = None;
    }

    /// Fades a window that was painted before, without painting it again.
    pub fn set_alpha(window: HWND, alpha: u8) -> Result<()> {
        // SAFETY: no picture is passed, so Windows keeps the one it has.
        unsafe {
            let blend = blend(alpha);
            UpdateLayeredWindow(
                window,
                None,
                None,
                None,
                None,
                None,
                COLORREF(0),
                Some(&raw const blend),
                ULW_ALPHA,
            )
        }
    }

    /// What a window would show, for the tests: `cx` pixels to a row.
    #[cfg(test)]
    pub fn sample(
        &mut self,
        size: SIZE,
        shadow: Option<Shadow>,
        draw: impl Fn(&Canvas) -> Result<()>,
    ) -> Result<Vec<u8>> {
        self.bitmap = None;
        self.render(size, None, &draw)?;
        let scale = self.scale;
        let Some(bitmap) = &mut self.bitmap else {
            return Ok(Vec::new());
        };
        if let Some(shadow) = shadow {
            let shown = (size.cx.unsigned_abs() as usize, size.cy.unsigned_abs() as usize);
            shadow::cast(bitmap.pixels(), shown.0, shown, shadow.scaled(scale));
        }
        Ok(bitmap.pixels().to_vec())
    }

    /// The bitmap after painting only a part of it again.
    #[cfg(test)]
    pub fn sample_part(
        &mut self,
        size: SIZE,
        part: Area,
        draw: impl Fn(&Canvas) -> Result<()>,
    ) -> Result<Vec<u8>> {
        self.render(size, Some(part), &draw)?;
        Ok(self
            .bitmap
            .as_mut()
            .map(|bitmap| bitmap.pixels().to_vec())
            .unwrap_or_default())
    }

    fn render(
        &mut self,
        size: SIZE,
        part: Option<Area>,
        draw: &impl Fn(&Canvas) -> Result<()>,
    ) -> Result<()> {
        match self.try_render(size, part, draw) {
            // The target is lost now and then, on a driver or session change.
            Err(error) if error.code() == D2DERR_RECREATE_TARGET => {
                self.target = None;
                self.try_render(size, part, draw)
            }
            result => result,
        }
    }

    fn try_render(
        &mut self,
        size: SIZE,
        part: Option<Area>,
        draw: &impl Fn(&Canvas) -> Result<()>,
    ) -> Result<()> {
        let have = self.bitmap.as_ref().map_or(SIZE::default(), |b| b.size);
        if have.cx < size.cx || have.cy < size.cy {
            self.bitmap = None;
            self.bitmap = Some(Bitmap::new(SIZE {
                cx: have.cx.max(size.cx),
                cy: have.cy.max(size.cy),
            })?);
        }
        let Some(bitmap) = &self.bitmap else { return Ok(()) };
        let target = match &self.target {
            Some(target) => target.clone(),
            None => self.target.insert(self.create_target()?).clone(),
        };
        let whole = RECT {
            left: 0,
            top: 0,
            right: size.cx,
            bottom: size.cy,
        };
        // Direct2D copies all of what it is bound to, there and back, so for a
        // part it gets no more than that part.
        let area = part.map_or(whole, |part| part.pixels(self.scale));
        let corner = part.map_or(Area::default(), |part| part.on_pixels(self.scale));
        // SAFETY: the DC holds a bitmap at least as large as `area`; begin and
        // end are paired whatever `draw` returns.
        unsafe {
            target.BindDC(bitmap.dc, &raw const area)?;
            target.BeginDraw();
            target.SetTransform(&Matrix3x2 {
                m31: -corner.left,
                m32: -corner.top,
                ..IDENTITY
            });
            target.Clear(Some(&D2D1_COLOR_F::default()));
            let drawn = draw(&Canvas {
                target: &target,
                text: &self.text,
                part,
            });
            target.EndDraw(None, None)?;
            drawn
        }
    }

    fn create_target(&self) -> Result<ID2D1DCRenderTarget> {
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: if self.text.on_grid.is_some() {
                    D2D1_ALPHA_MODE_IGNORE
                } else {
                    D2D1_ALPHA_MODE_PREMULTIPLIED
                },
            },
            dpiX: 96.0 * self.scale,
            dpiY: 96.0 * self.scale,
            ..Default::default()
        };
        // SAFETY: the properties outlive the call.
        unsafe {
            let target = self.factory.CreateDCRenderTarget(&raw const properties)?;
            // Coloured edges need to know what is behind the text; a
            // translucent window does not.
            target.SetTextAntialiasMode(if self.text.on_grid.is_some() {
                D2D1_TEXT_ANTIALIAS_MODE_DEFAULT
            } else {
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
            });
            Ok(target)
        }
    }
}

fn blend(alpha: u8) -> BLENDFUNCTION {
    BLENDFUNCTION {
        BlendOp: u8::try_from(AC_SRC_OVER).unwrap_or(0),
        SourceConstantAlpha: alpha,
        AlphaFormat: u8::try_from(AC_SRC_ALPHA).unwrap_or(1),
        ..Default::default()
    }
}
