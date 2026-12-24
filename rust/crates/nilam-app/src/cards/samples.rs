//! Paints every card with made-up content. As a test it shows that each one can
//! be painted at any scale; with `NILAM_SAMPLES` set to a folder it leaves the
//! pictures there, to be compared with the original's by eye.

use std::path::Path;

use nilam_core::layout::CardId;
use nilam_core::settings::Settings;
use nilam_core::stats;
use nilam_core::weather::{CREDIT_URL, WeatherReading};
use windows::Win32::Foundation::SIZE;

use super::battery::Battery;
use super::clock::Clock;
use super::day_banner::DayBanner;
use super::media::Media;
use super::notes::Notes;
use super::sky;
use super::system::System;
use super::weather::Weather;
use super::{Card, Context, Event, Open};
use crate::platform::background::Com;
use crate::platform::canvas::{Area, Painter};
use crate::platform::imaging::{self, Source};
use crate::platform::machine::Reading;
use crate::platform::shell;
use crate::platform::window::{Cursor, Pointer, Window};
use crate::theme::{TEXT, Theme};

#[test]
fn every_card_can_be_painted() {
    let _com = Com::start().unwrap();
    let window = Window::card("sample", false).unwrap();
    let settings = Settings::default();
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join(r"..\..\..\docs\images\desktop.png");
    let art = imaging::square(&Source::File(&icon), 144).unwrap();
    let reading = WeatherReading {
        temp: 29,
        high: 32,
        low: 24,
        description: "Thunderstorm, hail",
        glyph: '\u{e945}',
        code: 96,
        is_day: true,
    };
    let title = "The Long and Winding Road (Remastered 2009)";
    let notes = std::env::temp_dir().join(format!("nilam-sample-notes-{}.txt", std::process::id()));
    std::fs::write(&notes, "Buy milk and coffee\r\nമലയാളം\r\n\r\nFourth line").unwrap();
    let no_notes = notes.with_extension("none");

    let mut cards: Vec<(&str, CardId, Box<dyn Card>)> = vec![
        ("clock", CardId::Clock, Box::new(Clock::default())),
        ("system", CardId::System, Box::new(System::default())),
        ("battery", CardId::Battery, Box::new(Battery::default())),
        (
            "weather",
            CardId::Weather,
            Box::new(Weather::sample(&window, "Thiruvananthapuram", reading)),
        ),
        (
            "media-art",
            CardId::Media,
            Box::new(Media::sample(&window, title, "The Beatles", 0.4, Some(art))),
        ),
        (
            "media-bars",
            CardId::Media,
            Box::new(Media::sample(&window, "Hey Jude", "The Beatles", 0.95, None)),
        ),
        (
            "banner",
            CardId::DayBanner,
            Box::new(DayBanner::sample("WEDNESDAY", 640.0)),
        ),
        (
            "banner-whole",
            CardId::DayBanner,
            Box::new(DayBanner::sample("ചൊവ്വാഴ്ച", 640.0)),
        ),
    ];
    let stats = Reading {
        cpu_percent: Some(100),
        ram_percent: Some(47),
        disk_free: Some(200 << 30),
        battery: stats::Battery {
            percent: Some(100),
            on_mains: true,
            charging: false,
        },
    };
    for (_, _, card) in &mut cards {
        for event in [Event::Stats(&stats), Event::Minute] {
            if !matches!((card.shadow(), &event), (Some(_), Event::Minute)) {
                card.handle(&event, &mut Context::new(&settings, &window));
            }
        }
    }
    for scale in [1.0, 1.5, 2.0] {
        cards.retain(|(_, id, _)| *id != CardId::Notes);
        for (name, file) in [("notes", &notes), ("notes-blank", &no_notes)] {
            let editor = Notes::new(&window, scale, file.clone()).unwrap();
            cards.push((name, CardId::Notes, Box::new(editor)));
        }
        let mut painter = Painter::new(f64::from(scale), shell::find_above(Path::new("fonts"))).unwrap();
        for (name, id, card) in &cards {
            let (width, height) = super::size(*id);
            #[expect(clippy::cast_possible_truncation, reason = "a few hundred pixels")]
            let size = SIZE {
                cx: (width * scale) as i32,
                cy: (height * scale) as i32,
            };
            let theme = Theme::new(80, false);
            let pixels = painter
                .sample(size, card.shadow(), |canvas| card.paint(canvas, &theme))
                .unwrap();
            assert!(
                pixels.iter().any(|&value| value > 200),
                "{name} at {scale} is blank"
            );
            assert!(!card.description().is_empty(), "{name} says nothing");
            if let Some(folder) = std::env::var_os("NILAM_SAMPLES") {
                let file = format!("{name}-{scale}-{}x{}.bgra", size.cx, size.cy);
                std::fs::write(Path::new(&folder).join(file), pixels).unwrap();
            }
        }
    }
    cards.clear();
    std::fs::remove_file(notes).unwrap();
}

#[test]
fn a_part_painted_again_leaves_no_seam() {
    let _com = Com::start().unwrap();
    let window = Window::card("sample", false).unwrap();
    let card = Media::sample(&window, "Hey Jude", "The Beatles", 0.95, None);
    let theme = Theme::new(80, false);
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let mut painter = Painter::new(scale, None).unwrap();
        #[expect(clippy::cast_possible_truncation, reason = "a few hundred pixels")]
        let size = SIZE {
            cx: (336.0 * scale) as i32,
            cy: (160.0 * scale) as i32,
        };
        let whole = painter
            .sample(size, None, |canvas| card.paint(canvas, &theme))
            .unwrap();
        for part in super::media::parts() {
            let again = painter
                .sample_part(size, part, |canvas| {
                    assert!(!canvas.shows(Area::new(200.0, 0.0, 10.0, 10.0)));
                    card.paint(canvas, &theme)
                })
                .unwrap();
            let different = whole.iter().zip(&again).filter(|(a, b)| a != b).count();
            assert_eq!(different, 0, "{part:?} at {scale}");
        }
    }
}

#[test]
fn every_weather_icon_moves() {
    const SIDE: i32 = 96;
    let _com = Com::start().unwrap();
    let size = SIZE { cx: SIDE, cy: SIDE };
    let area = Area::new(0.0, 0.0, 64.0, 64.0);
    let mut painter = Painter::new(1.5, None).unwrap();
    for sky in sky::ALL {
        let mut frame = |seconds| {
            painter
                .sample(size, None, |canvas| sky.paint(canvas, area, seconds, TEXT))
                .unwrap()
        };
        let mut strip = frame(sky::REST);
        assert!(strip.iter().any(|&value| value > 200), "{sky:?} is blank");
        // A whole round later it is the same, but for the steps edges are smoothed in.
        #[expect(clippy::cast_possible_truncation, reason = "a small number")]
        let round = sky::CYCLE as f32;
        let again = frame(sky::REST + round);
        let far = strip.iter().zip(&again).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(far < Some(32), "{sky:?} jumps by {far:?}");
        for seconds in [0.75, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0] {
            let next = frame(seconds);
            assert!(!strip.ends_with(&next), "{sky:?} stands still at {seconds}");
            strip.extend(next);
        }
        if let Some(folder) = std::env::var_os("NILAM_SAMPLES") {
            let file = format!("sky-{sky:?}-{SIDE}x{}.bgra", strip.len() / 4 / 96);
            std::fs::write(Path::new(&folder).join(file), strip).unwrap();
        }
    }
}

#[test]
fn a_weather_icon_painted_again_leaves_no_seam() {
    let _com = Com::start().unwrap();
    let window = Window::card("sample", false).unwrap();
    let theme = Theme::new(80, false);
    // One with a mask, one that turns and one that falls.
    for (code, temp) in [(2, 31), (0, -12), (96, 104)] {
        let reading = WeatherReading {
            temp,
            high: 32,
            low: 24,
            description: "Weather",
            glyph: ' ',
            code,
            is_day: true,
        };
        let card = Weather::sample(&window, "Kozhikode", reading).at(1.3);
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let mut painter = Painter::new(scale, None).unwrap();
            #[expect(clippy::cast_possible_truncation, reason = "a few hundred pixels")]
            let size = SIZE {
                cx: (160.0 * scale) as i32,
                cy: (160.0 * scale) as i32,
            };
            let whole = painter
                .sample(size, None, |canvas| card.paint(canvas, &theme))
                .unwrap();
            let again = painter
                .sample_part(size, card.icon(), |canvas| card.paint(canvas, &theme))
                .unwrap();
            let different = whole.iter().zip(&again).filter(|(a, b)| a != b).count();
            assert_eq!(different, 0, "weather {code} at {scale}");
        }
    }
}

/// Open-Meteo's terms ask for it, so it must not get lost in a new design.
#[test]
fn the_weather_card_links_to_where_its_data_is_from() {
    let _com = Com::start().unwrap();
    let window = Window::card("sample", false).unwrap();
    let (settings, theme) = (Settings::default(), Theme::new(80, false));
    let mut painter = Painter::new(1.0, None).unwrap();
    let size = SIZE { cx: 160, cy: 160 };
    let corner = Event::Pointer(Pointer::Press((130.0, 137.0)));

    let mut empty = Weather::new(&window);
    painter
        .sample(size, None, |canvas| empty.paint(canvas, &theme))
        .unwrap();
    let mut cx = Context::new(&settings, &window);
    empty.handle(&corner, &mut cx);
    assert_eq!((cx.handled, cx.open), (false, None));

    // The widest there are, in Fahrenheit and in a cold place.
    for (high, low) in [(104, 100), (-22, -28)] {
        let reading = WeatherReading {
            temp: high,
            high,
            low,
            description: "Partly cloudy",
            glyph: ' ',
            code: 2,
            is_day: true,
        };
        let mut card = Weather::sample(&window, "Kozhikode", reading);
        let pixels = painter
            .sample(size, None, |canvas| card.paint(canvas, &theme))
            .unwrap();
        if let Some(folder) = std::env::var_os("NILAM_SAMPLES") {
            std::fs::write(
                Path::new(&folder).join(format!("credit{high}-160x160.bgra")),
                pixels,
            )
            .unwrap();
        }
        assert!(matches!(card.cursor((130.0, 137.0)), Cursor::Hand));
        assert!(matches!(card.cursor((30.0, 137.0)), Cursor::Arrow));
        let mut cx = Context::new(&settings, &window);
        card.handle(&corner, &mut cx);
        assert_eq!((cx.handled, cx.open), (true, Some(Open::Url(CREDIT_URL))));
    }
}
