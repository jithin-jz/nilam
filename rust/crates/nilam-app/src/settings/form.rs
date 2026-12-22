//! What the settings window holds, apart from how it looks.

use nilam_core::layout::CardId;
use nilam_core::nls::upper_invariant;
use nilam_core::settings::{ClockChoice, Settings, UnitChoice, WeatherLocation};
use nilam_core::text::trim;
use nilam_core::weather::GeoPlace;

/// Everything the mouse or the keyboard can be used on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Card(CardId),
    City,
    Search,
    /// The list of places, or the one in it with this number.
    Places,
    Place(usize),
    Unit(UnitChoice),
    Clock(ClockChoice),
    IdlePhotos,
    Browse,
    Folder,
    Brightness(usize),
    ClearTaskbar,
    Launcher,
    Opacity,
    Startup,
    OpenFolder,
    Credit,
    Save,
    Cancel,
}

/// What is left to do, outside the form, after a control was used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    Search,
    Browse,
    OpenFolder,
    OpenCredit,
    Save,
    Close,
}

pub const UNITS: [(UnitChoice, &str, &str); 3] = [
    (UnitChoice::Auto, "Automatic", "Automatic"),
    (UnitChoice::Celsius, "\u{b0}C", "Celsius"),
    (UnitChoice::Fahrenheit, "\u{b0}F", "Fahrenheit"),
];

pub const CLOCKS: [(ClockChoice, &str, &str); 3] = [
    (ClockChoice::Auto, "Automatic", "Automatic"),
    (ClockChoice::Hour12, "12-hour", "12-hour"),
    (ClockChoice::Hour24, "24-hour", "24-hour"),
];

/// What the rest of the computer has to say about the settings.
pub struct Surroundings {
    pub has_battery: bool,
    /// Why the taskbar cannot be made clear here, if so.
    pub taskbar_problem: Option<&'static str>,
    pub starts_with_windows: bool,
    /// Where the pictures come from unless told otherwise.
    pub default_folder: String,
}

/// One display, as far as the form knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    pub name: String,
    pub detail: String,
    /// `None` if it cannot be changed.
    pub percent: Option<i32>,
    /// What to go back to, once it was changed.
    before: Option<i32>,
}

impl Screen {
    pub const fn new(name: String, detail: String, percent: Option<i32>) -> Self {
        Self {
            name,
            detail,
            percent,
            before: None,
        }
    }
}

pub enum Screens {
    /// They take a moment to answer.
    Looking,
    Unreadable,
    Found(Vec<Screen>),
}

#[expect(clippy::struct_excessive_bools, reason = "one for each switch")]
pub struct Form {
    draft: Settings,
    pub around: Surroundings,
    pub startup: bool,
    pub clear_taskbar: bool,
    /// The place the weather is for, in words.
    pub place: String,
    pub places: Vec<GeoPlace>,
    pub selected: usize,
    pub shows_places: bool,
    /// What became of the search, below the text box.
    pub search_status: Option<String>,
    pub is_searching: bool,
    pub screens: Screens,
}

/// The values a slider can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    pub value: i32,
    pub min: i32,
    pub max: i32,
    /// The slider only stops at these.
    tick: i32,
    pub step: i32,
    pub page: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slide {
    /// By a small step or a large one, up or down.
    Step(i32),
    Page(i32),
    First,
    Last,
}

impl Scale {
    /// The nearest tick, a value in the middle going up.
    pub fn snap(&self, value: f64) -> i32 {
        let from_min = value - f64::from(self.min);
        let ticks = (from_min / f64::from(self.tick) + 0.5).floor();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "clamped to the slider's range below"
        )]
        let snapped = (ticks * f64::from(self.tick)) as i32;
        self.min.saturating_add(snapped).clamp(self.min, self.max)
    }

    pub fn after(&self, slide: Slide) -> i32 {
        let by = match slide {
            Slide::Step(times) => times * self.step,
            Slide::Page(times) => times * self.page,
            Slide::First => return self.min,
            Slide::Last => return self.max,
        };
        let wanted = (self.value + by).clamp(self.min, self.max);
        self.snap(wanted.into())
    }

    /// 0 at the left end and 1 at the right one.
    pub fn way(&self) -> f32 {
        #[expect(clippy::cast_precision_loss, reason = "0 to 100")]
        let way = (self.value - self.min) as f32 / (self.max - self.min) as f32;
        way
    }
}

impl Form {
    pub fn new(settings: Settings, around: Surroundings) -> Self {
        Self {
            startup: around.starts_with_windows,
            clear_taskbar: settings.clear_taskbar && around.taskbar_problem.is_none(),
            place: settings.location.as_ref().map_or_else(
                || "Not set yet. Search for your city to turn the weather card on.".to_owned(),
                |place| place.name.clone(),
            ),
            draft: settings,
            around,
            places: Vec::new(),
            selected: 0,
            shows_places: false,
            search_status: None,
            is_searching: false,
            screens: Screens::Looking,
        }
    }

    /// What the text box for the folder starts with.
    pub fn folder(&self, expand: impl FnOnce(&str) -> String) -> String {
        match trim(&self.draft.photo_folder) {
            "" => self.around.default_folder.clone(),
            chosen => expand(chosen),
        }
    }

    pub fn is_enabled(&self, control: Control) -> bool {
        match control {
            Control::Card(CardId::Battery) => self.around.has_battery,
            Control::Search => !self.is_searching,
            Control::Browse | Control::Folder => self.draft.idle_photos,
            Control::ClearTaskbar => self.around.taskbar_problem.is_none(),
            _ => true,
        }
    }

    /// Whether a switch is on, or a choice taken. `None` for anything else.
    pub fn is_on(&self, control: Control) -> Option<bool> {
        Some(match control {
            Control::Card(card) => self.draft.is_card_enabled(card),
            Control::Unit(unit) => self.draft.units == unit,
            Control::Clock(clock) => self.draft.clock == clock,
            Control::Place(place) => self.selected == place,
            Control::IdlePhotos => self.draft.idle_photos,
            Control::ClearTaskbar => self.clear_taskbar,
            Control::Launcher => self.draft.launcher,
            Control::Startup => self.startup,
            _ => return None,
        })
    }

    /// Clicks on a control, or presses the space bar on it.
    pub fn press(&mut self, control: Control) -> Option<Deed> {
        if !self.is_enabled(control) {
            return None;
        }
        match control {
            Control::Card(card) => {
                let on = !self.draft.is_card_enabled(card);
                self.draft.set_card_enabled(card, on);
            }
            Control::Unit(unit) => self.draft.units = unit,
            Control::Clock(clock) => self.draft.clock = clock,
            Control::Place(place) => self.select(place),
            Control::IdlePhotos => self.draft.idle_photos ^= true,
            Control::ClearTaskbar => self.clear_taskbar ^= true,
            Control::Launcher => self.draft.launcher ^= true,
            Control::Startup => self.startup ^= true,
            Control::Search => return Some(Deed::Search),
            Control::Browse => return Some(Deed::Browse),
            Control::OpenFolder => return Some(Deed::OpenFolder),
            Control::Credit => return Some(Deed::OpenCredit),
            Control::Save => return Some(Deed::Save),
            Control::Cancel => return Some(Deed::Close),
            Control::City | Control::Folder | Control::Places | Control::Brightness(_) | Control::Opacity => {
            }
        }
        None
    }

    // ---- sliders ----------------------------------------------------------------

    pub fn scale(&self, control: Control) -> Option<Scale> {
        match control {
            Control::Opacity => Some(Scale {
                value: self.draft.card_opacity,
                min: Settings::MIN_OPACITY,
                max: Settings::MAX_OPACITY,
                tick: 5,
                step: 5,
                page: 10,
            }),
            Control::Brightness(index) => Some(Scale {
                value: self.screen(index)?.percent?,
                min: 0,
                max: 100,
                tick: 1,
                step: 5,
                page: 10,
            }),
            _ => None,
        }
    }

    /// Sets a slider to a value it can have. False if it already was there.
    pub fn set(&mut self, control: Control, value: i32) -> bool {
        let Some(scale) = self.scale(control).filter(|scale| scale.value != value) else {
            return false;
        };
        match control {
            Control::Opacity => self.draft.card_opacity = value,
            Control::Brightness(index) => {
                let Screens::Found(screens) = &mut self.screens else {
                    return false;
                };
                let Some(screen) = screens.get_mut(index) else {
                    return false;
                };
                screen.before.get_or_insert(scale.value);
                screen.percent = Some(value);
            }
            _ => return false,
        }
        true
    }

    pub fn screens(&self) -> &[Screen] {
        match &self.screens {
            Screens::Found(screens) => screens,
            Screens::Looking | Screens::Unreadable => &[],
        }
    }

    pub fn screen(&self, index: usize) -> Option<&Screen> {
        self.screens().get(index)
    }

    /// Every display that was changed, by its number, and how bright it was.
    /// Displays keep their brightness themselves, so there is nothing to save,
    /// but something to put back if the user changes their mind.
    pub fn changed_screens(&self) -> impl Iterator<Item = (usize, i32)> {
        let screens = self.screens().iter().enumerate();
        screens.filter_map(|(index, screen)| Some((index, screen.before?)))
    }

    // ---- places -----------------------------------------------------------------

    /// What to search for. `None` if that is not enough, which it then says.
    pub fn start_search(&mut self, city: &str) -> Option<String> {
        const ENOUGH: usize = 2;
        let city = trim(city);
        if city.encode_utf16().count() < ENOUGH {
            self.search_status = Some("Type at least two letters of a city name.".to_owned());
            return None;
        }
        self.search_status = Some("Searching...".to_owned());
        self.is_searching = true;
        self.shows_places = false;
        Some(city.to_owned())
    }

    /// `None` if there was no answer.
    pub fn end_search(&mut self, city: &str, found: Option<Vec<GeoPlace>>) {
        self.is_searching = false;
        let Some(found) = found else {
            self.search_status = Some(
                "The search could not reach Open-Meteo. Check your connection and try again.".to_owned(),
            );
            return;
        };
        self.places = found;
        if self.places.is_empty() {
            self.search_status = Some(format!(
                "No place called \"{city}\" was found. Check the spelling, or try a larger town nearby."
            ));
            return;
        }
        self.search_status = None;
        self.shows_places = true;
        self.select(0);
    }

    pub fn select(&mut self, index: usize) {
        let Some(place) = self.places.get(index) else {
            return;
        };
        self.selected = index;
        self.place = place.label();
        self.draft.location = Some(WeatherLocation {
            name: place.name.clone(),
            lat: place.lat,
            lon: place.lon,
        });
    }

    // ---- the end ----------------------------------------------------------------

    /// What to store. `folder` is what the text box for it says.
    pub fn finish(&self, folder: &str) -> Settings {
        let mut settings = self.draft.clone();
        // Left empty while it is the default, so that it goes along if the
        // Pictures folder is ever moved.
        let folder = trim(folder);
        settings.photo_folder = if same_path(folder, &self.around.default_folder) {
            String::new()
        } else {
            folder.to_owned()
        };
        // A switch that cannot be used here says nothing about the copy of Nilam
        // on another computer, or the next one on this.
        if self.around.taskbar_problem.is_none() {
            settings.clear_taskbar = self.clear_taskbar;
        }
        settings
    }

    /// What to make of "Start with Windows". `None` if it was left alone: then
    /// the entry stays with whichever copy of the program it is for.
    pub fn new_startup(&self) -> Option<bool> {
        (self.startup != self.around.starts_with_windows).then_some(self.startup)
    }
}

fn same_path(a: &str, b: &str) -> bool {
    let [a, b] = [a, b].map(|path| upper_invariant(&path.encode_utf16().collect::<Vec<_>>()));
    a == b
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn surroundings() -> Surroundings {
        Surroundings {
            has_battery: false,
            taskbar_problem: None,
            starts_with_windows: true,
            default_folder: r"C:\Users\x\Pictures\wallpaper".to_owned(),
        }
    }

    pub fn place(name: &str, country: &str) -> GeoPlace {
        GeoPlace {
            name: name.to_owned(),
            region: None,
            country: Some(country.to_owned()),
            lat: 1.5,
            lon: -2.5,
        }
    }

    fn form() -> Form {
        Form::new(Settings::default(), surroundings())
    }

    #[test]
    fn nothing_touched_is_nothing_changed() {
        let mut stored = Settings::default();
        stored.clear_taskbar = true;
        stored.card_opacity = 63;
        "%X%\\p".clone_into(&mut stored.photo_folder);
        let mut around = surroundings();
        around.taskbar_problem = Some("Needs Windows 11");
        let form = Form::new(stored.clone(), around);
        assert_eq!(form.is_on(Control::ClearTaskbar), Some(false));
        let folder = form.folder(str::to_owned);
        assert_eq!(form.finish(&folder), stored);
        assert_eq!(form.new_startup(), None);
    }

    #[test]
    fn switches_and_choices_do_what_they_say() {
        let mut form = form();
        for control in [
            Control::Card(CardId::Notes),
            Control::IdlePhotos,
            Control::ClearTaskbar,
            Control::Launcher,
            Control::Startup,
            Control::Unit(UnitChoice::Fahrenheit),
            Control::Clock(ClockChoice::Hour24),
        ] {
            let before = form.is_on(control).unwrap();
            assert_eq!(form.press(control), None);
            assert_eq!(form.is_on(control), Some(!before), "{control:?}");
        }
        let mut expected = Settings::default();
        expected.idle_photos = false;
        expected.clear_taskbar = true;
        expected.launcher = true;
        expected.units = UnitChoice::Fahrenheit;
        expected.clock = ClockChoice::Hour24;
        expected.set_card_enabled(CardId::Notes, false);
        assert_eq!(form.finish(r"c:\users\X\pictures\WALLPAPER "), expected);
        assert_eq!(form.new_startup(), Some(false));
    }

    #[test]
    fn what_cannot_be_used_does_nothing() {
        let mut form = form();
        assert!(!form.is_enabled(Control::Card(CardId::Battery)));
        form.press(Control::Card(CardId::Battery));
        assert_eq!(form.is_on(Control::Card(CardId::Battery)), Some(true));
        assert_eq!(form.press(Control::Browse), Some(Deed::Browse));
        form.press(Control::IdlePhotos);
        assert_eq!(form.press(Control::Browse), None);
    }

    #[test]
    fn the_folder_is_only_stored_if_it_is_another() {
        let form = form();
        assert_eq!(form.folder(|_| unreachable!()), form.around.default_folder);
        assert_eq!(form.finish(" D:\\Fotos ").photo_folder, "D:\\Fotos");
        assert_eq!(form.finish("  ").photo_folder, "");
    }

    #[test]
    fn a_slider_moves_from_tick_to_tick() {
        let mut form = form();
        let after = |form: &Form, slide| form.scale(Control::Opacity).unwrap().after(slide);
        assert_eq!(
            [Slide::Step(1), Slide::Page(-1)].map(|s| after(&form, s)),
            [85, 70]
        );
        assert_eq!([Slide::First, Slide::Last].map(|s| after(&form, s)), [40, 100]);
        // A value from a file somebody edited is not on a tick.
        form.draft.card_opacity = 63;
        assert_eq!(
            [Slide::Step(1), Slide::Step(-1)].map(|s| after(&form, s)),
            [70, 60]
        );
        form.draft.card_opacity = 98;
        assert_eq!(after(&form, Slide::Step(1)), 100);
        let scale = form.scale(Control::Opacity).unwrap();
        assert_eq!(
            [42.4, 42.5, -9.0, 900.0].map(|v| scale.snap(v)),
            [40, 45, 40, 100]
        );
    }

    #[test]
    fn displays_go_back_to_where_they_were() {
        let mut form = form();
        assert!(!form.set(Control::Brightness(0), 5));
        let screen = |percent| Screen::new("a".to_owned(), String::new(), percent);
        form.screens = Screens::Found(vec![screen(Some(35)), screen(None), screen(Some(50))]);
        assert_eq!(form.changed_screens().count(), 0);
        assert!(form.set(Control::Brightness(0), 40));
        assert!(!form.set(Control::Brightness(0), 40));
        assert!(form.set(Control::Brightness(0), 35));
        assert!(!form.set(Control::Brightness(1), 40));
        assert_eq!(form.changed_screens().collect::<Vec<_>>(), [(0, 35)]);
    }

    #[test]
    fn a_search_ends_in_places_or_in_words() {
        let mut form = form();
        assert_eq!(form.start_search(" K "), None);
        assert_eq!(
            form.search_status.as_deref(),
            Some("Type at least two letters of a city name.")
        );

        assert_eq!(form.start_search(" Kozhikode ").as_deref(), Some("Kozhikode"));
        assert!(!form.is_enabled(Control::Search) && !form.shows_places);
        form.end_search(
            "Kozhikode",
            Some(vec![place("Kozhikode", "India"), place("Kozani", "Greece")]),
        );
        assert_eq!((form.shows_places, form.search_status.as_deref()), (true, None));
        assert_eq!(form.place, "Kozhikode, India");
        form.press(Control::Place(1));
        assert_eq!(form.finish("").location.unwrap().name, "Kozani");

        // What was chosen before stays chosen.
        form.start_search("Qqq");
        form.end_search("Qqq", Some(Vec::new()));
        assert!(!form.shows_places && form.is_enabled(Control::Search));
        assert!(
            form.search_status
                .as_deref()
                .unwrap()
                .starts_with("No place called \"Qqq\" was found.")
        );
        form.end_search("Qqq", None);
        assert!(
            form.search_status
                .as_deref()
                .unwrap()
                .contains("could not reach Open-Meteo")
        );
        assert_eq!(form.place, "Kozani, Greece");
    }
}
