//! Windows, their messages, timers and place in the z-order.
#![expect(
    unsafe_code,
    reason = "windows are handles, and their messages arrive through a callback"
)]

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, HDC, InvalidateRect, PAINTSTRUCT, ScreenToClient};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MOD_ALT, MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SetCapture, TME_LEAVE,
    TRACKMOUSEEVENT, TrackMouseEvent, UnregisterHotKey, VIRTUAL_KEY, VK_ADD, VK_CONTROL, VK_DOWN, VK_END,
    VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_OEM_MINUS, VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CS_DBLCLKS, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
    EVENT_SYSTEM_MOVESIZEEND, FindWindowExW, FindWindowW, GA_ROOT, GW_HWNDNEXT, GWL_EXSTYLE, GWL_STYLE,
    GetAncestor, GetClientRect, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindow,
    GetWindowRect, HICON, HTCLIENT, HWND_BOTTOM, HWND_TOP, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_HAND,
    IDC_IBEAM, IMAGE_ICON, IsIconic, KillTimer, LR_DEFAULTCOLOR, LoadCursorW, LoadImageW, MB_ICONERROR,
    MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MINMAXINFO, MSG, MWMO_INPUTAVAILABLE, MessageBoxW,
    MsgWaitForMultipleObjectsEx, OBJID_WINDOW, PBT_APMRESUMEAUTOMATIC, PM_REMOVE, PeekMessageW, PostMessageW,
    PostQuitMessage, QS_ALLINPUT, RegisterClassExW, RegisterWindowMessageW, SC_MOVE, SM_CXICON, SM_CXSMICON,
    SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, ShowWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx,
    TranslateMessage, WA_INACTIVE, WINDOW_EX_STYLE, WINEVENT_OUTOFCONTEXT, WM_ACTIVATE, WM_APP,
    WM_CAPTURECHANGED, WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_ERASEBKGND,
    WM_GETMINMAXINFO, WM_GETOBJECT, WM_HOTKEY, WM_IME_KEYLAST, WM_IME_REQUEST, WM_IME_SETCONTEXT,
    WM_IME_STARTCOMPOSITION, WM_INPUTLANGCHANGE, WM_KEYDOWN, WM_KEYLAST, WM_KEYUP, WM_KILLFOCUS,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_POWERBROADCAST,
    WM_QUIT, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS, WM_SETICON, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOMMAND,
    WM_TIMECHANGE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_OVERLAPPEDWINDOW, WS_POPUP, WindowFromPoint,
};
use windows::core::{BOOL, Error, HSTRING, PCWSTR, Result, w};

use super::access::{self, Node, Request};
use super::display::size_of_u32;
use super::signal::Event;

/// What the app is told about, on the one thread that has windows. Points are in
/// physical pixels from the window's top left corner.
pub trait Handler {
    /// Offers typing, focus and mouse messages before anything else looks at
    /// them. True if they went to a text box, and are done with.
    fn on_input(&self, _: &Input) -> bool {
        false
    }
    fn on_timer(&self, _window: HWND, _id: usize) {}
    /// The left button, or the mouse passing over.
    fn on_pointer(&self, _window: HWND, _: Pointer<POINT>) {}
    /// What the mouse should look like here.
    fn cursor(&self, _window: HWND, _at: POINT) -> Cursor {
        Cursor::Arrow
    }
    /// A right click, or the menu key: then there is no place it belongs to.
    fn on_menu(&self, _window: HWND, _at: Option<POINT>) {}
    /// The window was being typed in and no longer is.
    fn on_deactivated(&self, _window: HWND) {}
    /// A [`Waker`] of this window was used.
    fn on_wake_up(&self, _window: HWND) {}
    fn on_tray(&self, _: TrayClick) {}
    /// Alt+Space was pressed. See [`Window::take_alt_space`].
    fn on_alt_space(&self) {}
    /// Alt+F4, or the like.
    fn on_close(&self, _window: HWND) {}
    /// A window with a frame has to be painted, or a part of it has.
    fn on_paint(&self, _window: HWND, _: &PaintRequest) {}
    /// A window with a frame has another size now.
    fn on_resized(&self, _window: HWND) {}
    /// How small the user can make a window with a frame.
    fn smallest(&self, _window: HWND) -> Option<SIZE> {
        None
    }
    /// Another window came to the front.
    fn on_foreground(&self) {}
    /// Some window was opened, closed, moved or hidden. See [`DesktopWatch`].
    fn on_desktop_changed(&self) {}
    /// Something happened to the computer. Every window hears of it.
    fn on_news(&self, _window: HWND, _: News) {}
    /// What a screen reader finds in the window. Nothing if the title says it all.
    fn contents(&self, _window: HWND) -> Vec<Node> {
        Vec::new()
    }
    /// Another program does this for its user, to something in `contents`.
    fn on_request(&self, _window: HWND, _node: u32, _: Request) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// The taskbar is new, and with it the notification area.
    TaskbarCreated,
    /// Monitors, the work area, a contrast theme or the region's formats changed.
    Environment,
    /// The clock was set.
    TimeSet,
    /// The computer woke up.
    Resumed,
    /// The user is signing out.
    SessionEnds,
}

/// A message on its way to a text box. See [`super::edit`].
#[derive(Clone, Copy)]
pub struct Input {
    pub window: HWND,
    pub(super) message: u32,
    pub(super) w: WPARAM,
    pub(super) l: LPARAM,
}

/// What Windows wants painted, and where to. See `Painter::paint_opaque`.
pub struct PaintRequest {
    pub part: RECT,
    pub(super) context: HDC,
}

/// A key that means something to a window, if not to a text box in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Escape,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Space,
    Plus,
    Minus,
    /// With Shift held, or without.
    Tab {
        back: bool,
    },
    /// With Ctrl and Shift held, or without.
    Enter {
        ctrl_shift: bool,
    },
}

impl Input {
    pub fn is_mouse_move(&self) -> bool {
        self.message == WM_MOUSEMOVE
    }

    /// Which of these was pressed, if one was.
    pub fn key(&self) -> Option<Key> {
        if self.message != WM_KEYDOWN {
            return None;
        }
        self.meaning()
    }

    /// Which of these was let go, if one was.
    pub fn released_key(&self) -> Option<Key> {
        if self.message != WM_KEYUP {
            return None;
        }
        self.meaning()
    }

    /// What the left button did, if it is about that, and the mouse.
    pub fn pointer(&self) -> Option<Pointer<POINT>> {
        let at = point(self.l);
        match self.message {
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => Some(Pointer::Press(at)),
            WM_MOUSEMOVE => Some(Pointer::Move(at)),
            WM_LBUTTONUP => Some(Pointer::Release(at)),
            _ => None,
        }
    }

    /// The same, with the mouse no farther off than the edge of `area`.
    #[must_use]
    pub fn within(mut self, area: RECT) -> Self {
        let at = point(self.l);
        let (x, y) = (
            at.x.clamp(area.left, area.right - 1),
            at.y.clamp(area.top, area.bottom - 1),
        );
        self.l = LPARAM((y << 16 | x & 0xffff) as isize);
        self
    }

    /// It is not about anything new, but a text box is not as it was.
    pub const fn is_about_text(&self) -> bool {
        self.message == TEXT_TOUCHED
    }

    /// How far the wheel was turned, in notches, away from the user being more
    /// than nothing. And where the mouse is.
    pub fn wheel(&self) -> Option<(f64, POINT)> {
        const NOTCH: f64 = 120.0;
        if self.message != WM_MOUSEWHEEL {
            return None;
        }
        let [_, _, low, high, ..] = self.w.0.to_le_bytes();
        let distance = i16::from_le_bytes([low, high]);
        let at = to_client(self.window, point(self.l));
        Some((f64::from(distance) / NOTCH, at))
    }

    /// Whether the window got the keyboard, or lost it.
    pub fn focus(&self) -> Option<bool> {
        match self.message {
            WM_SETFOCUS => Some(true),
            WM_KILLFOCUS => Some(false),
            _ => None,
        }
    }

    fn meaning(&self) -> Option<Key> {
        // SAFETY: takes no pointer. The top bit is set while a key is down.
        let is_down = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) } < 0;
        match VIRTUAL_KEY(u16::try_from(self.w.0).ok()?) {
            VK_ESCAPE => Some(Key::Escape),
            VK_UP => Some(Key::Up),
            VK_DOWN => Some(Key::Down),
            VK_LEFT => Some(Key::Left),
            VK_RIGHT => Some(Key::Right),
            VK_PRIOR => Some(Key::PageUp),
            VK_NEXT => Some(Key::PageDown),
            VK_HOME => Some(Key::Home),
            VK_END => Some(Key::End),
            VK_SPACE => Some(Key::Space),
            VK_ADD | VK_OEM_PLUS => Some(Key::Plus),
            VK_SUBTRACT | VK_OEM_MINUS => Some(Key::Minus),
            VK_TAB => Some(Key::Tab {
                back: is_down(VK_SHIFT),
            }),
            VK_RETURN => Some(Key::Enter {
                ctrl_shift: is_down(VK_CONTROL) && is_down(VK_SHIFT),
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
impl Input {
    pub fn mouse_move(window: &Window, at: POINT) -> Self {
        Self {
            window: window.0,
            message: WM_MOUSEMOVE,
            w: WPARAM(0),
            l: LPARAM((at.y << 16 | at.x) as isize),
        }
    }

    pub fn pressed(window: &Window, key: VIRTUAL_KEY) -> Self {
        Self {
            window: window.0,
            message: WM_KEYDOWN,
            w: WPARAM(key.0.into()),
            l: LPARAM(1),
        }
    }

    /// What the keyboard sends for a character, or for half of one that takes
    /// two units: the enter key, too, is a key before it is a character.
    pub fn typed(window: &Window, unit: u16) -> impl Iterator<Item = Self> {
        use windows::Win32::UI::WindowsAndMessaging::WM_CHAR;
        let window = window.0;
        let key = (unit == VK_RETURN.0).then_some(WM_KEYDOWN);
        key.into_iter().chain([WM_CHAR]).map(move |message| Self {
            window,
            message,
            w: WPARAM(unit.into()),
            l: LPARAM(1),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer<P> {
    Press(P),
    Move(P),
    Release(P),
    /// The mouse is no longer over the window.
    Leave,
    /// Something else took the mouse in the middle of a press.
    Lost,
}

impl<P> Pointer<P> {
    pub fn map<Q>(self, f: impl FnOnce(P) -> Q) -> Pointer<Q> {
        match self {
            Self::Press(at) => Pointer::Press(f(at)),
            Self::Move(at) => Pointer::Move(f(at)),
            Self::Release(at) => Pointer::Release(f(at)),
            Self::Leave => Pointer::Leave,
            Self::Lost => Pointer::Lost,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Arrow,
    Hand,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayClick {
    Left,
    Right,
}

/// Lets a background thread get the attention of a window's handler.
#[derive(Clone, Copy)]
pub struct Waker(isize);

impl Waker {
    /// Harmless once the window is gone.
    pub fn wake(self) {
        let window = HWND(self.0 as *mut _);
        // SAFETY: only posts; a handle that is no longer a window is refused.
        let _ = unsafe { PostMessageW(Some(window), WOKEN, WPARAM(0), LPARAM(0)) };
    }
}

pub(super) const TRAY: u32 = WM_APP + 1;
const WOKEN: u32 = WM_APP + 2;
const REQUEST: u32 = WM_APP + 3;
const TEXT_TOUCHED: u32 = WM_APP + 4;

thread_local! {
    static HANDLER: RefCell<Option<Rc<dyn Handler>>> = const { RefCell::new(None) };
}

/// Messages reach the handler for as long as this value lives.
///
/// It has to be dropped before the thread ends. Left in the thread-local, the
/// handler would take its windows and Direct2D down with it during thread
/// shutdown, which Windows answers by crashing the process.
#[must_use]
pub struct HandlerGuard(());

/// Messages before this are left to Windows. A handler may run while another is
/// on the stack - moving a window sends messages, a menu runs a loop of its own
/// - so handlers must not hold a borrow across a call into this module.
pub fn set_handler(handler: Rc<dyn Handler>) -> HandlerGuard {
    HANDLER.set(Some(handler));
    HandlerGuard(())
}

impl Drop for HandlerGuard {
    fn drop(&mut self) {
        // Taken out first: dropping a handler closes its windows, and that
        // sends messages which look here again.
        drop(HANDLER.take());
    }
}

fn with_handler(tell: impl FnOnce(&dyn Handler)) {
    ask(tell);
}

/// `None` once there is no handler any more, or on a thread without windows.
pub(super) fn ask<T>(question: impl FnOnce(&dyn Handler) -> T) -> Option<T> {
    let handler = HANDLER.with_borrow(Clone::clone);
    handler.map(|handler| question(&*handler))
}

/// Asks for something as soon as the handler is done with everything else. Only
/// for requests without a value.
pub(super) fn request_later(window: HWND, node: u32, request: Request) {
    let is_focus = isize::from(request == Request::Focus);
    // SAFETY: only posts; a handle that is no longer a window is refused.
    let _ = unsafe { PostMessageW(Some(window), REQUEST, WPARAM(node as usize), LPARAM(is_focus)) };
}

/// Has the window look after its text boxes, as it does after every [`Input`].
/// Another program may have changed one.
pub(super) fn text_touched(window: HWND) {
    // SAFETY: as above.
    let _ = unsafe { PostMessageW(Some(window), TEXT_TOUCHED, WPARAM(0), LPARAM(0)) };
}

const CLASS: PCWSTR = w!("Nilam.Window");

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if is_input(message) {
        let mut taken = false;
        with_handler(|h| {
            taken = h.on_input(&Input {
                window,
                message,
                w,
                l,
            });
        });
        if taken {
            return LRESULT(0);
        }
    }
    match message {
        WM_TIMER => with_handler(|h| h.on_timer(window, w.0)),
        // The second press of a double click is a press like any other.
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => pointer(window, Pointer::Press(point(l))),
        WM_LBUTTONUP => pointer(window, Pointer::Release(point(l))),
        WM_MOUSEMOVE => {
            watch_for_leaving(window);
            pointer(window, Pointer::Move(point(l)));
        }
        WM_MOUSELEAVE => pointer(window, Pointer::Leave),
        WM_CAPTURECHANGED => pointer(window, Pointer::Lost),
        WM_SETCURSOR if l.0.cast_unsigned() & 0xffff == HTCLIENT as usize => show_cursor(window),
        WM_CONTEXTMENU if l.0 == -1 || is_inside(window, point(l)) => {
            // The menu key says -1, -1 for "nowhere in particular".
            let at = (l.0 != -1).then(|| to_client(window, point(l)));
            with_handler(|h| h.on_menu(window, at));
        }
        WM_ACTIVATE if w.0 & 0xffff == WA_INACTIVE as usize => with_handler(|h| h.on_deactivated(window)),
        WM_CLOSE => with_handler(|h| h.on_close(window)),
        // Everything is painted over anyway.
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => paint(window),
        WM_SIZE => with_handler(|h| h.on_resized(window)),
        WM_GETMINMAXINFO => {
            if let Some(smallest) = ask(|h| h.smallest(window)).flatten() {
                // SAFETY: what comes with this message is a structure to be changed.
                let limits = unsafe { &mut *(l.0 as *mut MINMAXINFO) };
                limits.ptMinTrackSize = POINT {
                    x: smallest.cx,
                    y: smallest.cy,
                };
            }
        }
        WM_HOTKEY if w.0 == ALT_SPACE.unsigned_abs() as usize => with_handler(|h| h.on_alt_space()),
        WOKEN => with_handler(|h| h.on_wake_up(window)),
        REQUEST => {
            let node = u32::try_from(w.0).unwrap_or(access::WINDOW);
            let request = if l.0 == 0 { Request::Press } else { Request::Focus };
            with_handler(|h| h.on_request(window, node, request));
        }
        WM_GETOBJECT if let Some(answer) = access::answer(window, w, l) => return answer,
        TRAY => match u32::try_from(l.0 & 0xffff) {
            Ok(WM_LBUTTONUP) => with_handler(|h| h.on_tray(TrayClick::Left)),
            Ok(WM_RBUTTONUP) => with_handler(|h| h.on_tray(TrayClick::Right)),
            _ => {}
        },
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => news(window, News::Environment),
        WM_TIMECHANGE => news(window, News::TimeSet),
        WM_POWERBROADCAST if w.0 == PBT_APMRESUMEAUTOMATIC as usize => news(window, News::Resumed),
        WM_ENDSESSION if w.0 != 0 => news(window, News::SessionEnds),
        _ if message == taskbar_created() => news(window, News::TaskbarCreated),
        // SAFETY: passes on exactly what Windows sent.
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

fn paint(window: HWND) {
    let mut request = PAINTSTRUCT::default();
    // SAFETY: begin and end are paired, whatever the handler does in between.
    unsafe {
        let context = BeginPaint(window, &raw mut request);
        let part = request.rcPaint;
        if part.right > part.left && part.bottom > part.top {
            with_handler(|h| h.on_paint(window, &PaintRequest { part, context }));
        }
        let _ = EndPaint(window, &raw const request);
    }
}

/// Whether a place on the screen is in the window, and not on its frame.
fn is_inside(window: HWND, at: POINT) -> bool {
    let (at, inside) = (to_client(window, at), client_size(window));
    (0..inside.cx).contains(&at.x) && (0..inside.cy).contains(&at.y)
}

fn client_size(window: HWND) -> SIZE {
    let mut area = RECT::default();
    // SAFETY: the rectangle is a local.
    let _ = unsafe { GetClientRect(window, &raw mut area) };
    SIZE {
        cx: area.right,
        cy: area.bottom,
    }
}

fn news(window: HWND, news: News) {
    with_handler(|h| h.on_news(window, news));
}

fn is_input(message: u32) -> bool {
    matches!(
        message,
        WM_KEYDOWN..=WM_KEYLAST
            | WM_IME_STARTCOMPOSITION..=WM_IME_KEYLAST
            | WM_IME_SETCONTEXT..=WM_IME_REQUEST
            | WM_INPUTLANGCHANGE
            | WM_SETFOCUS
            | WM_KILLFOCUS
            | WM_TIMER
            | WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_LBUTTONUP
            | WM_MOUSEMOVE
            | WM_MOUSEWHEEL
            | TEXT_TOUCHED
    )
}

fn pointer(window: HWND, pointer: Pointer<POINT>) {
    with_handler(|h| h.on_pointer(window, pointer));
}

/// Two signed 16-bit halves: left of or above the origin is negative.
pub(super) fn point(l: LPARAM) -> POINT {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "cutting out the halves is the point"
    )]
    let half = |shift: u32| i32::from((l.0 >> shift) as i16);
    POINT {
        x: half(0),
        y: half(16),
    }
}

pub(super) fn to_client(window: HWND, mut at: POINT) -> POINT {
    // SAFETY: the point is a local.
    let _ = unsafe { ScreenToClient(window, &raw mut at) };
    at
}

fn watch_for_leaving(window: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of_u32::<TRACKMOUSEEVENT>(),
        dwFlags: TME_LEAVE,
        hwndTrack: window,
        dwHoverTime: 0,
    };
    // SAFETY: the structure is a local. Asking again changes nothing.
    let _ = unsafe { TrackMouseEvent(&raw mut track) };
}

fn show_cursor(window: HWND) {
    let mut at = POINT::default();
    let mut cursor = Cursor::Arrow;
    // SAFETY: the point is a local, and the cursors are Windows' own.
    unsafe {
        let _ = GetCursorPos(&raw mut at);
        with_handler(|h| cursor = h.cursor(window, to_client(window, at)));
        let name = match cursor {
            Cursor::Arrow => IDC_ARROW,
            Cursor::Hand => IDC_HAND,
            Cursor::Text => IDC_IBEAM,
        };
        SetCursor(LoadCursorW(None, name).ok());
    }
}

/// The message Explorer broadcasts when it has made a new taskbar.
fn taskbar_created() -> u32 {
    thread_local!(static MESSAGE: OnceCell<u32> = const { OnceCell::new() });
    // SAFETY: the name is a constant.
    MESSAGE.with(|m| *m.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }))
}

/// An invisible window, destroyed with this value.
pub struct Window(HWND);

impl Window {
    /// A card: drawn with per-pixel transparency, and absent from Alt+Tab and
    /// the taskbar. Unless it takes focus, a click does not pull the keyboard
    /// away from the app in use.
    pub fn card(title: &str, takes_focus: bool) -> Result<Self> {
        let passive = if takes_focus {
            WINDOW_EX_STYLE(0)
        } else {
            WS_EX_NOACTIVATE
        };
        Self::create(title, WS_EX_LAYERED | passive)
    }

    /// In front of every other window, and typed in while it is open.
    pub fn popup(title: &str) -> Result<Self> {
        Self::create(title, WS_EX_LAYERED | WS_EX_TOPMOST)
    }

    /// Never shown: receives timers and broadcasts, or marks a place in the z-order.
    pub fn hidden(title: &str) -> Result<Self> {
        Self::create(title, WS_EX_NOACTIVATE)
    }

    /// An ordinary window, with a title bar and a button in the taskbar. `area`
    /// is all of it, in physical pixels.
    pub fn framed(title: &str, area: RECT) -> Result<Self> {
        let window = Self::create(title, WINDOW_EX_STYLE(0))?;
        // SAFETY: the window was just made, and everything else is plain numbers
        // and an icon that lives as long as the program.
        unsafe {
            #[expect(clippy::cast_possible_wrap, reason = "flags")]
            SetWindowLongPtrW(window.0, GWL_STYLE, WS_OVERLAPPEDWINDOW.0 as isize);
            SetWindowLongPtrW(window.0, GWL_EXSTYLE, 0);
            for (kind, side) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
                if let Some(icon) = app_icon(GetSystemMetrics(side)) {
                    let (kind, icon) = (WPARAM(kind as usize), LPARAM(icon.0 as isize));
                    SendMessageW(window.0, WM_SETICON, Some(kind), Some(icon));
                }
            }
            SetWindowPos(
                window.0,
                None,
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            )?;
        }
        Ok(window)
    }

    /// Gives the title bar the window's own colour, `0xBBGGRR`.
    pub fn color_title_bar(&self, dark: bool, color: u32) {
        let dark = BOOL::from(dark);
        // SAFETY: the values are locals, of the size that goes along. Older
        // versions of Windows know neither, and refuse.
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.0,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                size_of_u32::<BOOL>(),
            );
            let _ = DwmSetWindowAttribute(
                self.0,
                DWMWA_CAPTION_COLOR,
                (&raw const color).cast(),
                size_of_u32::<u32>(),
            );
        }
    }

    /// The size of the inside, in physical pixels.
    pub fn inside(&self) -> SIZE {
        client_size(self.0)
    }

    /// Has a part of the window painted again, or all of it. Soon, not at once.
    pub fn repaint(&self, part: Option<RECT>) {
        // SAFETY: the rectangle is a local.
        let _ = unsafe { InvalidateRect(Some(self.0), part.as_ref().map(std::ptr::from_ref), false) };
    }

    /// Brings the window back if it was made an icon, and to the front.
    pub fn restore(&self) {
        // SAFETY: as below.
        unsafe {
            if IsIconic(self.0).as_bool() {
                let _ = ShowWindow(self.0, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.0);
        }
    }

    fn create(title: &str, extra: WINDOW_EX_STYLE) -> Result<Self> {
        // SAFETY: the class structure and strings outlive the calls that read
        // them, and `procedure` has the signature Windows expects.
        unsafe {
            let module = GetModuleHandleW(None)?.into();
            let class = WNDCLASSEXW {
                cbSize: size_of_u32::<WNDCLASSEXW>(),
                style: CS_DBLCLKS,
                lpfnWndProc: Some(procedure),
                hInstance: module,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS,
                ..Default::default()
            };
            // Fails harmlessly from the second window on: the class is there.
            RegisterClassExW(&raw const class);
            let style = extra | WS_EX_TOOLWINDOW;
            CreateWindowExW(
                style,
                CLASS,
                &HSTRING::from(title),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module),
                None,
            )
            .map(Self)
        }
    }

    pub fn handle(&self) -> HWND {
        self.0
    }

    pub fn waker(&self) -> Waker {
        Waker(self.0.0 as isize)
    }

    /// Whether this is the window being typed in.
    pub fn is_active(&self) -> bool {
        // SAFETY: takes nothing.
        unsafe { GetForegroundWindow() == self.0 }
    }

    /// Sends this window every mouse message until the button is let go, even
    /// when the mouse has left it.
    pub fn capture_mouse(&self) {
        // SAFETY: the window is open for as long as this value lives. So it is below.
        unsafe { SetCapture(self.0) };
    }

    pub fn release_mouse() {
        // SAFETY: takes nothing. That nothing was captured is fine.
        let _ = unsafe { ReleaseCapture() };
    }

    /// Shows the window without activating it.
    pub fn show(&self) {
        // SAFETY: as above.
        let _ = unsafe { ShowWindow(self.0, SW_SHOWNOACTIVATE) };
    }

    pub fn hide(&self) {
        // SAFETY: as above.
        let _ = unsafe { ShowWindow(self.0, SW_HIDE) };
    }

    /// Shows the window and gives it the keyboard. Windows allows that only right
    /// after the user did something in this app, like pressing its hotkey.
    pub fn show_and_activate(&self) {
        // SAFETY: as above.
        unsafe {
            let _ = ShowWindow(self.0, SW_SHOW);
            let _ = SetForegroundWindow(self.0);
        }
    }

    /// From now on Alt+Space is this app's: `on_alt_space` hears of it. `None`
    /// if another program has it.
    pub fn take_alt_space(&self) -> Option<AltSpace> {
        // SAFETY: as above.
        unsafe { RegisterHotKey(Some(self.0), ALT_SPACE, MOD_ALT | MOD_NOREPEAT, VK_SPACE.0.into()) }
            .ok()
            .map(|()| AltSpace(self.0))
    }

    /// What a screen reader says for the window.
    pub fn set_title(&self, title: &str) {
        // SAFETY: as above; the text outlives the call.
        let _ = unsafe { SetWindowTextW(self.0, &HSTRING::from(title)) };
    }

    /// Runs `on_timer(id)` every `milliseconds`, starting over if it was running.
    pub fn start_timer(&self, id: usize, milliseconds: u32) {
        // SAFETY: as above; without a callback the timer arrives as a message.
        unsafe { SetTimer(Some(self.0), id, milliseconds, None) };
    }

    pub fn stop_timer(&self, id: usize) {
        // SAFETY: as above. That it was not running is fine.
        let _ = unsafe { KillTimer(Some(self.0), id) };
    }

    /// Whether some of it is in sight, going by a point in each quarter: not if other
    /// windows are in front of it.
    pub fn in_sight(&self) -> bool {
        let mut r = RECT::default();
        // SAFETY: as above; the rectangle is writable.
        if unsafe { GetWindowRect(self.0, &raw mut r) }.is_err() {
            return false;
        }
        let (x, y) = ((r.right - r.left) / 4, (r.bottom - r.top) / 4);
        [(1, 1), (3, 1), (1, 3), (3, 3)].iter().any(|(right, down)| {
            let point = POINT {
                x: r.left + right * x,
                y: r.top + down * y,
            };
            // SAFETY: takes a point by value.
            unsafe { WindowFromPoint(point) == self.0 }
        })
    }

    /// The top left corner, in physical pixels.
    pub fn position(&self) -> Result<POINT> {
        let mut r = RECT::default();
        // SAFETY: as above; the rectangle is writable.
        unsafe { GetWindowRect(self.0, &raw mut r) }?;
        Ok(POINT { x: r.left, y: r.top })
    }

    pub fn move_to(&self, to: POINT) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            SetWindowPos(
                self.0,
                None,
                to.x,
                to.y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        }
    }

    /// Behind every app window: the desktop layer.
    pub fn send_to_bottom(&self) {
        self.reorder(HWND_BOTTOM);
    }

    /// In front of the ordinary windows, without activating it.
    pub fn bring_to_top(&self) {
        self.reorder(HWND_TOP);
    }

    fn reorder(&self, after: HWND) {
        // SAFETY: as above.
        let _ = unsafe {
            SetWindowPos(
                self.0,
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
    }

    /// Lets the pressed mouse drag the window, and returns when it is let go.
    pub fn drag(&self) {
        // The low bits say the drag started on the title bar: follow the mouse.
        const FROM_CAPTION: usize = 2;
        // SAFETY: as above.
        unsafe {
            SendMessageW(
                self.0,
                WM_SYSCOMMAND,
                Some(WPARAM(SC_MOVE as usize | FROM_CAPTION)),
                None,
            )
        };
    }

    /// Shows a menu at the mouse and returns the id of what was picked. `owner`
    /// is the window it is about, which keeps the keyboard if it has it.
    pub fn popup_menu(&self, owner: &Self, items: &[MenuItem]) -> Result<Option<u32>> {
        // SAFETY: the menu is this function's own and destroyed before it returns.
        unsafe {
            let menu = CreatePopupMenu()?;
            for item in items {
                let _ = match item {
                    MenuItem::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, None),
                    MenuItem::Command { id, text, state } => {
                        let flags = MF_STRING
                            | match state {
                                ItemState::Plain => MF_STRING,
                                ItemState::Checked => MF_CHECKED,
                                ItemState::Disabled => MF_GRAYED,
                            };
                        AppendMenuW(menu, flags, *id as usize, &HSTRING::from(*text))
                    }
                };
            }
            let mut at = POINT::default();
            let _ = GetCursorPos(&raw mut at);
            // A menu opened from a thread that is not in the foreground does
            // not see the click that should dismiss it.
            if GetForegroundWindow() != owner.0 {
                let _ = SetForegroundWindow(self.0);
            }
            let picked = TrackPopupMenuEx(
                menu,
                (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
                at.x,
                at.y,
                self.0,
                None,
            );
            let _ = DestroyMenu(menu);
            Ok(u32::try_from(picked.0).ok().filter(|&id| id != 0))
        }
    }
}

/// This program's icon.
pub(super) fn app_icon(side: i32) -> Option<HICON> {
    /// Where `build.rs` puts it.
    const ID: PCWSTR = PCWSTR(std::ptr::without_provenance(1));
    // SAFETY: a resource id in place of a name is how resources are named by number.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        LoadImageW(Some(module.into()), ID, IMAGE_ICON, side, side, LR_DEFAULTCOLOR)
            .ok()
            .map(|image| HICON(image.0))
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: this is the only owner, on the thread that made the window.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// "NL"
const ALT_SPACE: i32 = 0x4e4c;

/// Alt+Space belongs to a window for as long as this value lives. The window has
/// to live longer.
pub struct AltSpace(HWND);

impl Drop for AltSpace {
    fn drop(&mut self) {
        // SAFETY: registered by the same thread.
        let _ = unsafe { UnregisterHotKey(Some(self.0), ALT_SPACE) };
    }
}

pub enum MenuItem {
    Separator,
    Command {
        id: u32,
        text: &'static str,
        state: ItemState,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemState {
    Plain,
    Checked,
    Disabled,
}

impl MenuItem {
    pub const fn new(id: u32, text: &'static str) -> Self {
        Self::Command {
            id,
            text,
            state: ItemState::Plain,
        }
    }
}

/// Watches which window is in front, for as long as this value lives.
pub struct ForegroundWatch(HWINEVENTHOOK);

impl ForegroundWatch {
    pub fn start() -> Option<Self> {
        unsafe extern "system" fn changed(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
            with_handler(|h| h.on_foreground());
        }
        // SAFETY: the callback is a plain function; out of context, it is
        // called on this thread, through the message loop.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        (!hook.is_invalid()).then_some(Self(hook))
    }
}

impl Drop for ForegroundWatch {
    fn drop(&mut self) {
        // SAFETY: a hook this value installed, on the same thread.
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

/// Watches every window of every program, for as long as this value lives.
pub struct DesktopWatch(Vec<HWINEVENTHOOK>);

impl DesktopWatch {
    const RANGES: [(u32, u32); 5] = [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        // Dragged, maybe to another monitor.
        (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    ];

    pub fn start() -> Self {
        unsafe extern "system" fn changed(
            _: HWINEVENTHOOK,
            event: u32,
            window: HWND,
            object: i32,
            child: i32,
            _: u32,
            _: u32,
        ) {
            // These are also sent for carets, for the mouse and for every button
            // in a window.
            if event >= EVENT_OBJECT_CREATE {
                if object != OBJID_WINDOW.0 || child != 0 {
                    return;
                }
                // SAFETY: a window that has gone has no parent, no more.
                if event != EVENT_OBJECT_DESTROY && unsafe { GetAncestor(window, GA_ROOT) } != window {
                    return;
                }
            }
            with_handler(|h| h.on_desktop_changed());
        }
        let hook = |(first, last)| {
            // SAFETY: as for the foreground, above.
            unsafe { SetWinEventHook(first, last, None, Some(changed), 0, 0, WINEVENT_OUTOFCONTEXT) }
        };
        Self(
            Self::RANGES
                .into_iter()
                .map(hook)
                .filter(|hook| !hook.is_invalid())
                .collect(),
        )
    }

    /// Whether Windows agreed to report everything that was asked for.
    pub fn sees_everything(&self) -> bool {
        self.0.len() == Self::RANGES.len()
    }
}

impl Drop for DesktopWatch {
    fn drop(&mut self) {
        for hook in &self.0 {
            // SAFETY: hooks this value installed, on the same thread.
            let _ = unsafe { UnhookWinEvent(*hook) };
        }
    }
}

/// Whether the desktop itself has been raised in front of `marker`, a window
/// that is always parked at the very back: that is what Show Desktop does.
pub fn desktop_is_above(marker: &Window) -> bool {
    let Some(mut window) = desktop_icon_host() else {
        return false;
    };
    // The bound is only there so that a list changing underneath cannot loop.
    for _ in 0..4096 {
        // SAFETY: a window that has gone makes this fail, no more.
        match unsafe { GetWindow(window, GW_HWNDNEXT) } {
            Ok(next) if next == marker.0 => return true,
            Ok(next) => window = next,
            Err(_) => return false,
        }
    }
    false
}

/// The top-level window with the desktop icons: `Progman`, or on some older
/// builds a `WorkerW`. `None` if Explorer is not running.
fn desktop_icon_host() -> Option<HWND> {
    // SAFETY: lookups by class name; the strings are static.
    unsafe {
        let has_icons =
            |window: HWND| FindWindowExW(Some(window), None, w!("SHELLDLL_DefView"), None).is_ok();
        let progman = FindWindowW(w!("Progman"), None).ok();
        if progman.is_some_and(has_icons) {
            return progman;
        }
        let mut worker = None;
        for _ in 0..256 {
            worker = FindWindowExW(None, worker, w!("WorkerW"), None).ok();
            match worker {
                Some(window) if has_icons(window) => return worker,
                Some(_) => {}
                None => break,
            }
        }
        progman
    }
}

/// Runs the thread's messages, and calls `signalled(i)` when `events[i]` is set,
/// until that returns false or the session ends.
pub fn run_messages(events: &[&Event], signalled: impl Fn(usize) -> bool) -> Result<()> {
    let handles: Vec<_> = events.iter().map(|e| e.handle()).collect();
    loop {
        // SAFETY: the events outlive the loop.
        let woke = unsafe {
            MsgWaitForMultipleObjectsEx(Some(&handles), u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        let index = woke.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if index < handles.len() {
            if !signalled(index) {
                return Ok(());
            }
        } else if index > handles.len() {
            return Err(Error::from_thread());
        }
        let mut message = MSG::default();
        // SAFETY: the message is filled in before it is passed on.
        unsafe {
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
    }
}

/// Ends [`run_messages`].
pub fn quit() {
    // SAFETY: posts to this thread's own queue.
    unsafe { PostQuitMessage(0) };
}

pub fn show_error(text: &str) {
    // SAFETY: the strings outlive the call, which returns when the box is closed.
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Nilam"), MB_ICONERROR) };
}
