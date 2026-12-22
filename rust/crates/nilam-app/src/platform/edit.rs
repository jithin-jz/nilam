//! A plain text box, drawn onto a card.
//!
//! An ordinary edit control cannot be used: it is a window of its own and paints
//! with GDI, which knows nothing of transparency. But the engine inside Windows'
//! rich edit control can be had without the window. It brings selection, undo,
//! the clipboard, input methods and every script, and draws with Direct2D; the
//! caret, the scroll bar and the conversation with Windows are left to its host.
#![expect(unsafe_code, reason = "the text engine is COM, and calls its host back")]
#![expect(non_snake_case, reason = "the interfaces are Windows' own")]

use std::cell::{Cell, OnceCell};
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::{
    COLORREF, E_NOTIMPL, HWND, LPARAM, LRESULT, POINT, RECT, RECTL, S_FALSE, S_OK, SIZE, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;
use windows::Win32::Graphics::Gdi::{
    COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOWTEXT, ClientToScreen, GetDC, GetSysColor, HBITMAP, HDC,
    HPALETTE, HRGN, ReleaseDC, SYS_COLOR_INDEX, ScreenToClient,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, IRawElementProviderWindowlessSite, IRicheditWindowlessAccessibility,
    UiaDisconnectProvider,
};
use windows::Win32::UI::Controls::RichEdit::{
    CFM_COLOR, CFM_FACE, CFM_SIZE, CHARFORMATW, EM_EXLIMITTEXT, EM_SETEVENTMASK, EM_SETSCROLLPOS,
    EM_SETTEXTMODE, ENM_CHANGE, ITextServices2, PARAFORMAT, PFA_LEFT, PFM_ALIGNMENT, TM_PLAINTEXT,
    TXTBACK_TRANSPARENT, TXTBACKSTYLE, TXTBIT_CLIENTRECTCHANGE, TXTBIT_D2DDWRITE, TXTBIT_DISABLEDRAG,
    TXTBIT_MULTILINE, TXTBIT_READONLY, TXTBIT_WORDWRAP, TXTVIEW_ACTIVE,
};
use windows::Win32::UI::Input::Ime::{HIMC, ImmGetContext, ImmReleaseContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::{
    ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, GetCaretBlinkTime, HCURSOR, KillTimer, SB_VERT,
    SCROLLBAR_CONSTANTS, SetTimer, WM_CHAR, WM_COPY, WM_CUT, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PASTE, WM_SETFOCUS, WM_TIMER, WS_VSCROLL,
};
use windows::core::{BOOL, BSTR, Error, GUID, HRESULT, HSTRING, IUnknown, Interface as _, Result, s, w};
use windows_core::implement;

use super::access::{Request, Site, WINDOW};
use super::canvas::{Area, Canvas, Color};
use super::display::size_of_u32;
use super::window::{Input, Window, point, request_later, text_touched, to_client};

// Messages of the plain edit control, which the bindings do not have.
const EM_GETSEL: u32 = 0x00b0;
const EN_CHANGE: u32 = 0x0300;

/// `IRicheditWindowlessAccessibility`, which the bindings leave at zero.
const WINDOWLESS_ACCESS: GUID = GUID::from_u128(0x983e_572d_20cd_460b_9104_8311_1592_dd10);

/// Timers with this bit are the text box's own, whatever else the window runs.
const TIMERS: usize = 0x1_0000;
const BLINK: usize = TIMERS | 0xffff;

/// The room kept free at the right for the scroll bar.
const GUTTER: f32 = 8.0;
const THUMB_WIDTH: f32 = 3.0;
const THUMB_MIN_HEIGHT: f32 = 14.0;
const THUMB: Color = Color::argb(0x55ff_ffff);

/// What a box is for, and how it looks. The engine knows no transparency, so the
/// colours are what they come to on the box's background, as `0xBBGGRR`.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub size: f32,
    pub lines: Lines,
    pub text: u32,
    pub selection: u32,
    pub caret: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lines {
    /// Wrapped, with a scroll bar if there are too many.
    Many,
    /// At most so many characters, which move along if there is no room.
    One(u16),
}

pub struct EditBox {
    services: ManuallyDrop<ITextServices2>,
    /// The engine calls this without holding on to it, so it has to be kept
    /// for longer than the engine.
    text_host: ITextHost2,
    host: Arc<Host>,
    /// Where the box is in the window.
    area: Cell<Area>,
    scale: f32,
    /// How far below the thumb's top it is held, while it is dragged.
    thumb_held: Cell<Option<f32>>,
    /// Made when a screen reader first asks.
    provider: OnceCell<IRawElementProviderSimple>,
}

/// What the engine asks its host for. The bindings want hosts that any thread
/// could use, though the engine only ever calls from the thread that calls it.
struct Host {
    style: Style,
    window: isize,
    /// The box in pixels.
    bounds: Mutex<RECT>,
    font: CHARFORMATW,
    paragraph: PARAFORMAT,
    read_only: AtomicBool,
    changed: AtomicBool,
    needs_paint: AtomicBool,
    focused: AtomicBool,
    /// The caret is in the dark half of its blink.
    caret_off: AtomicBool,
    caret: Mutex<Caret>,
    scroll: Mutex<Scroll>,
    /// What the box is known by to screen readers, once one asked.
    node: AtomicU32,
}

#[derive(Clone, Copy, Default)]
struct Caret {
    at: POINT,
    size: SIZE,
    shown: bool,
}

#[derive(Clone, Copy, Default)]
struct Scroll {
    /// The height of all the text, in pixels.
    range: i32,
    position: i32,
}

impl Host {
    fn window(&self) -> HWND {
        HWND(self.window as *mut _)
    }

    /// Most of this happens on the way through [`EditBox::input`], after which the
    /// window looks. But a screen reader deals with the engine directly.
    fn repaint(&self) {
        if !self.needs_paint.swap(true, Relaxed) {
            text_touched(self.window());
        }
    }

    fn caret(&self, change: impl FnOnce(&mut Caret)) {
        change(&mut self.caret.lock().unwrap_or_else(PoisonError::into_inner));
        self.repaint();
    }

    fn scroll(&self) -> Scroll {
        *self.scroll.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Only text of many lines has one, at its side.
    fn has_scroll_bar(&self, bar: i32) -> bool {
        bar == SB_VERT.0 && self.style.lines == Lines::Many
    }

    fn bounds(&self) -> RECT {
        *self.bounds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn page(&self) -> i32 {
        let bounds = self.bounds();
        bounds.bottom - bounds.top
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Cut,
    Copy,
    Paste,
}

impl EditBox {
    /// The style's size is in the same units as `area`. The box belongs to
    /// `window` and has to be dropped before it.
    pub fn new(window: &Window, area: Area, style: Style, scale: f32) -> Result<Self> {
        let bounds = style.bounds(area, scale);
        let host = Arc::new(Host {
            style,
            window: window.handle().0 as isize,
            bounds: Mutex::new(bounds),
            font: font("Segoe UI", &style),
            paragraph: PARAFORMAT {
                cbSize: size_of_u32::<PARAFORMAT>(),
                dwMask: PFM_ALIGNMENT,
                wAlignment: PFA_LEFT,
                ..Default::default()
            },
            read_only: AtomicBool::new(false),
            changed: AtomicBool::new(false),
            needs_paint: AtomicBool::new(true),
            focused: AtomicBool::new(false),
            caret_off: AtomicBool::new(false),
            caret: Mutex::default(),
            scroll: Mutex::default(),
            node: AtomicU32::new(WINDOW),
        });
        let text_host: ITextHost2 = TextHost(host.clone()).into();
        let services = create_services(&text_host)?;
        // SAFETY: the rectangle is only read, whatever the signature says.
        unsafe { services.OnTxInPlaceActivate((&raw const bounds).cast_mut())? };
        let this = Self {
            services: ManuallyDrop::new(services),
            text_host,
            host,
            area: Cell::new(area),
            scale,
            thumb_held: Cell::new(None),
            provider: OnceCell::new(),
        };
        this.send(EM_SETTEXTMODE, TM_PLAINTEXT.0.unsigned_abs() as usize, 0);
        // The limit is 32 KB otherwise.
        let limit = match style.lines {
            Lines::Many => 0x7fff_fffe,
            Lines::One(limit) => isize::from(limit.cast_signed()),
        };
        this.send(EM_EXLIMITTEXT, 0, limit);
        #[expect(clippy::cast_possible_wrap, reason = "a handful of flags")]
        this.send(EM_SETEVENTMASK, 0, ENM_CHANGE as isize);
        // SAFETY: the box is ready; this only tells it that it may be used.
        unsafe { this.services.OnTxUIActivate()? };
        Ok(this)
    }

    /// Moves the box, or changes its size.
    pub fn set_area(&self, area: Area) {
        if self.area.replace(area) == area {
            return;
        }
        let new = self.host.style.bounds(area, self.scale);
        let old = std::mem::replace(
            &mut *self.host.bounds.lock().unwrap_or_else(PoisonError::into_inner),
            new,
        );
        // The engine says where the caret is when that changes in the text.
        self.host.caret(|caret| {
            caret.at.x += new.left - old.left;
            caret.at.y += new.top - old.top;
        });
        // SAFETY: plain call; the engine asks the host for the new place.
        let _ = unsafe {
            self.services
                .OnTxPropertyBitsChange(TXTBIT_CLIENTRECTCHANGE, TXTBIT_CLIENTRECTCHANGE)
        };
    }

    /// For a window with more in it than the box: whether what is typed is for it.
    pub fn set_focus(&self, on: bool) {
        self.host.focused.store(on, Relaxed);
        self.restart_blink();
        self.host.repaint();
        self.send(if on { WM_SETFOCUS } else { WM_KILLFOCUS }, 0, 0);
    }

    pub fn set_text(&self, text: &str) -> Result<()> {
        // SAFETY: the text ends in a zero and outlives the call.
        unsafe { self.services.TxSetText(&HSTRING::from(text))? };
        self.host.changed.store(false, Relaxed);
        Ok(())
    }

    /// With Windows' line ends, whatever they were before.
    pub fn text(&self) -> Result<String> {
        let mut text = BSTR::new();
        // SAFETY: the string is a local, and freed as one.
        unsafe { self.services.TxGetText(&raw mut text)? };
        Ok(String::from_utf16_lossy(&text)
            .replace("\r\n", "\r")
            .replace(['\r', '\n'], "\r\n"))
    }

    pub fn is_empty(&self) -> bool {
        self.text().is_ok_and(|text| text.is_empty())
    }

    pub fn set_read_only(&self) {
        self.host.read_only.store(true, Relaxed);
        // SAFETY: plain call; the engine asks the host for the new value.
        let _ = unsafe {
            self.services
                .OnTxPropertyBitsChange(TXTBIT_READONLY, TXTBIT_READONLY)
        };
    }

    /// What answers a screen reader's questions about the text. `id` is what the
    /// box is known by in its window, always.
    pub(super) fn provider(&self, id: u32) -> Result<IRawElementProviderSimple> {
        if let Some(provider) = self.provider.get() {
            return Ok(provider.clone());
        }
        self.host.node.store(id, Relaxed);
        let site = Site {
            window: self.host.window,
            id,
        };
        let site: IRawElementProviderWindowlessSite = site.into();
        // SAFETY: the interface is asked for by its own id, and owned by exactly
        // one wrapper.
        let provider = unsafe {
            let mut engine = std::ptr::null_mut();
            self.services.query(&WINDOWLESS_ACCESS, &raw mut engine).ok()?;
            IRicheditWindowlessAccessibility::from_raw(engine).CreateProvider(&site)?
        };
        Ok(self.provider.get_or_init(|| provider).clone())
    }

    /// Whether the user changed the text since this was last asked.
    pub fn take_changed(&self) -> bool {
        self.host.changed.swap(false, Relaxed)
    }

    /// Whether the box looks different since this was last asked.
    pub fn take_needs_paint(&self) -> bool {
        self.host.needs_paint.swap(false, Relaxed)
    }

    /// The box in pixels.
    pub fn bounds(&self) -> RECT {
        self.host.bounds()
    }

    pub fn contains(&self, at: (f32, f32)) -> bool {
        self.area.get().contains(at)
    }

    /// Whether the mouse is where the text is, and not on the scroll bar.
    pub fn is_text(&self, (x, y): (f32, f32)) -> bool {
        let area = self.area.get();
        let end = area.left + area.width - self.host.style.gutter();
        self.contains((x, y)) && (x < end || self.thumb().is_none())
    }

    /// Whether this can be done now: with nothing selected there is nothing to copy.
    pub fn can(&self, action: Action) -> bool {
        let (mut from, mut to) = (0u32, 0u32);
        self.send(EM_GETSEL, (&raw mut from) as usize, (&raw mut to) as isize);
        let editable = !self.host.read_only.load(Relaxed);
        match action {
            Action::Cut => editable && from != to,
            Action::Copy => from != to,
            Action::Paste => editable,
        }
    }

    pub fn act(&self, action: Action) {
        let message = match action {
            Action::Cut => WM_CUT,
            Action::Copy => WM_COPY,
            Action::Paste => WM_PASTE,
        };
        self.send(message, 0, 0);
    }

    /// Takes a message to the window, if it is one for the box.
    pub fn input(&self, input: &Input) -> bool {
        match input.message {
            WM_TIMER if input.w.0 == BLINK => {
                self.host.caret_off.fetch_xor(true, Relaxed);
                self.host.repaint();
                return true;
            }
            WM_TIMER if input.w.0 & TIMERS != 0 => {
                self.send(WM_TIMER, input.w.0 & !TIMERS, 0);
                return true;
            }
            WM_TIMER => return false,
            WM_SETFOCUS | WM_KILLFOCUS => {
                self.set_focus(input.message == WM_SETFOCUS);
                return true;
            }
            // The tab key would leave the box in the original, and the escape
            // key would make the engine ask a dialog to close.
            WM_KEYDOWN | WM_CHAR
                if [VK_TAB, VK_ESCAPE]
                    .iter()
                    .any(|key| usize::from(key.0) == input.w.0) =>
            {
                return true;
            }
            // There is no second line to go to.
            WM_KEYDOWN | WM_CHAR
                if matches!(self.host.style.lines, Lines::One(_)) && is_line_end(input.w.0) =>
            {
                return true;
            }
            WM_KEYDOWN | WM_CHAR => self.restart_blink(),
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let at = self.dip(point(input.l));
                if self.press_scroll_bar(at) {
                    return true;
                }
                if !self.contains(at) {
                    return false;
                }
                self.restart_blink();
            }
            WM_MOUSEMOVE | WM_LBUTTONUP => {
                let at = self.dip(point(input.l));
                if let Some(held) = self.thumb_held.get() {
                    if input.message == WM_LBUTTONUP {
                        self.thumb_held.set(None);
                        // SAFETY: takes nothing; `press_scroll_bar` captured the mouse.
                        let _ = unsafe { ReleaseCapture() };
                    } else {
                        self.drag_thumb(at.1 - held);
                    }
                    return true;
                }
                self.send(input.message, input.w.0, input.l.0);
                return self.contains(at);
            }
            WM_MOUSEWHEEL => {
                // The wheel reports where the mouse is on the screen.
                let at = self.dip(to_client(input.window, point(input.l)));
                if !self.contains(at) {
                    return false;
                }
            }
            _ => {}
        }
        self.send(input.message, input.w.0, input.l.0)
    }

    /// Draws the text, the selection, the caret and the scroll bar.
    pub fn draw(&self, canvas: &Canvas) -> Result<()> {
        let RECT {
            left,
            top,
            right,
            bottom,
        } = self.host.bounds();
        let area = self.area.get();
        let mut bounds = RECTL {
            left,
            top,
            right,
            bottom,
        };
        let clip = D2D_RECT_F {
            left: area.left,
            top: area.top,
            right: area.left + area.width,
            bottom: area.top + area.height,
        };
        // SAFETY: both rectangles are locals, and the clip is taken off again.
        unsafe {
            canvas
                .target()
                .PushAxisAlignedClip(&raw const clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let drawn = self.services.TxDrawD2D(
                canvas.target(),
                &raw mut bounds,
                std::ptr::null_mut(),
                TXTVIEW_ACTIVE.0,
            );
            canvas.target().PopAxisAlignedClip();
            drawn?;
        }
        // Not what drawing itself may have asked for.
        self.host.needs_paint.store(false, Relaxed);
        let caret = *self.host.caret.lock().unwrap_or_else(PoisonError::into_inner);
        let lit = self.host.focused.load(Relaxed) && !self.host.caret_off.load(Relaxed);
        if caret.shown && lit && (top..bottom).contains(&caret.at.y) {
            let (x, y) = self.dip(caret.at);
            #[expect(clippy::cast_precision_loss, reason = "the height of a line")]
            let height = caret.size.cy as f32 / self.scale;
            canvas.fill_rounded(Area::new(x, y, 1.0, height), 0.0, self.host.style.caret)?;
        }
        if let Some(thumb) = self.thumb() {
            canvas.fill_rounded(thumb, THUMB_WIDTH / 2.0, THUMB)?;
        }
        Ok(())
    }

    #[expect(clippy::cast_precision_loss, reason = "a place on a card")]
    fn dip(&self, at: POINT) -> (f32, f32) {
        (at.x as f32 / self.scale, at.y as f32 / self.scale)
    }

    /// `None` while all of the text fits.
    #[expect(clippy::cast_precision_loss, reason = "heights in pixels")]
    fn thumb(&self) -> Option<Area> {
        let (scroll, page) = (self.host.scroll(), self.host.page());
        let hidden = scroll.range - page;
        if hidden <= 0 {
            return None;
        }
        let area = self.area.get();
        let height = (area.height * page as f32 / scroll.range as f32).max(THUMB_MIN_HEIGHT);
        let way = scroll.position.clamp(0, hidden) as f32 / hidden as f32;
        Some(Area::new(
            area.left + area.width - THUMB_WIDTH,
            area.top + way * (area.height - height),
            THUMB_WIDTH,
            height,
        ))
    }

    /// Takes hold of the thumb, or moves it to the mouse first.
    fn press_scroll_bar(&self, at: (f32, f32)) -> bool {
        let Some(thumb) = self.thumb() else { return false };
        if !self.contains(at) || self.is_text(at) {
            return false;
        }
        let on_thumb = (thumb.top..thumb.top + thumb.height).contains(&at.1);
        let held = if on_thumb {
            at.1 - thumb.top
        } else {
            thumb.height / 2.0
        };
        self.thumb_held.set(Some(held));
        // SAFETY: the window outlives the box.
        unsafe { SetCapture(self.host.window()) };
        self.drag_thumb(at.1 - held);
        true
    }

    fn drag_thumb(&self, top: f32) {
        let Some(thumb) = self.thumb() else { return };
        let area = self.area.get();
        let track = area.height - thumb.height;
        let way = ((top - area.top) / track).clamp(0.0, 1.0);
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "in pixels"
        )]
        let y = ((self.host.scroll().range - self.host.page()) as f32 * way).round() as i32;
        let mut to = POINT { x: 0, y };
        self.send(EM_SETSCROLLPOS, 0, (&raw mut to) as isize);
        self.host.repaint();
    }

    /// The caret is lit right after it moved, however fast the typing.
    fn restart_blink(&self) {
        self.host.caret_off.store(false, Relaxed);
        // SAFETY: the window outlives the box.
        unsafe {
            let interval = GetCaretBlinkTime();
            // Some people have turned the blinking off.
            if self.host.focused.load(Relaxed) && interval != 0 && interval != u32::MAX {
                SetTimer(Some(self.host.window()), BLINK, interval, None);
            } else {
                let _ = KillTimer(Some(self.host.window()), BLINK);
            }
        }
    }

    /// True if the engine did something with the message.
    fn send(&self, message: u32, w: usize, l: isize) -> bool {
        let mut result = LRESULT(0);
        // The wrapper takes "not handled" for success, so it is asked for here.
        // SAFETY: what `l` may point to outlives the call, which does not keep it.
        let code = unsafe {
            (self.services.vtable().base__.TxSendMessage)(
                self.services.as_raw(),
                message,
                WPARAM(w),
                LPARAM(l),
                &raw mut result,
            )
        };
        code == S_OK
    }
}

impl Drop for EditBox {
    fn drop(&mut self) {
        // SAFETY: the last use of the engine here, while its host is still there.
        unsafe {
            let _ = KillTimer(Some(self.host.window()), BLINK);
            let _ = self.services.OnTxInPlaceDeactivate();
            if let Some(provider) = self.provider.take() {
                // A screen reader may still hold on to it, and through it to the
                // engine. This makes it let go.
                let _ = UiaDisconnectProvider(&provider);
            }
            let services = ManuallyDrop::take(&mut self.services);
            let release = services.vtable().base__.base__.Release;
            if release(services.into_raw()) > 0 {
                // It did not. Then the host has to stay for as long.
                std::mem::forget(self.text_host.clone());
            }
        }
    }
}

impl Style {
    /// Where the text is, in pixels.
    fn bounds(&self, area: Area, scale: f32) -> RECT {
        #[expect(clippy::cast_possible_truncation, reason = "a place in a window")]
        let pixels = |dip: f32| (dip * scale).round() as i32;
        RECT {
            left: pixels(area.left),
            top: pixels(area.top),
            right: pixels(area.left + area.width - self.gutter()),
            bottom: pixels(area.top + area.height),
        }
    }

    fn gutter(&self) -> f32 {
        match self.lines {
            Lines::Many => GUTTER,
            Lines::One(_) => 0.0,
        }
    }
}

/// The enter key, and what it types with and without Ctrl.
fn is_line_end(unit: usize) -> bool {
    matches!(unit, 0x0a | 0x0d)
}

fn font(name: &str, style: &Style) -> CHARFORMATW {
    /// Twentieths of a point, and 96 units to 72 points.
    const TWIPS_PER_UNIT: f32 = 15.0;
    #[expect(clippy::cast_possible_truncation, reason = "the size of a font")]
    let height = (style.size * TWIPS_PER_UNIT).round() as i32;
    let mut font = CHARFORMATW {
        cbSize: size_of_u32::<CHARFORMATW>(),
        dwMask: CFM_FACE | CFM_SIZE | CFM_COLOR,
        yHeight: height,
        crTextColor: COLORREF(style.text),
        ..Default::default()
    };
    for (to, unit) in font.szFaceName.iter_mut().zip(name.encode_utf16()) {
        *to = unit;
    }
    font
}

fn create_services(text_host: &ITextHost2) -> Result<ITextServices2> {
    type Create = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
    /// The bindings leave this one, and the hosts' below, at zero.
    const TEXT_SERVICES_2: GUID = GUID::from_u128(0x8d33_f741_cf58_11ce_a89d_00aa_006c_adc5);

    // SAFETY: the function has this signature since Windows XP. Every pointer it
    // returns is checked by its result and owned by exactly one wrapper.
    unsafe {
        let library = LoadLibraryExW(w!("msftedit.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let create = GetProcAddress(library, s!("CreateTextServices")).ok_or_else(Error::from_thread)?;
        let create = std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(create);
        let mut unknown = std::ptr::null_mut();
        create(std::ptr::null_mut(), text_host.as_raw(), &raw mut unknown).ok()?;
        let unknown = IUnknown::from_raw(unknown);
        let mut services = std::ptr::null_mut();
        unknown.query(&TEXT_SERVICES_2, &raw mut services).ok()?;
        Ok(ITextServices2::from_raw(services))
    }
}

#[windows_core::interface("c5bdd8d0-d26e-11ce-a89e-00aa006cadc5")]
unsafe trait ITextHost: IUnknown {
    unsafe fn TxGetDC(&self) -> HDC;
    unsafe fn TxReleaseDC(&self, dc: HDC) -> i32;
    unsafe fn TxShowScrollBar(&self, bar: i32, show: BOOL) -> BOOL;
    unsafe fn TxEnableScrollBar(&self, bar: SCROLLBAR_CONSTANTS, arrows: i32) -> BOOL;
    unsafe fn TxSetScrollRange(&self, bar: i32, min: i32, max: i32, redraw: BOOL) -> BOOL;
    unsafe fn TxSetScrollPos(&self, bar: i32, position: i32, redraw: BOOL) -> BOOL;
    unsafe fn TxInvalidateRect(&self, area: *const RECT, erase: BOOL);
    unsafe fn TxViewChange(&self, update: BOOL);
    unsafe fn TxCreateCaret(&self, bitmap: HBITMAP, width: i32, height: i32) -> BOOL;
    unsafe fn TxShowCaret(&self, show: BOOL) -> BOOL;
    unsafe fn TxSetCaretPos(&self, x: i32, y: i32) -> BOOL;
    unsafe fn TxSetTimer(&self, id: u32, milliseconds: u32) -> BOOL;
    unsafe fn TxKillTimer(&self, id: u32);
    unsafe fn TxScrollWindowEx(
        &self,
        dx: i32,
        dy: i32,
        scroll: *const RECT,
        clip: *const RECT,
        region: HRGN,
        update: *mut RECT,
        flags: u32,
    );
    unsafe fn TxSetCapture(&self, capture: BOOL);
    unsafe fn TxSetFocus(&self);
    unsafe fn TxSetCursor(&self, cursor: HCURSOR, text: BOOL);
    unsafe fn TxScreenToClient(&self, at: *mut POINT) -> BOOL;
    unsafe fn TxClientToScreen(&self, at: *mut POINT) -> BOOL;
    unsafe fn TxActivate(&self, old: *mut i32) -> HRESULT;
    unsafe fn TxDeactivate(&self, new: i32) -> HRESULT;
    unsafe fn TxGetClientRect(&self, area: *mut RECT) -> HRESULT;
    unsafe fn TxGetViewInset(&self, inset: *mut RECT) -> HRESULT;
    unsafe fn TxGetCharFormat(&self, format: *mut *const CHARFORMATW) -> HRESULT;
    unsafe fn TxGetParaFormat(&self, format: *mut *const PARAFORMAT) -> HRESULT;
    unsafe fn TxGetSysColor(&self, index: SYS_COLOR_INDEX) -> COLORREF;
    unsafe fn TxGetBackStyle(&self, style: *mut TXTBACKSTYLE) -> HRESULT;
    unsafe fn TxGetMaxLength(&self, length: *mut u32) -> HRESULT;
    unsafe fn TxGetScrollBars(&self, bars: *mut u32) -> HRESULT;
    unsafe fn TxGetPasswordChar(&self, character: *mut i8) -> HRESULT;
    unsafe fn TxGetAcceleratorPos(&self, position: *mut i32) -> HRESULT;
    unsafe fn TxGetExtent(&self, extent: *mut SIZE) -> HRESULT;
    unsafe fn OnTxCharFormatChange(&self, format: *const CHARFORMATW) -> HRESULT;
    unsafe fn OnTxParaFormatChange(&self, format: *const PARAFORMAT) -> HRESULT;
    unsafe fn TxGetPropertyBits(&self, mask: u32, bits: *mut u32) -> HRESULT;
    unsafe fn TxNotify(&self, what: u32, data: *mut c_void) -> HRESULT;
    unsafe fn TxImmGetContext(&self) -> HIMC;
    unsafe fn TxImmReleaseContext(&self, context: HIMC);
    unsafe fn TxGetSelectionBarWidth(&self, width: *mut i32) -> HRESULT;
}

#[windows_core::interface("13e670f5-1a5a-11cf-abeb-00aa00b65ea1")]
unsafe trait ITextHost2: ITextHost {
    unsafe fn TxIsDoubleClickPending(&self) -> BOOL;
    unsafe fn TxGetWindow(&self, window: *mut HWND) -> HRESULT;
    unsafe fn TxSetForegroundWindow(&self) -> HRESULT;
    unsafe fn TxGetPalette(&self) -> HPALETTE;
    unsafe fn TxGetEastAsianFlags(&self, flags: *mut i32) -> HRESULT;
    unsafe fn TxSetCursor2(&self, cursor: HCURSOR, text: BOOL) -> HCURSOR;
    unsafe fn TxFreeTextServicesNotification(&self);
    unsafe fn TxGetEditStyle(&self, item: u32, data: *mut u32) -> HRESULT;
    unsafe fn TxGetWindowStyles(&self, style: *mut u32, extended: *mut u32) -> HRESULT;
    unsafe fn TxShowDropCaret(&self, show: BOOL, dc: HDC, area: *const RECT) -> HRESULT;
    unsafe fn TxDestroyCaret(&self) -> HRESULT;
    unsafe fn TxGetHorzExtent(&self, extent: *mut i32) -> HRESULT;
}

/// Not agile: the engine stays on the window thread, and so does its host.
#[implement(ITextHost2, Agile = false)]
struct TextHost(Arc<Host>);

/// Writes an answer to where the engine wants it.
///
/// # Safety
/// `to` is null, or valid to write a `T` to.
unsafe fn answer<T>(to: *mut T, value: T) -> HRESULT {
    if !to.is_null() {
        // SAFETY: promised by the caller.
        unsafe { to.write(value) };
    }
    S_OK
}

// SAFETY, for every block below: the engine passes pointers that are valid for
// the length of the call, and calls only while the window is open.
#[expect(clippy::undocumented_unsafe_blocks, reason = "documented once, above")]
impl ITextHost_Impl for TextHost_Impl {
    unsafe fn TxGetDC(&self) -> HDC {
        unsafe { GetDC(Some(self.0.window())) }
    }

    unsafe fn TxReleaseDC(&self, dc: HDC) -> i32 {
        unsafe { ReleaseDC(Some(self.0.window()), dc) }
    }

    unsafe fn TxShowScrollBar(&self, _: i32, _: BOOL) -> BOOL {
        true.into()
    }

    unsafe fn TxEnableScrollBar(&self, _: SCROLLBAR_CONSTANTS, _: i32) -> BOOL {
        true.into()
    }

    unsafe fn TxSetScrollRange(&self, bar: i32, _: i32, max: i32, _: BOOL) -> BOOL {
        if !self.0.has_scroll_bar(bar) {
            return false.into();
        }
        self.0.scroll.lock().unwrap_or_else(PoisonError::into_inner).range = max;
        self.0.repaint();
        true.into()
    }

    unsafe fn TxSetScrollPos(&self, bar: i32, position: i32, _: BOOL) -> BOOL {
        self.0.repaint();
        if !self.0.has_scroll_bar(bar) {
            return false.into();
        }
        self.0
            .scroll
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .position = position;
        true.into()
    }

    unsafe fn TxInvalidateRect(&self, _: *const RECT, _: BOOL) {
        self.0.repaint();
    }

    unsafe fn TxViewChange(&self, _: BOOL) {
        self.0.repaint();
    }

    unsafe fn TxCreateCaret(&self, _: HBITMAP, width: i32, height: i32) -> BOOL {
        self.0.caret(|caret| {
            caret.size = SIZE {
                cx: width,
                cy: height,
            }
        });
        true.into()
    }

    unsafe fn TxShowCaret(&self, show: BOOL) -> BOOL {
        self.0.caret(|caret| caret.shown = show.as_bool());
        true.into()
    }

    unsafe fn TxSetCaretPos(&self, x: i32, y: i32) -> BOOL {
        self.0.caret(|caret| caret.at = POINT { x, y });
        true.into()
    }

    unsafe fn TxSetTimer(&self, id: u32, milliseconds: u32) -> BOOL {
        let id = TIMERS | (id as usize & 0xffff);
        BOOL::from(unsafe { SetTimer(Some(self.0.window()), id, milliseconds, None) } != 0)
    }

    unsafe fn TxKillTimer(&self, id: u32) {
        let _ = unsafe { KillTimer(Some(self.0.window()), TIMERS | (id as usize & 0xffff)) };
    }

    unsafe fn TxScrollWindowEx(
        &self,
        _: i32,
        _: i32,
        _: *const RECT,
        _: *const RECT,
        _: HRGN,
        _: *mut RECT,
        _: u32,
    ) {
        self.0.repaint();
    }

    unsafe fn TxSetCapture(&self, capture: BOOL) {
        if capture.as_bool() {
            unsafe { SetCapture(self.0.window()) };
        } else {
            let _ = unsafe { ReleaseCapture() };
        }
    }

    unsafe fn TxSetFocus(&self) {
        let _ = unsafe { SetFocus(Some(self.0.window())) };
        let node = self.0.node.load(Relaxed);
        if node != WINDOW {
            request_later(self.0.window(), node, Request::Focus);
        }
    }

    // The window decides what the mouse looks like.
    unsafe fn TxSetCursor(&self, _: HCURSOR, _: BOOL) {}

    unsafe fn TxScreenToClient(&self, at: *mut POINT) -> BOOL {
        unsafe { ScreenToClient(self.0.window(), at) }
    }

    unsafe fn TxClientToScreen(&self, at: *mut POINT) -> BOOL {
        unsafe { ClientToScreen(self.0.window(), at) }
    }

    unsafe fn TxActivate(&self, old: *mut i32) -> HRESULT {
        unsafe { answer(old, 0) }
    }

    unsafe fn TxDeactivate(&self, _: i32) -> HRESULT {
        S_OK
    }

    unsafe fn TxGetClientRect(&self, area: *mut RECT) -> HRESULT {
        unsafe { answer(area, self.0.bounds()) }
    }

    unsafe fn TxGetViewInset(&self, inset: *mut RECT) -> HRESULT {
        unsafe { answer(inset, RECT::default()) }
    }

    unsafe fn TxGetCharFormat(&self, format: *mut *const CHARFORMATW) -> HRESULT {
        unsafe { answer(format, &raw const self.0.font) }
    }

    unsafe fn TxGetParaFormat(&self, format: *mut *const PARAFORMAT) -> HRESULT {
        unsafe { answer(format, &raw const self.0.paragraph) }
    }

    unsafe fn TxGetSysColor(&self, index: SYS_COLOR_INDEX) -> COLORREF {
        match index {
            COLOR_WINDOWTEXT | COLOR_HIGHLIGHTTEXT => COLORREF(self.0.style.text),
            COLOR_HIGHLIGHT => COLORREF(self.0.style.selection),
            _ => COLORREF(unsafe { GetSysColor(index) }),
        }
    }

    unsafe fn TxGetBackStyle(&self, style: *mut TXTBACKSTYLE) -> HRESULT {
        unsafe { answer(style, TXTBACK_TRANSPARENT) }
    }

    unsafe fn TxGetMaxLength(&self, length: *mut u32) -> HRESULT {
        unsafe { answer(length, u32::MAX) }
    }

    unsafe fn TxGetScrollBars(&self, bars: *mut u32) -> HRESULT {
        let styles = match self.0.style.lines {
            Lines::Many => WS_VSCROLL.0 | (ES_AUTOVSCROLL | ES_MULTILINE).unsigned_abs(),
            Lines::One(_) => ES_AUTOHSCROLL.unsigned_abs(),
        };
        unsafe { answer(bars, styles) }
    }

    unsafe fn TxGetPasswordChar(&self, _: *mut i8) -> HRESULT {
        S_FALSE
    }

    unsafe fn TxGetAcceleratorPos(&self, position: *mut i32) -> HRESULT {
        unsafe { answer(position, -1) }
    }

    unsafe fn TxGetExtent(&self, _: *mut SIZE) -> HRESULT {
        E_NOTIMPL
    }

    unsafe fn OnTxCharFormatChange(&self, _: *const CHARFORMATW) -> HRESULT {
        S_OK
    }

    unsafe fn OnTxParaFormatChange(&self, _: *const PARAFORMAT) -> HRESULT {
        S_OK
    }

    unsafe fn TxGetPropertyBits(&self, mask: u32, bits: *mut u32) -> HRESULT {
        let read_only = if self.0.read_only.load(Relaxed) {
            TXTBIT_READONLY
        } else {
            0
        };
        let lines = match self.0.style.lines {
            Lines::Many => TXTBIT_MULTILINE | TXTBIT_WORDWRAP,
            Lines::One(_) => 0,
        };
        let all = lines | TXTBIT_D2DDWRITE | TXTBIT_DISABLEDRAG | read_only;
        unsafe { answer(bits, all & mask) }
    }

    unsafe fn TxNotify(&self, what: u32, _: *mut c_void) -> HRESULT {
        if what == EN_CHANGE {
            self.0.changed.store(true, Relaxed);
        }
        S_OK
    }

    unsafe fn TxImmGetContext(&self) -> HIMC {
        unsafe { ImmGetContext(self.0.window()) }
    }

    unsafe fn TxImmReleaseContext(&self, context: HIMC) {
        let _ = unsafe { ImmReleaseContext(self.0.window(), context) };
    }

    unsafe fn TxGetSelectionBarWidth(&self, width: *mut i32) -> HRESULT {
        unsafe { answer(width, 0) }
    }
}

// SAFETY, for every block below: as above.
#[expect(clippy::undocumented_unsafe_blocks, reason = "documented once, above")]
impl ITextHost2_Impl for TextHost_Impl {
    unsafe fn TxIsDoubleClickPending(&self) -> BOOL {
        false.into()
    }

    unsafe fn TxGetWindow(&self, window: *mut HWND) -> HRESULT {
        unsafe { answer(window, self.0.window()) }
    }

    unsafe fn TxSetForegroundWindow(&self) -> HRESULT {
        S_OK
    }

    unsafe fn TxGetPalette(&self) -> HPALETTE {
        HPALETTE::default()
    }

    unsafe fn TxGetEastAsianFlags(&self, flags: *mut i32) -> HRESULT {
        unsafe { answer(flags, 0) }
    }

    unsafe fn TxSetCursor2(&self, _: HCURSOR, _: BOOL) -> HCURSOR {
        HCURSOR::default()
    }

    unsafe fn TxFreeTextServicesNotification(&self) {}

    unsafe fn TxGetEditStyle(&self, _: u32, data: *mut u32) -> HRESULT {
        unsafe { answer(data, 0) }
    }

    unsafe fn TxGetWindowStyles(&self, style: *mut u32, extended: *mut u32) -> HRESULT {
        unsafe {
            let _ = answer(style, 0);
            answer(extended, 0)
        }
    }

    unsafe fn TxShowDropCaret(&self, _: BOOL, _: HDC, _: *const RECT) -> HRESULT {
        S_OK
    }

    unsafe fn TxDestroyCaret(&self) -> HRESULT {
        self.0.caret(|caret| caret.shown = false);
        S_OK
    }

    unsafe fn TxGetHorzExtent(&self, _: *mut i32) -> HRESULT {
        E_NOTIMPL
    }
}
