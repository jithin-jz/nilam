//! Speaks the protocol of `rust/oracle/Oracle.cs`, answering from the port.
//!
//! `nilam-oracle <function>` reads one call per line from standard input, fields
//! separated by tabs, and prints one result line per call. `\uXXXX` stands for
//! anything outside printable ASCII and `\N` for null.

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::process::ExitCode;
use std::str::FromStr;

use nilam_core::apps::{self, AppEntry, AppKind, Query};
use nilam_core::banner_text::{self, Pieces};
use nilam_core::layout::{self, CardId, Point, Rect};
use nilam_core::nls::{self, Culture, WallTime};
use nilam_core::palette::Palette;
use nilam_core::playback::{PlaybackClock, PlaybackState, Ticks};
use nilam_core::settings::{ClockChoice, Settings};
use nilam_core::stats::Battery;
use nilam_core::store::{Launches, Layout};
use nilam_core::taskbar::{self, WindowFacts};
use nilam_core::{brightness, semver, text, time_text, weather};

/// The original threw where this is returned, or the call itself is malformed.
struct Failed;

type Fields<'a> = &'a [Option<String>];
type Call = fn(Fields) -> Result<String, Failed>;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (Some(name), None) = (args.next(), args.next()) else {
        eprintln!("usage: nilam-oracle <function>");
        return ExitCode::from(2);
    };
    let Some(call) = find(&name) else {
        eprintln!("unknown function: {name}");
        return ExitCode::from(2);
    };
    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        eprintln!("the input is not text");
        return ExitCode::from(2);
    }
    let mut out = String::new();
    for line in input.lines() {
        let fields: Vec<Option<String>> = line.split('\t').map(unescape).collect();
        out.push_str(&call(&fields).unwrap_or_else(|Failed| "!error".to_owned()));
        out.push('\n');
    }
    match std::io::stdout().write_all(out.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn find(name: &str) -> Option<Call> {
    Some(match name {
        "semver-tag" => |f| Ok(opt(f.first().and_then(Option::as_deref).map(semver::from_tag))),
        "semver-newer" => |f| Ok(bit(semver::is_newer(or_empty(f, 0), or_empty(f, 1)))),
        "snap" => |f| Ok(num(layout::snap(double(get(f, 0)?)?))),
        "plan" => plan,
        "fit" => |f| {
            Ok(show(layout::fit(
                rect(get(f, 0)?)?,
                rect(get(f, 1)?)?,
                &areas(get(f, 2)?)?,
            )))
        },
        "place" => place,
        "clock" => clock,
        "time" => time,
        "day" => day,
        "pieces" => pieces,
        "settings" => |f| {
            Ok(esc(&Settings::from_json(or_empty(f, 0))
                .map_err(|_| Failed)?
                .to_json()))
        },
        "weather" => forecast,
        "geo" => geo,
        // The app starts from an empty layout when the file is unreadable.
        "layout-file" => |f| {
            Ok(esc(&Layout::from_json(or_empty(f, 0))
                .unwrap_or_default()
                .to_json()))
        },
        "layout-read" => layout_read,
        "battery-status" => battery_status,
        "age" => |f| Ok(weather::age_text(Ticks(get(f, 0)?.parse().map_err(|_| Failed)?))),
        "fahrenheit" => |f| {
            Ok(bit(
                Settings::default().use_fahrenheit(&Culture::named(get(f, 0)?))
            ))
        },
        "words" => words,
        "collapse" => |f| Ok(esc(&text::collapse(or_empty(f, 0)))),
        "score" => |f| {
            Ok(apps::score(&app(get(f, 0)?), &Query::new(or_empty(f, 1)))
                .map_or("-1".to_owned(), |s| s.to_string()))
        },
        "rank" => rank,
        "dedupe" => dedupe,
        "packaged" => |f| Ok(bit(apps::is_packaged_id(or_empty(f, 0)))),
        "apps-folder" => |f| Ok(opt(apps::apps_folder_id(or_empty(f, 0), or_empty(f, 1)))),
        "known-folder" => |f| {
            Ok(opt(apps::known_folder_path(get(f, 0)?)
                .as_deref()
                .and_then(std::path::Path::to_str)))
        },
        "launches" => launches,
        "web-search" => |f| Ok(esc(&apps::web_search(&text::collapse(or_empty(f, 0))))),
        "counts-as-open" => counts_as_open,
        "shell-surface" => |f| Ok(bit(taskbar::is_shell_surface(or_empty(f, 0), or_empty(f, 1)))),
        "chars" => chars,
        "brightness-percent" => {
            |f| Ok(brightness::to_percent(number(get(f, 0)?)?, number(get(f, 1)?)?).to_string())
        }
        "brightness-level" => {
            |f| Ok(brightness::to_level(number(get(f, 0)?)?, number(get(f, 1)?)?).to_string())
        }
        "brightness-nearest" => nearest,
        "monitor-key" => |f| Ok(esc(&brightness::instance_key(or_empty(f, 0)))),
        "monitor-name" => |f| {
            let codes: Vec<u16> = or_empty(f, 0).encode_utf16().collect();
            Ok(esc(&brightness::decode_name(&codes)))
        },
        "display-number" => |f| Ok(brightness::display_number(or_empty(f, 0)).to_string()),
        "palette" => palette,
        _ => return None,
    })
}

// ---- calls ------------------------------------------------------------------

fn plan(f: Fields) -> Result<String, Failed> {
    let names = get(f, 1)?;
    let cards: Vec<CardId> = names
        .split(',')
        .filter(|n| !n.is_empty())
        .map(|n| CardId::from_name(n).ok_or(Failed))
        .collect::<Result<_, _>>()?;
    let plan = layout::plan(rect(get(f, 0)?)?, &cards);
    let mut out = num(plan.banner_max_text_width);
    for card in cards {
        let _ = write!(out, "\t{}={}", card.name(), show(plan.spot(card).ok_or(Failed)?));
    }
    Ok(out)
}

fn place(f: Fields) -> Result<String, Failed> {
    let dragged = match &f[0] {
        None => None,
        Some(p) => {
            let (left, top) = p.split_once(',').ok_or(Failed)?;
            Some(Point {
                left: double(left)?,
                top: double(top)?,
            })
        }
    };
    Ok(show(layout::place(
        dragged,
        rect(get(f, 1)?)?,
        &areas(get(f, 2)?)?,
    )))
}

fn clock(f: Fields) -> Result<String, Failed> {
    let mut clock = PlaybackClock::default();
    let mut out = String::new();
    for i in 0..f.len() {
        let p: Vec<&str> = get(f, i)?.split(',').collect();
        let moment = |s: &str| {
            Ok(Ticks(
                s.parse::<i64>().map_err(|_| Failed)? * Ticks::PER_MILLISECOND,
            ))
        };
        match p[..] {
            ["t", now] => clock.touch(moment(now)?),
            ["s", target] => clock.seek_to(double(target)?),
            [
                "a",
                now,
                timeline,
                duration,
                position,
                position_at,
                playing,
                track,
            ] => {
                let state = PlaybackState {
                    has_timeline: timeline == "1",
                    duration: double(duration)?,
                    position: double(position)?,
                    position_at: moment(position_at)?,
                    playing: playing == "1",
                    track: if track == "-" { "" } else { track },
                };
                let _ = write!(out, "{}@", num(clock.advance(moment(now)?, &state)));
            }
            _ => return Err(Failed),
        }
        let _ = write!(out, "{} ", num(clock.seconds()));
    }
    Ok(out.trim_end().to_owned())
}

fn time(f: Fields) -> Result<String, Failed> {
    let culture = Culture::named(get(f, 0)?);
    let choice = match get(f, 2)? {
        "12" => ClockChoice::Hour12,
        "24" => ClockChoice::Hour24,
        _ => ClockChoice::Auto,
    };
    let r = time_text::format(when(get(f, 1)?)?, choice, &culture);
    Ok(format!(
        "{}\t{}\t{}",
        bit(time_text::uses_24_hour(choice, &culture)),
        esc(&r.time),
        esc(&r.am_pm)
    ))
}

fn day(f: Fields) -> Result<String, Failed> {
    let (culture, now) = (Culture::named(get(f, 0)?), when(get(f, 1)?)?);
    let date = time_text::date_line(now, &culture);
    Ok([
        banner_text::day_name(now, &culture),
        culture.date(now, "dddd"),
        date,
    ]
    .map(|s| esc(&s))
    .join("\t"))
}

fn pieces(f: Fields) -> Result<String, Failed> {
    Ok(match banner_text::pieces(or_empty(f, 0)) {
        Pieces::Tracked(letters) => format!("1{}", join(letters.iter().map(char::to_string))),
        Pieces::Whole(word) => format!("0{}", join([word])),
    })
}

fn forecast(f: Fields) -> Result<String, Failed> {
    let r = weather::parse(or_empty(f, 0)).map_err(|_| Failed)?;
    let glyph = esc(&r.glyph.to_string());
    Ok(format!(
        "{}\t{}\t{}\t{}\t{}\t{glyph}",
        r.temp,
        r.high,
        r.low,
        bit(r.is_day),
        esc(r.description)
    ))
}

fn geo(f: Fields) -> Result<String, Failed> {
    let places = weather::parse_search(or_empty(f, 0)).map_err(|_| Failed)?;
    let mut out = places.len().to_string();
    for p in &places {
        let (region, country) = (opt(p.region.as_deref()), opt(p.country.as_deref()));
        let at = format!("{}|{}", num(p.lat), num(p.lon));
        let _ = write!(
            out,
            "\t{}|{region}|{country}|{at}|{}",
            esc(&p.name),
            esc(&p.label())
        );
    }
    Ok(out)
}

fn layout_read(f: Fields) -> Result<String, Failed> {
    let layout = Layout::from_json(or_empty(f, 0)).unwrap_or_default();
    let spots = layout
        .spots()
        .map(|(name, p)| format!("\t{}={},{}", esc(name), num(p.left), num(p.top)));
    Ok(format!("{}{}", bit(layout.locked), spots.collect::<String>()))
}

fn battery_status(f: Fields) -> Result<String, Failed> {
    let percent: i32 = get(f, 0)?.parse().map_err(|_| Failed)?;
    let battery = Battery {
        percent: u8::try_from(percent).ok(),
        on_mains: get(f, 1)? == "1",
        charging: get(f, 2)? == "1",
    };
    Ok(battery.status().to_owned())
}

fn words(f: Fields) -> Result<String, Failed> {
    let e = app(get(f, 0)?);
    Ok(format!(
        "{}\t{}\t{}{}",
        esc(&e.lower()),
        esc_units(e.initials().iter().copied()),
        bit(e.is_noise()),
        join(e.words())
    ))
}

fn rank(f: Fields) -> Result<String, Failed> {
    let mut list = Vec::new();
    for i in 2..f.len() {
        let (name, launches) = get(f, i)?.rsplit_once('=').ok_or(Failed)?;
        list.push((app(name), launches.parse::<usize>().map_err(|_| Failed)?));
    }
    let entries: Vec<AppEntry> = list.iter().map(|(e, _)| e.clone()).collect();
    // The last count of a name wins, whatever its case, as in the app's launch counts.
    let launches = |e: &AppEntry| {
        list.iter()
            .rev()
            .find(|(o, n)| *n > 0 && o.key() == e.key())
            .map_or(0, |(_, n)| *n)
    };
    let max = get(f, 1)?.parse().map_err(|_| Failed)?;
    let ranked = apps::rank(&entries, or_empty(f, 0), launches, max);
    Ok(format!(
        "{}{}",
        ranked.len(),
        join(ranked.iter().map(|e| e.name.clone()))
    ))
}

fn dedupe(f: Fields) -> Result<String, Failed> {
    let list = (0..f.len())
        .map(|i| get(f, i).map(app))
        .collect::<Result<Vec<_>, _>>()?;
    let kept = apps::dedupe(list);
    Ok(format!(
        "{}{}",
        kept.len(),
        join(kept.iter().map(|e| e.name.clone()))
    ))
}

fn launches(f: Fields) -> Result<String, Failed> {
    // An unreadable file only costs the order of the results.
    let mut launches = Launches::from_json(or_empty(f, 0)).unwrap_or_default();
    let read = launches
        .iter()
        .map(|(key, count)| format!("\t{}={count}", esc(key)));
    let mut out = format!("{}{}", launches.iter().count(), read.collect::<String>());
    for i in 1..f.len() {
        launches.count(get(f, i)?);
    }
    if f.len() > 1 {
        let _ = write!(out, "\t{}", esc(&launches.to_json()));
    }
    Ok(out)
}

fn counts_as_open(f: Fields) -> Result<String, Failed> {
    let hex = |i| u32::from_str_radix(get(f, i)?, 16).map_err(|_| Failed);
    let whole = |i| get(f, i)?.parse::<i32>().map_err(|_| Failed);
    Ok(bit(taskbar::counts_as_open(&WindowFacts {
        style: hex(0)?,
        ex_style: hex(1)?,
        width: whole(2)?,
        height: whole(3)?,
        class_name: or_empty(f, 4),
    })))
}

fn chars(f: Fields) -> Result<String, Failed> {
    let what = get(f, 0)?;
    let mut out = String::new();
    if let "lower" | "upper" = what {
        let map = if what == "lower" {
            nls::lower_invariant
        } else {
            nls::upper_invariant
        };
        for unit in (0..=u16::MAX).filter(|u| !(0xd800..0xe000).contains(u)) {
            let mapped = map(&[unit]);
            if mapped != [unit] {
                let _ = write!(out, "{unit:04X}>");
                for u in mapped {
                    let _ = write!(out, "{u:04X}");
                }
                out.push(' ');
            }
        }
        return Ok(out.trim_end().to_owned());
    }
    let skipped = f[1..].iter().flatten().map(|range| {
        let (first, last) = range.split_once('-').ok_or(Failed)?;
        let hex = |s| u16::from_str_radix(s, 16).map_err(|_| Failed);
        Ok(hex(first)?..=hex(last)?)
    });
    let skipped = skipped.collect::<Result<Vec<_>, _>>()?;
    let is = |unit: u16| {
        !skipped.iter().any(|range| range.contains(&unit))
            && match what {
                "letter-or-digit" => text::is_letter_or_digit(unit),
                _ => char::from_u32(u32::from(unit)).is_some_and(char::is_whitespace),
            }
    };
    let mut start = None;
    for i in 0..=0x1_0000u32 {
        match (u16::try_from(i).is_ok_and(is), start) {
            (true, None) => start = Some(i),
            (false, Some(first)) => {
                let _ = write!(out, "{first:04X}-{:04X} ", i - 1);
                start = None;
            }
            _ => {}
        }
    }
    Ok(out.trim_end().to_owned())
}

// ---- fields -----------------------------------------------------------------

fn get(f: Fields<'_>, i: usize) -> Result<&str, Failed> {
    f.get(i).and_then(Option::as_deref).ok_or(Failed)
}

/// Null and empty are one case in the port; the original treats them alike.
fn or_empty(f: Fields<'_>, i: usize) -> &str {
    f.get(i).and_then(Option::as_deref).unwrap_or_default()
}

fn app(name: &str) -> AppEntry {
    AppEntry::new(name, AppKind::Shortcut, name)
}

fn nearest(f: Fields<'_>) -> Result<String, Failed> {
    let levels = or_empty(f, 1).split(',').filter(|level| !level.is_empty());
    let levels: Vec<u8> = levels.map(number).collect::<Result<_, _>>()?;
    Ok(brightness::nearest(&levels, number(get(f, 0)?)?).to_string())
}

fn palette(f: Fields<'_>) -> Result<String, Failed> {
    let accent = f.get(1).and_then(Option::as_deref);
    let accent = accent.map(|hex| u32::from_str_radix(hex, 16).map_err(|_| Failed));
    let p = Palette::new(get(f, 0)? == "1", accent.transpose()?);
    let names = [
        ("ACCENT", p.accent),
        ("ACCENTHOVER", p.accent_hover),
        ("ACCENTSOFT", p.accent_soft),
        ("BG", p.background),
        ("CARD", p.card),
        ("CARDHOVER", p.card_hover),
        ("CARDPRESSED", p.card_pressed),
        ("CTRL", p.control),
        ("CTRLHOVER", p.control_hover),
        ("CTRLPRESSED", p.control_pressed),
        ("CTRLSTROKE", p.control_stroke),
        ("CTRLTEXT", p.control_text),
        ("DIVIDER", p.divider),
        ("FOOTER", p.footer),
        ("HOVERSTROKE", p.hover_stroke),
        ("INPUT", p.input),
        ("INPUTFOCUS", p.input_focus),
        ("ONACCENT", p.on_accent),
        ("STROKE", p.stroke),
        ("TEXT", p.text),
        ("TEXT2", p.text_dim),
        ("TEXT3", p.text_faint),
        ("THUMB", p.thumb),
        ("TOGGLEOFF", p.toggle_off),
        ("TRACK", p.track),
    ];
    Ok(names
        .map(|(name, color)| format!("{name}=#{color:08X}"))
        .join(" "))
}

fn number<T: FromStr>(s: &str) -> Result<T, Failed> {
    s.parse().map_err(|_| Failed)
}

fn double(s: &str) -> Result<f64, Failed> {
    s.parse().map_err(|_| Failed)
}

fn when(s: &str) -> Result<WallTime, Failed> {
    let p: Vec<u16> = s
        .split(['-', ' ', ':'])
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| Failed)?;
    match p[..] {
        [year, month, day, hour, minute, second] => Ok(WallTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
        }),
        _ => Err(Failed),
    }
}

fn rect(s: &str) -> Result<Rect, Failed> {
    let p: Vec<f64> = s.split(',').map(double).collect::<Result<_, _>>()?;
    match p[..] {
        [left, top, width, height] => Ok(Rect::new(left, top, width, height)),
        _ => Err(Failed),
    }
}

fn areas(s: &str) -> Result<Vec<Rect>, Failed> {
    s.split(';').filter(|one| !one.is_empty()).map(rect).collect()
}

fn show(r: Rect) -> String {
    [r.left, r.top, r.width, r.height].map(num).join(",")
}

fn bit(b: bool) -> String {
    if b { "1" } else { "0" }.to_owned()
}

/// Whole numbers as such, anything else as its 64 bits: exact, whatever formats it.
fn num(d: f64) -> String {
    if d.abs() < 1e15 && d.fract() == 0.0 && !(d == 0.0 && d.is_sign_negative()) {
        format!("{d:.0}")
    } else {
        format!("x{:016x}", d.to_bits())
    }
}

fn join(items: impl IntoIterator<Item = String>) -> String {
    items.into_iter().map(|s| format!("\t{}", esc(&s))).collect()
}

fn opt(s: Option<&str>) -> String {
    s.map_or_else(|| "\\N".to_owned(), esc)
}

fn esc(s: &str) -> String {
    esc_units(s.encode_utf16())
}

fn esc_units(units: impl Iterator<Item = u16>) -> String {
    let mut out = String::new();
    for unit in units {
        match u8::try_from(unit) {
            Ok(b) if (b' '..127).contains(&b) && b != b'\\' && b != b'|' => out.push(char::from(b)),
            _ => {
                let _ = write!(out, "\\u{unit:04x}");
            }
        }
    }
    out
}

fn unescape(s: &str) -> Option<String> {
    if s == "\\N" {
        return None;
    }
    let mut units = Vec::with_capacity(s.len());
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        let escaped = rest
            .strip_prefix("\\u")
            .and_then(|r| u16::from_str_radix(r.get(..4)?, 16).ok());
        rest = &rest[if escaped.is_some() { 6 } else { c.len_utf8() }..];
        match escaped {
            Some(unit) => units.push(unit),
            None => units.extend_from_slice(c.encode_utf16(&mut [0; 2])),
        }
    }
    Some(String::from_utf16_lossy(&units))
}
