//! What a screen reader is told about windows that draw everything themselves.
//!
//! A window lists what is in it, as [`Node`]s. Nothing is kept here: every
//! question that Windows' UI Automation has is answered from a new list, so that
//! the answer is never older than what is on the screen. Text boxes are the
//! exception. The text engine answers for them, down to the single word.
#![expect(
    unsafe_code,
    reason = "UI Automation is COM, and asks its questions through it"
)]
#![expect(non_snake_case, reason = "the interfaces are Windows' own")]

use std::rc::Rc;

use windows::Win32::Foundation::{E_NOTIMPL, HWND, LPARAM, LRESULT, POINT, RECT, S_OK, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{InitVariantFromDoubleArray, VARIANT, VT_I4, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::{
    IInvokeProvider, IInvokeProvider_Impl, IRangeValueProvider, IRangeValueProvider_Impl,
    IRawElementProviderFragment, IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple, IRawElementProviderSimple_Impl,
    IRawElementProviderWindowlessSite, IRawElementProviderWindowlessSite_Impl, ISelectionItemProvider,
    ISelectionItemProvider_Impl, ISelectionProvider, ISelectionProvider_Impl, IToggleProvider,
    IToggleProvider_Impl, NavigateDirection, NavigateDirection_FirstChild, NavigateDirection_LastChild,
    NavigateDirection_NextSibling, NavigateDirection_Parent, NavigateDirection_PreviousSibling,
    ProviderOptions, ProviderOptions_ServerSideProvider, ProviderOptions_UseComThreading,
    StructureChangeType_ChildrenInvalidated, ToggleState, ToggleState_Off, ToggleState_On,
    UIA_AutomationFocusChangedEventId, UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId,
    UIA_CONTROLTYPE_ID, UIA_CheckBoxControlTypeId, UIA_ControlTypePropertyId, UIA_E_ELEMENTNOTAVAILABLE,
    UIA_E_ELEMENTNOTENABLED, UIA_EVENT_ID, UIA_EditControlTypeId, UIA_HasKeyboardFocusPropertyId,
    UIA_HyperlinkControlTypeId, UIA_InvokePatternId, UIA_IsEnabledPropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId, UIA_ListControlTypeId,
    UIA_ListItemControlTypeId, UIA_NamePropertyId, UIA_PATTERN_ID, UIA_PROPERTY_ID,
    UIA_RadioButtonControlTypeId, UIA_RangeValuePatternId, UIA_RangeValueValuePropertyId,
    UIA_SelectionItem_ElementSelectedEventId, UIA_SelectionItemPatternId, UIA_SelectionPatternId,
    UIA_SliderControlTypeId, UIA_TextControlTypeId, UIA_TogglePatternId, UIA_ToggleToggleStatePropertyId,
    UiaAppendRuntimeId, UiaClientsAreListening, UiaHostProviderFromHwnd, UiaRaiseAutomationEvent,
    UiaRaiseAutomationPropertyChangedEvent, UiaRaiseStructureChangedEvent, UiaRect,
    UiaReturnRawElementProvider, UiaRootObjectId,
};
use windows::core::{BOOL, Error, HRESULT, IUnknown, Interface as _, Result};
use windows_core::{IUnknownImpl as _, implement};

use super::edit::EditBox;
use super::window::{self, Window, to_client};

/// The window itself, as the parent of what is in it.
pub const WINDOW: u32 = 0;

/// One thing in a window. The list is in reading order, parents first.
#[derive(Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts, as they are asked for"
)]
pub struct Node {
    /// Its own in this window, and the same for as long as the thing is there.
    pub id: u32,
    pub parent: u32,
    pub kind: Kind,
    /// What a screen reader says for it.
    pub name: String,
    /// In pixels, from the window's top left corner.
    pub area: RECT,
    pub is_enabled: bool,
    /// Whether the keyboard can be moved to it.
    pub can_focus: bool,
    pub is_focused: bool,
    /// Whether some of it can be seen.
    pub is_shown: bool,
}

#[derive(Clone)]
pub enum Kind {
    Text,
    Button,
    Link,
    Switch(bool),
    /// One of several that exclude each other.
    Choice(bool),
    List,
    Item(bool),
    Slider(Range),
    Edit(Rc<EditBox>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub small_step: f64,
    pub large_step: f64,
}

/// What a program does for its user to a node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Focus,
    /// Press it, switch it or select it.
    Press,
    SetValue(f64),
}

/// What to tell those who listen. The window has to have changed already.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Focused,
    Selected,
    Switched(bool),
    Value {
        from: f64,
        to: f64,
    },
    /// Things came or went.
    Contents,
}

impl Node {
    /// Something that is there, can be used and is not being used.
    pub fn new(id: u32, kind: Kind, name: impl Into<String>, area: RECT) -> Self {
        Self {
            id,
            parent: WINDOW,
            kind,
            name: name.into(),
            area,
            is_enabled: true,
            can_focus: false,
            is_focused: false,
            is_shown: true,
        }
    }

    fn control_type(&self) -> UIA_CONTROLTYPE_ID {
        match self.kind {
            Kind::Text => UIA_TextControlTypeId,
            Kind::Button => UIA_ButtonControlTypeId,
            Kind::Link => UIA_HyperlinkControlTypeId,
            Kind::Switch(_) => UIA_CheckBoxControlTypeId,
            Kind::Choice(_) => UIA_RadioButtonControlTypeId,
            Kind::List => UIA_ListControlTypeId,
            Kind::Item(_) => UIA_ListItemControlTypeId,
            Kind::Slider(_) => UIA_SliderControlTypeId,
            Kind::Edit(_) => UIA_EditControlTypeId,
        }
    }

    fn property(&self, property: UIA_PROPERTY_ID) -> Option<VARIANT> {
        #[expect(non_upper_case_globals, reason = "Windows' names")]
        Some(match property {
            UIA_ControlTypePropertyId => self.control_type().0.into(),
            UIA_NamePropertyId => self.name.as_str().into(),
            UIA_IsEnabledPropertyId => self.is_enabled.into(),
            UIA_IsKeyboardFocusablePropertyId => self.can_focus.into(),
            UIA_HasKeyboardFocusPropertyId => self.is_focused.into(),
            UIA_IsOffscreenPropertyId => (!self.is_shown).into(),
            _ => return None,
        })
    }

    /// Whether it answers to this pattern, which is one of [`Element`]'s interfaces.
    fn has(&self, pattern: UIA_PATTERN_ID) -> bool {
        match self.kind {
            Kind::Text | Kind::Edit(_) => false,
            Kind::Button | Kind::Link => pattern == UIA_InvokePatternId,
            Kind::Switch(_) => pattern == UIA_TogglePatternId,
            Kind::Choice(_) | Kind::Item(_) => pattern == UIA_SelectionItemPatternId,
            Kind::List => pattern == UIA_SelectionPatternId,
            Kind::Slider(_) => pattern == UIA_RangeValuePatternId,
        }
    }
}

/// Answers a program that asks what is in the window. `None` if the window has
/// nothing to say beyond its title.
pub(super) fn answer(window: HWND, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    #[expect(clippy::cast_possible_truncation, reason = "Windows passes 32 bits here")]
    let object = l.0 as i32;
    if object != UiaRootObjectId || nodes(window).is_empty() {
        return None;
    }
    let root: IRawElementProviderSimple = Root(window.0 as isize).into();
    // SAFETY: passes on exactly what Windows sent, with a provider of this window.
    Some(unsafe { UiaReturnRawElementProvider(window, w, l, &root) })
}

/// Does nothing unless somebody listens.
pub fn announce(window: &Window, id: u32, change: Change) {
    // SAFETY: takes nothing.
    if !unsafe { UiaClientsAreListening() }.as_bool() {
        return;
    }
    // Nobody waits for an answer, and there is nothing to do about a failure.
    let _ = raise(window.handle(), id, change);
}

fn raise(window: HWND, id: u32, change: Change) -> Result<()> {
    let (event, property) = match change {
        Change::Focused => (Some(UIA_AutomationFocusChangedEventId), None),
        Change::Selected => (Some(UIA_SelectionItem_ElementSelectedEventId), None),
        Change::Switched(on) => {
            let states = [!on, on].map(|on| VARIANT::from(state(on).0));
            (None, Some((UIA_ToggleToggleStatePropertyId, states)))
        }
        Change::Value { from, to } => {
            let values = [from, to].map(VARIANT::from);
            (None, Some((UIA_RangeValueValuePropertyId, values)))
        }
        Change::Contents => {
            let root: IRawElementProviderSimple = Root(window.0 as isize).into();
            let mut id = [UiaAppendRuntimeId.cast_signed(), WINDOW.cast_signed()];
            // SAFETY: the id is only read, whatever the signature says.
            return unsafe {
                UiaRaiseStructureChangedEvent(
                    &root,
                    StructureChangeType_ChildrenInvalidated,
                    id.as_mut_ptr(),
                    2,
                )
            };
        }
    };
    let provider: IRawElementProviderSimple = fragment(window, id)?.cast()?;
    if let Some(event) = event {
        raise_event(&provider, event)?;
    }
    if let Some((property, [from, to])) = property {
        // SAFETY: the provider and the values outlive the call.
        unsafe { UiaRaiseAutomationPropertyChangedEvent(&provider, property, &from, &to) }?;
    }
    Ok(())
}

fn raise_event(provider: &IRawElementProviderSimple, event: UIA_EVENT_ID) -> Result<()> {
    // SAFETY: the provider outlives the call.
    unsafe { UiaRaiseAutomationEvent(provider, event) }
}

fn nodes(window: HWND) -> Vec<Node> {
    window::ask(|handler| handler.contents(window)).unwrap_or_default()
}

fn node(window: HWND, id: u32) -> Result<Node> {
    let found = nodes(window).into_iter().find(|node| node.id == id);
    found.ok_or_else(|| failure(UIA_E_ELEMENTNOTAVAILABLE))
}

fn request(window: HWND, id: u32, request: Request) -> Result<()> {
    if !node(window, id)?.is_enabled {
        return Err(failure(UIA_E_ELEMENTNOTENABLED));
    }
    window::ask(|handler| handler.on_request(window, id, request))
        .ok_or_else(|| failure(UIA_E_ELEMENTNOTAVAILABLE))
}

fn failure(code: u32) -> Error {
    Error::from_hresult(HRESULT(code.cast_signed()))
}

/// The answer to a question for something that is not there: null, and no error.
fn nothing() -> Error {
    Error::empty()
}

fn state(on: bool) -> ToggleState {
    if on { ToggleState_On } else { ToggleState_Off }
}

fn on_screen(window: HWND, area: RECT) -> UiaRect {
    let mut corner = POINT {
        x: area.left,
        y: area.top,
    };
    // SAFETY: the point is a local.
    let _ = unsafe { ClientToScreen(window, &raw mut corner) };
    UiaRect {
        left: corner.x.into(),
        top: corner.y.into(),
        width: (area.right - area.left).into(),
        height: (area.bottom - area.top).into(),
    }
}

fn contains(area: &RECT, at: POINT) -> bool {
    (area.left..area.right).contains(&at.x) && (area.top..area.bottom).contains(&at.y)
}

/// The provider of a node, or of the window.
fn fragment(window: HWND, id: u32) -> Result<IRawElementProviderFragment> {
    if id == WINDOW {
        return Ok(Root(window.0 as isize).into());
    }
    provider(window, &node(window, id)?)
}

fn provider(window: HWND, node: &Node) -> Result<IRawElementProviderFragment> {
    if let Kind::Edit(editor) = &node.kind {
        return editor.provider(node.id)?.cast();
    }
    Ok(Element {
        window: window.0 as isize,
        id: node.id,
    }
    .into())
}

/// What lies next to a node, or in it.
fn neighbour(window: HWND, id: u32, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
    let nodes = nodes(window);
    let parent = |id: u32| nodes.iter().find(|node| node.id == id).map(|node| node.parent);
    if direction == NavigateDirection_Parent {
        return fragment(window, parent(id).ok_or_else(nothing)?);
    }
    let inside = |id: u32| nodes.iter().filter(move |node| node.parent == id);
    let found = if direction == NavigateDirection_FirstChild {
        inside(id).next()
    } else if direction == NavigateDirection_LastChild {
        inside(id).next_back()
    } else {
        let mut siblings = inside(parent(id).ok_or_else(nothing)?);
        if direction == NavigateDirection_NextSibling {
            siblings.skip_while(|node| node.id != id).nth(1)
        } else if direction == NavigateDirection_PreviousSibling {
            let mut before = None;
            siblings.find(|node| {
                let is_it = node.id == id;
                if !is_it {
                    before = Some(*node);
                }
                is_it
            });
            before
        } else {
            None
        }
    };
    provider(window, found.ok_or_else(nothing)?)
}

/// The window's own id is left to Windows, and this comes after it.
fn runtime_id(id: u32) -> *mut SAFEARRAY {
    let parts = [UiaAppendRuntimeId.cast_signed(), id.cast_signed()];
    // SAFETY: an array of two whole numbers, which both calls agree on. Whoever
    // asked for the id frees it.
    unsafe {
        let array = SafeArrayCreateVector(VT_I4, 0, 2);
        for (index, part) in (0..).zip(&parts) {
            let _ = SafeArrayPutElement(array, &raw const index, std::ptr::from_ref(part).cast());
        }
        array
    }
}

fn options() -> ProviderOptions {
    // Called on the thread of the window, like everything else here.
    ProviderOptions(ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0)
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    Agile = false
)]
struct Root(isize);

impl Root_Impl {
    fn window(&self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        Err(nothing())
    }

    fn GetPropertyValue(&self, _: UIA_PROPERTY_ID) -> Result<VARIANT> {
        // The title and the like, which Windows knows itself.
        Ok(VARIANT::default())
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: a window that has gone is refused.
        unsafe { UiaHostProviderFromHwnd(self.window()) }
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        if direction == NavigateDirection_FirstChild || direction == NavigateDirection_LastChild {
            return neighbour(self.window(), WINDOW, direction);
        }
        Err(nothing())
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Err(nothing())
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(UiaRect::default())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Err(nothing())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.to_object().to_interface())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        #[expect(clippy::cast_possible_truncation, reason = "a place on the screen")]
        let screen = POINT {
            x: x as i32,
            y: y as i32,
        };
        let at = to_client(self.window(), screen);
        // What lies in something comes after it.
        let found = nodes(self.window())
            .into_iter()
            .rfind(|node| node.is_shown && contains(&node.area, at));
        provider(self.window(), &found.ok_or_else(nothing)?)
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let found = nodes(self.window()).into_iter().find(|node| node.is_focused);
        provider(self.window(), &found.ok_or_else(nothing)?)
    }
}

/// Has every pattern there is, and hands out those its node has.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider,
    IToggleProvider,
    ISelectionProvider,
    ISelectionItemProvider,
    IRangeValueProvider,
    Agile = false
)]
struct Element {
    window: isize,
    id: u32,
}

impl Element_Impl {
    fn window(&self) -> HWND {
        HWND(self.window as *mut _)
    }

    fn node(&self) -> Result<Node> {
        node(self.window(), self.id)
    }

    fn request(&self, what: Request) -> Result<()> {
        request(self.window(), self.id, what)
    }

    fn range(&self) -> Result<Range> {
        match self.node()?.kind {
            Kind::Slider(range) => Ok(range),
            _ => Err(failure(UIA_E_ELEMENTNOTAVAILABLE)),
        }
    }
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        if self.node()?.has(pattern) {
            Ok(self.to_object().to_interface())
        } else {
            Err(nothing())
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let node = self.node()?;
        // An empty one means that it is not known here.
        Ok(node.property(property).unwrap_or_default())
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(nothing())
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        neighbour(self.window(), self.id, direction)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(runtime_id(self.id))
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(on_screen(self.window(), self.node()?.area))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Err(nothing())
    }

    fn SetFocus(&self) -> Result<()> {
        self.request(Request::Focus)
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root(self.window).into())
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        if !self.node()?.is_enabled {
            return Err(failure(UIA_E_ELEMENTNOTENABLED));
        }
        // Whoever asks does not wait for the button to be done: it may open a
        // window, or close this one.
        window::request_later(self.window(), self.id, Request::Press);
        Ok(())
    }
}

impl IToggleProvider_Impl for Element_Impl {
    fn Toggle(&self) -> Result<()> {
        self.request(Request::Press)
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(state(matches!(self.node()?.kind, Kind::Switch(true))))
    }
}

impl ISelectionProvider_Impl for Element_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        let mut nodes = nodes(self.window()).into_iter();
        let selected = nodes.find(|node| node.parent == self.id && matches!(node.kind, Kind::Item(true)));
        let provider = selected
            .map(|node| provider(self.window(), &node)?.cast::<IUnknown>())
            .transpose()?;
        let first = 0;
        // SAFETY: an array of COM objects, which adds its own reference to each.
        unsafe {
            let array = SafeArrayCreateVector(VT_UNKNOWN, 0, provider.is_some().into());
            if let Some(provider) = provider {
                SafeArrayPutElement(array, &raw const first, provider.as_raw())?;
            }
            Ok(array)
        }
    }

    fn CanSelectMultiple(&self) -> Result<BOOL> {
        Ok(false.into())
    }

    fn IsSelectionRequired(&self) -> Result<BOOL> {
        Ok(false.into())
    }
}

impl ISelectionItemProvider_Impl for Element_Impl {
    fn Select(&self) -> Result<()> {
        self.request(Request::Press)
    }

    fn AddToSelection(&self) -> Result<()> {
        self.Select()
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        // One of them is always selected.
        Err(failure(UIA_E_ELEMENTNOTENABLED))
    }

    fn IsSelected(&self) -> Result<BOOL> {
        Ok(matches!(self.node()?.kind, Kind::Item(true) | Kind::Choice(true)).into())
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        let node = self.node()?;
        match node.kind {
            Kind::Item(_) => fragment(self.window(), node.parent)?.cast(),
            _ => Err(nothing()),
        }
    }
}

impl IRangeValueProvider_Impl for Element_Impl {
    fn SetValue(&self, value: f64) -> Result<()> {
        self.request(Request::SetValue(value))
    }

    fn Value(&self) -> Result<f64> {
        self.range().map(|range| range.value)
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok((!self.node()?.is_enabled).into())
    }

    fn Maximum(&self) -> Result<f64> {
        self.range().map(|range| range.max)
    }

    fn Minimum(&self) -> Result<f64> {
        self.range().map(|range| range.min)
    }

    fn LargeChange(&self) -> Result<f64> {
        self.range().map(|range| range.large_step)
    }

    fn SmallChange(&self) -> Result<f64> {
        self.range().map(|range| range.small_step)
    }
}

/// Where the text engine asks for what it does not know, which is all but the text.
#[windows_core::interface("f2fb5cc0-b5a9-437f-9ba2-47632082269f")]
unsafe trait IRicheditUiaOverrides: windows_core::IUnknown {
    unsafe fn GetPropertyOverrideValue(&self, property: i32, value: *mut VARIANT) -> HRESULT;
}

/// Where a text box is among the other things in its window.
#[implement(IRawElementProviderWindowlessSite, IRicheditUiaOverrides, Agile = false)]
pub(super) struct Site {
    pub window: isize,
    pub id: u32,
}

impl IRawElementProviderWindowlessSite_Impl for Site_Impl {
    fn GetAdjacentFragment(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        neighbour(HWND(self.window as *mut _), self.id, direction)
    }

    fn GetRuntimeIdPrefix(&self) -> Result<*mut SAFEARRAY> {
        Ok(runtime_id(self.id))
    }
}

impl IRicheditUiaOverrides_Impl for Site_Impl {
    unsafe fn GetPropertyOverrideValue(&self, property: i32, value: *mut VARIANT) -> HRESULT {
        let window = HWND(self.window as *mut _);
        let answer = node(window, self.id).ok().and_then(|node| {
            let property = UIA_PROPERTY_ID(property);
            if property != UIA_BoundingRectanglePropertyId {
                return node.property(property);
            }
            // The engine wants the edges, and works out the width itself.
            let at = on_screen(window, node.area);
            let edges = [at.left, at.top, at.left + at.width, at.top + at.height];
            // SAFETY: the numbers are copied.
            unsafe { InitVariantFromDoubleArray(&edges) }.ok()
        });
        // Without one, the engine's own answer is used.
        let Some(answer) = answer else { return E_NOTIMPL };
        // SAFETY: the engine passes a place for the answer.
        unsafe { value.write(answer) };
        S_OK
    }
}

// SAFETY, for every block below: plain calls to objects that the test holds, on the
// thread that made them.
#[cfg(test)]
#[expect(clippy::undocumented_unsafe_blocks, reason = "documented once, above")]
mod tests {
    use std::cell::RefCell;

    use super::super::background::Com;
    use super::super::canvas::{Area, Color};
    use super::super::edit::{Lines, Style};
    use super::super::window::{Handler, set_handler};
    use super::*;
    use windows::Win32::UI::Accessibility::{
        ITextProvider, IValueProvider, UIA_TextPatternId, UIA_ValuePatternId,
    };

    /// A window with one of everything.
    struct Form {
        window: Window,
        requests: RefCell<Vec<(u32, Request)>>,
        editor: Rc<EditBox>,
    }

    impl Form {
        fn open() -> Rc<Self> {
            let window = Window::popup("form").unwrap();
            let style = Style {
                size: 14.0,
                lines: Lines::One(20),
                text: 0,
                selection: 0,
                caret: Color::argb(0xffff_ffff),
            };
            let editor = EditBox::new(&window, Area::new(0.0, 0.0, 100.0, 20.0), style, 1.0).unwrap();
            editor.set_text("Kozhikode").unwrap();
            Rc::new(Self {
                window,
                requests: RefCell::default(),
                editor: Rc::new(editor),
            })
        }

        fn asked(&self) -> Vec<(u32, Request)> {
            self.requests.take()
        }
    }

    impl Handler for Form {
        fn contents(&self, _: HWND) -> Vec<Node> {
            let range = Range {
                value: 80.0,
                min: 40.0,
                max: 100.0,
                small_step: 5.0,
                large_step: 10.0,
            };
            let kinds = [
                Kind::Text,
                Kind::Edit(self.editor.clone()),
                Kind::Switch(true),
                Kind::List,
                Kind::Item(false),
                Kind::Item(true),
                Kind::Slider(range),
                Kind::Button,
            ];
            let node = |(id, kind): (i32, Kind)| {
                let area = RECT {
                    left: 0,
                    top: id * 20,
                    right: 100,
                    bottom: id * 20 + 20,
                };
                let id = id.unsigned_abs();
                Node {
                    parent: if (5..=6).contains(&id) { 4 } else { WINDOW },
                    is_enabled: id != 8,
                    is_focused: id == 2,
                    ..Node::new(id, kind, format!("node {id}"), area)
                }
            };
            (1..).zip(kinds).map(node).collect()
        }

        fn on_request(&self, _: HWND, node: u32, request: Request) {
            self.requests.borrow_mut().push((node, request));
        }
    }

    fn name(of: &IRawElementProviderFragment) -> String {
        let simple: IRawElementProviderSimple = of.cast().unwrap();
        // SAFETY: a call on this thread, and so is every one below.
        let name = unsafe { simple.GetPropertyValue(UIA_NamePropertyId) }.unwrap();
        String::from_utf16_lossy(&windows::core::BSTR::try_from(&name).unwrap())
    }

    fn step(from: &IRawElementProviderFragment, to: NavigateDirection) -> Option<String> {
        unsafe { from.Navigate(to) }.ok().map(|next| name(&next))
    }

    fn pattern<T: windows::core::Interface>(
        of: &IRawElementProviderFragment,
        id: UIA_PATTERN_ID,
    ) -> Option<T> {
        let simple: IRawElementProviderSimple = of.cast().unwrap();
        unsafe { simple.GetPatternProvider(id) }
            .ok()
            .map(|pattern| pattern.cast().unwrap())
    }

    #[test]
    fn a_window_is_read_from_top_to_bottom() {
        let _com = Com::start().unwrap();
        let form = Form::open();
        let _handler = set_handler(form.clone());
        let part = |id| fragment(form.window.handle(), id).unwrap();
        let root = part(WINDOW);
        assert_eq!(
            step(&root, NavigateDirection_FirstChild).as_deref(),
            Some("node 1")
        );
        assert_eq!(
            step(&root, NavigateDirection_LastChild).as_deref(),
            Some("node 8")
        );
        let mut at = unsafe { root.Navigate(NavigateDirection_FirstChild) }.unwrap();
        let mut names = vec![name(&at)];
        while let Ok(next) = unsafe { at.Navigate(NavigateDirection_NextSibling) } {
            names.push(name(&next));
            at = next;
        }
        assert_eq!(
            names,
            ["node 1", "node 2", "node 3", "node 4", "node 7", "node 8"]
        );
        assert_eq!(
            step(&part(3), NavigateDirection_PreviousSibling).as_deref(),
            Some("node 2")
        );
        assert_eq!(
            step(&part(4), NavigateDirection_FirstChild).as_deref(),
            Some("node 5")
        );
        assert_eq!(
            step(&part(6), NavigateDirection_Parent).as_deref(),
            Some("node 4")
        );
        assert_eq!(step(&part(6), NavigateDirection_NextSibling), None);
        assert!(fragment(form.window.handle(), 9).is_err());

        let root: IRawElementProviderFragmentRoot = root.cast().unwrap();
        assert_eq!(name(&unsafe { root.GetFocus() }.unwrap()), "node 2");
        assert_eq!(
            name(&unsafe { root.ElementProviderFromPoint(50.0, 130.0) }.unwrap()),
            "node 6"
        );
        assert!(unsafe { root.ElementProviderFromPoint(150.0, 130.0) }.is_err());
    }

    #[test]
    fn each_kind_can_be_used_as_what_it_is() {
        let _com = Com::start().unwrap();
        let form = Form::open();
        let _handler = set_handler(form.clone());
        let part = |id| fragment(form.window.handle(), id).unwrap();

        let toggle: IToggleProvider = pattern(&part(3), UIA_TogglePatternId).unwrap();
        assert_eq!(unsafe { toggle.ToggleState() }.unwrap(), ToggleState_On);
        unsafe { toggle.Toggle() }.unwrap();
        let item: ISelectionItemProvider = pattern(&part(5), UIA_SelectionItemPatternId).unwrap();
        assert!(!unsafe { item.IsSelected() }.unwrap().as_bool());
        unsafe { item.Select() }.unwrap();
        let slider: IRangeValueProvider = pattern(&part(7), UIA_RangeValuePatternId).unwrap();
        assert_eq!(
            unsafe { (slider.Minimum(), slider.Value()) },
            (Ok(40.0), Ok(80.0))
        );
        unsafe { slider.SetValue(55.0) }.unwrap();
        unsafe { part(7).SetFocus() }.unwrap();
        assert_eq!(
            form.asked(),
            [
                (3, Request::Press),
                (5, Request::Press),
                (7, Request::SetValue(55.0)),
                (7, Request::Focus)
            ]
        );
        // The button is there, but not to be used now.
        let button: IInvokeProvider = pattern(&part(8), UIA_InvokePatternId).unwrap();
        assert!(unsafe { button.Invoke() }.is_err());
        assert!(pattern::<IUnknown>(&part(1), UIA_InvokePatternId).is_none());
        assert!(pattern::<IUnknown>(&part(8), UIA_TogglePatternId).is_none());
    }

    #[test]
    fn a_text_box_speaks_for_itself_and_is_in_its_place() {
        let _com = Com::start().unwrap();
        let form = Form::open();
        let _handler = set_handler(form.clone());
        let part = fragment(form.window.handle(), 2).unwrap();
        let value: IValueProvider = pattern(&part, UIA_ValuePatternId).unwrap();
        assert_eq!(
            String::from_utf16_lossy(&unsafe { value.Value() }.unwrap()),
            "Kozhikode"
        );
        let text: ITextProvider = pattern(&part, UIA_TextPatternId).unwrap();
        let all = unsafe { text.DocumentRange().unwrap().GetText(4) }.unwrap();
        assert_eq!(String::from_utf16_lossy(&all), "Kozh");
        let at = unsafe { part.BoundingRectangle() }.unwrap();
        assert_eq!([at.left, at.top, at.width, at.height], [0.0, 40.0, 100.0, 20.0]);
        assert_eq!(
            step(&part, NavigateDirection_NextSibling).as_deref(),
            Some("node 3")
        );
        assert_eq!(
            step(&part, NavigateDirection_PreviousSibling).as_deref(),
            Some("node 1")
        );
    }

    /// A screen reader may keep what it was given for longer than the window is there.
    #[test]
    fn what_was_handed_out_outlives_the_window() {
        let _com = Com::start().unwrap();
        let form = Form::open();
        let handler = set_handler(form.clone());
        let (text, switch) = (2, 3);
        let kept = [text, switch].map(|id| fragment(form.window.handle(), id).unwrap());
        let value: IValueProvider = pattern(&kept[0], UIA_ValuePatternId).unwrap();
        drop(form);
        drop(handler);
        assert!(unsafe { kept[1].BoundingRectangle() }.is_err());
        // Whatever these answer, they do.
        let _ = unsafe { (value.Value(), kept[0].BoundingRectangle()) };
    }
}
