//! What the settings window looks like.

use nilam_core::palette::Palette;
use windows::core::Result;

use super::form::{Control, Form};
use super::movement::Scroll;
use super::page::{FOOTER_HEIGHT, Grid, Look, PLACE_HEIGHT, Page, SCROLL_BAR_WIDTH, Style, moved};
use crate::platform::canvas::{Area, Canvas, Color, Family, Font, Weight};
use crate::platform::edit::EditBox;

/// What cannot be used keeps 45% of its colours.
const VEIL: u8 = 140;

/// What the mouse and the keyboard are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attention {
    pub hovered: Option<Hovered>,
    /// The mouse button or the space bar is held down on it.
    pub pressed: Option<Control>,
    pub focused: Option<Control>,
    /// The keyboard was used last, so the user wants to see where it is.
    pub shows_focus: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hovered {
    Control(Control),
    /// The part of a slider that can be dragged.
    SliderThumb(Control),
    PageThumb,
    PlacesThumb,
}

impl Attention {
    fn is_on(&self, control: Option<Control>) -> bool {
        let hovered = match self.hovered {
            Some(Hovered::Control(control) | Hovered::SliderThumb(control)) => Some(control),
            _ => None,
        };
        control.is_some() && hovered == control
    }

    fn is_pressed(&self, control: Option<Control>) -> bool {
        control.is_some() && self.pressed == control
    }
}

pub struct Scene<'a> {
    pub form: &'a Form,
    pub page: &'a Page,
    pub palette: Palette,
    pub grid: Grid,
    pub attention: Attention,
    pub scroll: Scroll,
    pub places: Scroll,
    pub city: &'a EditBox,
    pub folder: &'a EditBox,
}

// ---- places the mouse needs to know, too ------------------------------------------

/// Where the thumb of the page's scroll bar moves.
pub fn page_bar(page: &Page) -> Area {
    let view = page.view;
    bar_of(Area::new(
        view.left + view.width - SCROLL_BAR_WIDTH,
        view.top,
        SCROLL_BAR_WIDTH,
        view.height,
    ))
}

fn bar_of(all: Area) -> Area {
    const END: f32 = 4.0;
    Area {
        top: all.top + END,
        height: all.height - 2.0 * END,
        ..all
    }
}

/// The inside of the list of places.
pub fn places_view(list: Area, grid: Grid) -> Area {
    let hair = grid.hair();
    Area::new(
        list.left + hair,
        list.top + hair,
        list.width - 1.5 * hair,
        list.height - 1.5 * hair,
    )
}

pub fn places_bar(view: Area) -> Area {
    bar_of(Area {
        left: view.left + view.width - SCROLL_BAR_WIDTH,
        width: SCROLL_BAR_WIDTH,
        ..view
    })
}

/// One place in the list, whether it can be seen or not.
pub fn place_row(view: Area, places: Scroll, index: usize) -> Area {
    #[expect(clippy::cast_precision_loss, reason = "a handful of places")]
    let top = index as f32 * PLACE_HEIGHT - places.offset;
    let bar = if places.is_needed() { SCROLL_BAR_WIDTH } else { 0.0 };
    Area::new(view.left, view.top + top, view.width - bar, PLACE_HEIGHT)
}

/// The part of a slider that can be dragged.
pub fn slider_thumb(slider: Area, way: f32, grid: Grid) -> Area {
    const SIDE: f32 = 20.0;
    let left = slider.left + grid.snap((slider.width - SIDE) * way);
    grid.area(left, slider.top + (slider.height - SIDE) / 2.0, SIDE, SIDE)
}

/// Where the text in a text box is.
pub fn text_area(input: Area, control: Control, grid: Grid) -> Area {
    // The search button lies on the end of the city's.
    let end = if control == Control::City { 40.667 } else { 11.333 };
    let left = 13.333;
    grid.area(input.left + left, input.top + 8.0, input.width - left - end, 20.0)
}

impl Scene<'_> {
    pub fn paint(&self, canvas: &Canvas) -> Result<()> {
        let (page, palette) = (self.page, &self.palette);
        let all = Area::new(
            page.view.left,
            page.view.top,
            page.view.width,
            page.view.height + 200.0,
        );
        canvas.fill_rounded(all, 0.0, Color::argb(palette.background))?;
        canvas.clipped(page.view, |canvas| {
            for block in &page.blocks {
                let area = moved(block.area, -self.scroll.offset);
                // The focus is shown around a control.
                if !canvas.shows(outside(area, 5.0)) {
                    continue;
                }
                let draw = |canvas: &Canvas| {
                    for part in &block.parts {
                        self.part(
                            canvas,
                            &part.look,
                            moved(part.area, -self.scroll.offset),
                            part.control,
                        )?;
                    }
                    Ok(())
                };
                usable(canvas, area, block.is_enabled, palette.background, draw)?;
            }
            self.focus(canvas, false)?;
            if page.has_scroll_bar {
                self.scroll_bar(canvas, self.scroll, page_bar(page), Hovered::PageThumb)?;
            }
            Ok(())
        })?;

        let footer = Area::new(
            0.0,
            page.view.top + page.view.height,
            page.view.width,
            FOOTER_HEIGHT + 1.0,
        );
        canvas.fill_rounded(footer, 0.0, Color::argb(palette.footer))?;
        let line = Area {
            height: self.grid.hair(),
            ..footer
        };
        canvas.fill_rounded(line, 0.0, Color::argb(palette.divider))?;
        for part in &page.footer {
            self.part(canvas, &part.look, part.area, part.control)?;
        }
        self.focus(canvas, true)
    }

    fn part(&self, canvas: &Canvas, look: &Look, area: Area, control: Option<Control>) -> Result<()> {
        let palette = &self.palette;
        let is_enabled = control.is_none_or(|control| self.form.is_enabled(control));
        let is_hovered = is_enabled && self.attention.is_on(control);
        let is_pressed = is_enabled && self.attention.is_pressed(control);
        match look {
            Look::Card => {
                let fill = match (is_pressed, is_hovered) {
                    (true, _) => palette.card_pressed,
                    (_, true) => palette.card_hover,
                    _ => palette.card,
                };
                let stroke = if is_hovered {
                    palette.hover_stroke
                } else {
                    palette.stroke
                };
                self.framed(canvas, area, 6.0, fill, stroke)
            }
            Look::Text(text, style) => {
                let lines = canvas.paragraph(text, style.font(), area.width)?;
                canvas.draw(&lines, area.left, area.top, Color::argb(self.ink(*style)))
            }
            Look::Line(text, style) => {
                let line = canvas.line_within(text, style.font(), area.width)?;
                let left = if *style == Style::Value {
                    self.grid.snap(area.left + area.width - line.width)
                } else {
                    area.left
                };
                canvas.draw(&line, left, area.top, Color::argb(self.ink(*style)))
            }
            Look::Link(text, style) => {
                let color = Color::argb(palette.accent);
                let line = canvas.line(text, style.font())?;
                canvas.draw(&line, area.left, area.top, color)?;
                if is_hovered {
                    let top = self.grid.snap(area.top + style.font().size * 1.2);
                    let under = Area::new(area.left, top, line.width, self.grid.hair());
                    canvas.fill_rounded(under, 0.0, color)?;
                }
                Ok(())
            }
            Look::Glyph(glyph) => self.glyph(canvas, *glyph, 18.0, area, palette.text),
            Look::Badge(glyph) => {
                canvas.fill_rounded(area, 6.0, Color::argb(palette.accent_soft))?;
                self.glyph(canvas, *glyph, 16.0, area, palette.accent)
            }
            Look::Switch { word } => self.switch(canvas, area, control, *word, is_hovered),
            Look::ChoiceBox => self.framed(canvas, area, 6.0, palette.control, palette.control_stroke),
            Look::Choice(text) => {
                let is_chosen = control.and_then(|control| self.form.is_on(control)) == Some(true);
                let (fill, ink) = match (is_chosen, is_hovered) {
                    (true, true) => (Some(palette.accent_hover), palette.on_accent),
                    (true, false) => (Some(palette.accent), palette.on_accent),
                    (false, true) => (Some(palette.control_hover), palette.control_text),
                    (false, false) => (None, palette.control_text),
                };
                if let Some(fill) = fill {
                    canvas.fill_rounded(area, 4.0, Color::argb(fill))?;
                }
                self.centered(canvas, text, area, (14.0, 4.0), ink)
            }
            Look::Button { text, is_accent } => {
                let (fill, stroke, ink) = match (is_accent, is_pressed, is_hovered) {
                    (true, false, false) => (palette.accent, palette.accent, palette.on_accent),
                    (true, ..) => (palette.accent_hover, palette.accent_hover, palette.on_accent),
                    (false, true, _) => (palette.control_pressed, palette.control_stroke, palette.text_dim),
                    (false, _, true) => (
                        palette.control_hover,
                        palette.control_stroke,
                        palette.control_text,
                    ),
                    _ => (palette.control, palette.control_stroke, palette.control_text),
                };
                usable(canvas, area, is_enabled, palette.card, |canvas| {
                    self.framed(canvas, area, 4.0, fill, stroke)?;
                    self.centered(canvas, text, area, (17.0, 5.333), ink)
                })
            }
            Look::Bare(glyph) => {
                let (fill, ink) = match (is_pressed, is_hovered) {
                    (true, _) => (Some(palette.control_pressed), palette.text_dim),
                    (_, true) => (Some(palette.control_hover), palette.control_text),
                    _ => (None, palette.control_text),
                };
                // It lies in the text box for the city.
                usable(canvas, area, is_enabled, palette.input, |canvas| {
                    if let Some(fill) = fill {
                        canvas.fill_rounded(area.inset(self.grid.hair()), 3.5, Color::argb(fill))?;
                    }
                    // As with other buttons, what is in it counts as a pixel smaller.
                    let pixel = 1.0 / self.grid.0;
                    let room = Area::new(area.left, area.top, area.width + pixel, area.height + pixel);
                    self.glyph(canvas, *glyph, 14.0, room, ink)
                })
            }
            Look::Input(hint) => self.input(canvas, area, control, hint),
            Look::Places => self.places(canvas, area),
            Look::Slider => self.slider(canvas, area, control),
        }
    }

    const fn ink(&self, style: Style) -> u32 {
        match style {
            Style::Heading | Style::Section | Style::Title => self.palette.text,
            Style::Intro | Style::Small | Style::Value => self.palette.text_dim,
        }
    }

    /// A rounded area with a thin line around it.
    fn framed(&self, canvas: &Canvas, area: Area, radius: f32, fill: u32, stroke: u32) -> Result<()> {
        let hair = self.grid.hair();
        canvas.fill_rounded(area, radius + hair / 2.0, Color::argb(stroke))?;
        // Drawn over the other, a translucent one would come out darker.
        if fill != stroke {
            canvas.fill_rounded(area.inset(hair), radius - hair / 2.0, Color::argb(fill))?;
        }
        Ok(())
    }

    fn glyph(&self, canvas: &Canvas, glyph: char, size: f32, area: Area, ink: u32) -> Result<()> {
        let font = Font {
            family: Family::Icons,
            size,
            weight: Weight::Regular,
        };
        let line = canvas.line(glyph.encode_utf8(&mut [0; 4]), font)?;
        let left = self.grid.snap(area.left) + self.grid.half_up((area.width - line.width) / 2.0);
        let top = self.grid.snap(area.top) + self.grid.half_up((area.height - line.height) / 2.0);
        canvas.draw(&line, left, top, Color::argb(ink))
    }

    /// Text in the middle, but never closer to the edges than `padding`.
    fn centered(
        &self,
        canvas: &Canvas,
        text: &str,
        area: Area,
        (padding, top): (f32, f32),
        ink: u32,
    ) -> Result<()> {
        let line = canvas.line(text, Style::Title.font())?;
        // The original takes the text for a pixel narrower than it makes room for.
        let pixel = 1.0 / self.grid.0;
        let width = line.width - pixel;
        let left = ((area.width - width) / 2.0).max(padding);
        let left = if left < padding + pixel { padding } else { left };
        let left = self.grid.snap(area.left + left);
        canvas.draw(&line, left, self.grid.snap(area.top + top), Color::argb(ink))
    }

    fn switch(
        &self,
        canvas: &Canvas,
        area: Area,
        control: Option<Control>,
        word: bool,
        is_hovered: bool,
    ) -> Result<()> {
        let palette = &self.palette;
        let is_on = control.and_then(|control| self.form.is_on(control)) == Some(true);
        let (track, stroke, knob) = if is_on {
            (palette.accent, palette.accent, palette.on_accent)
        } else {
            (palette.control, palette.toggle_off, palette.toggle_off)
        };
        self.framed(canvas, area, 10.0, track, stroke)?;
        let (side, margin) = if is_hovered { (14.0, 3.0) } else { (12.0, 4.0) };
        let left = if is_on {
            area.left + area.width - margin - side
        } else {
            area.left + margin
        };
        let knob_area = Area::new(left, area.top + margin, side, side);
        canvas.fill_rounded(knob_area, side / 2.0, Color::argb(knob))?;
        if word {
            let line = canvas.line(if is_on { "On" } else { "Off" }, Style::Title.font())?;
            canvas.draw(&line, area.left - 36.0, area.top, Color::argb(palette.text))?;
        }
        Ok(())
    }

    fn input(&self, canvas: &Canvas, area: Area, control: Option<Control>, hint: &str) -> Result<()> {
        let palette = &self.palette;
        let Some(control) = control else { return Ok(()) };
        let is_enabled = self.form.is_enabled(control);
        let is_focused = self.attention.focused == Some(control);
        let fill = if is_focused {
            palette.input_focus
        } else if is_enabled && self.attention.is_on(Some(control)) {
            palette.control_hover
        } else {
            palette.input
        };
        let editor = if control == Control::City {
            self.city
        } else {
            self.folder
        };
        usable(canvas, area, is_enabled, palette.card, |canvas| {
            self.framed(canvas, area, 4.0, fill, palette.control_stroke)?;
            if is_focused {
                let inside = area.inset(self.grid.hair());
                let height = self.grid.snap(2.0);
                let line = Area::new(
                    inside.left,
                    inside.top + inside.height - height,
                    inside.width,
                    height,
                );
                canvas.clipped(line, |canvas| {
                    canvas.fill_rounded(inside, 3.0, Color::argb(palette.accent))
                })?;
            }
            if editor.is_empty() {
                let text = text_area(area, control, self.grid);
                let line = canvas.line_within(hint, Style::Title.font(), text.width)?;
                let left = self.grid.snap(area.left + self.grid.hair() + 13.0);
                canvas.draw(&line, left, area.top + 6.667, Color::argb(palette.text_faint))?;
            }
            canvas.with_sharp_text(|canvas| editor.draw(canvas))
        })
    }

    fn slider(&self, canvas: &Canvas, area: Area, control: Option<Control>) -> Result<()> {
        const TRACK: f32 = 4.0;
        let palette = &self.palette;
        let Some((control, scale)) = control.and_then(|control| Some((control, self.form.scale(control)?)))
        else {
            return Ok(());
        };
        let top = area.top + (area.height - TRACK) / 2.0;
        let track = Area::new(area.left + 2.0, top, area.width - 4.0, TRACK);
        let thumb = slider_thumb(area, scale.way(), self.grid);
        let filled = Area::new(area.left, top, thumb.left - area.left, TRACK);
        canvas.fill_rounded(track, TRACK / 2.0, Color::argb(palette.track))?;
        if filled.width > 0.0 {
            canvas.fill_rounded(
                filled,
                (filled.width / 2.0).min(TRACK / 2.0),
                Color::argb(palette.accent),
            )?;
        }
        canvas.fill_rounded(thumb, thumb.width / 2.0, Color::argb(palette.thumb))?;
        canvas.stroke_rounded(
            thumb.inset(0.5),
            thumb.width / 2.0 - 0.5,
            1.0,
            Color::argb(palette.control_stroke),
        )?;
        let dot = if self.attention.pressed == Some(control) {
            10.0
        } else if self.attention.hovered == Some(Hovered::SliderThumb(control)) {
            14.0
        } else {
            12.0
        };
        canvas.fill_rounded(
            thumb.inset((thumb.width - dot) / 2.0),
            dot / 2.0,
            Color::argb(palette.accent),
        )
    }

    fn places(&self, canvas: &Canvas, list: Area) -> Result<()> {
        let palette = &self.palette;
        let view = places_view(list, self.grid);
        canvas.clipped(view, |canvas| {
            for (index, place) in self.form.places.iter().enumerate() {
                let row = place_row(view, self.places, index);
                let row = self.grid.area(row.left, row.top, row.width, row.height);
                if !canvas.shows(row) {
                    continue;
                }
                let hair = self.grid.hair();
                let button = Area::new(row.left, row.top + hair, row.width, row.height - 2.0 * hair);
                let is_selected = self.form.selected == index;
                if is_selected {
                    canvas.fill_rounded(button, 4.0, Color::argb(palette.control_pressed))?;
                } else if self.attention.is_on(Some(Control::Place(index))) {
                    canvas.fill_rounded(button, 4.0, Color::argb(palette.control_hover))?;
                }
                if is_selected {
                    let pill = self.grid.area(row.left + 2.0, row.top + 10.667, 2.667, 16.0);
                    canvas.fill_rounded(pill, pill.width / 2.0, Color::argb(palette.accent))?;
                }
                let line = canvas.line_within(&place.label(), Style::Title.font(), row.width - 24.0)?;
                canvas.draw(&line, row.left + 12.0, row.top + 8.0, Color::argb(palette.text))?;
            }
            if self.places.is_needed() {
                self.scroll_bar(canvas, self.places, places_bar(view), Hovered::PlacesThumb)?;
            }
            Ok(())
        })
    }

    fn scroll_bar(&self, canvas: &Canvas, scroll: Scroll, bar: Area, thumb: Hovered) -> Result<()> {
        let width = if self.attention.hovered == Some(thumb) {
            6.0
        } else {
            3.0
        };
        let Some(thumb) = scroll.thumb(bar) else {
            return Ok(());
        };
        let width = self.grid.snap(width - 0.01);
        let left = self.grid.snap(thumb.left + (thumb.width - width) / 2.0 - 0.01);
        let thumb = self.grid.area(left, thumb.top, width, thumb.height);
        canvas.fill_rounded(thumb, width / 2.0, Color::argb(self.palette.text_faint))
    }

    /// A ring just outside of what the keyboard is on.
    fn focus(&self, canvas: &Canvas, in_footer: bool) -> Result<()> {
        const WIDTH: f32 = 2.0;
        let focused = self.attention.focused.filter(|_| self.attention.shows_focus);
        let Some(control) = focused.filter(|control| Page::is_in_footer(*control) == in_footer) else {
            return Ok(());
        };
        // A text box shows it in its own way.
        if matches!(control, Control::City | Control::Folder) {
            return Ok(());
        }
        let Some(mut area) = self.page.area_of(control) else {
            return Ok(());
        };
        if !in_footer {
            area = moved(area, -self.scroll.offset);
        }
        if control == Control::Places {
            area = place_row(places_view(area, self.grid), self.places, self.form.selected).inset(3.0);
        }
        let ring = outside(area, self.grid.snap(3.0) - WIDTH / 2.0);
        canvas.stroke_rounded(ring, 7.0, WIDTH, Color::argb(self.palette.text))
    }
}

/// Draws what may be dimmed. As that is always on a plain colour, `behind`, a veil
/// of the same colour does it. Text keeps its coloured edges that way, which it
/// would lose in a layer.
fn usable(
    canvas: &Canvas,
    area: Area,
    is_enabled: bool,
    behind: u32,
    draw: impl FnOnce(&Canvas) -> Result<()>,
) -> Result<()> {
    draw(canvas)?;
    if is_enabled {
        return Ok(());
    }
    let [_, red, green, blue] = behind.to_be_bytes();
    let veil = u32::from_be_bytes([VEIL, red, green, blue]);
    canvas.fill_rounded(outside(area, 1.0), 0.0, Color::argb(veil))
}

pub fn outside(area: Area, by: f32) -> Area {
    area.inset(-by)
}
