//! How well an app's name fits what was typed into the Alt+Space search.
//!
//! Works on UTF-16 units, as the original does: the scores depend on lengths
//! and positions.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::nls::{lower_invariant, upper_invariant};
use crate::text::{collapse, escape_data, is_letter_or_digit, same_name, trim};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppKind {
    /// A .lnk, .url or .appref-ms file in a Start menu folder.
    Shortcut,
    /// A Store or MSIX app, started by its `AppUserModelID`.
    Packaged,
    /// A program the Start menu lists without a shortcut file (Magnifier, say).
    Program,
}

/// One thing the launcher can start.
#[derive(Clone, Debug)]
pub struct AppEntry {
    pub name: String,
    pub kind: AppKind,
    /// The shortcut or exe path, or the `AppUserModelID`.
    pub target: String,
    /// A shortcut that has an icon of its own for a packaged app.
    pub icon: Option<PathBuf>,
    lower: Vec<u16>,
    words: Vec<Vec<u16>>,
    initials: Vec<u16>,
    /// Uninstallers and the like, hidden unless the search asks for them.
    noise: bool,
}

impl AppEntry {
    #[must_use]
    pub fn new(name: &str, kind: AppKind, target: &str) -> Self {
        // Prepared once, here, rather than on every keystroke.
        let lower = lower_invariant(&utf16(name));
        let words = split_words(&lower);
        let initials = words.iter().filter_map(|w| w.first().copied()).collect();
        let noise = contains(&lower, &utf16("uninstall")) || lower.starts_with(&utf16("uninst"));
        Self {
            name: name.to_owned(),
            kind,
            target: target.to_owned(),
            icon: None,
            lower,
            words,
            initials,
            noise,
        }
    }

    #[must_use]
    pub fn lower(&self) -> String {
        String::from_utf16_lossy(&self.lower)
    }

    pub fn words(&self) -> impl Iterator<Item = String> {
        self.words.iter().map(|w| String::from_utf16_lossy(w))
    }

    #[must_use]
    pub fn initials(&self) -> &[u16] {
        &self.initials
    }

    #[must_use]
    pub fn is_noise(&self) -> bool {
        self.noise
    }

    /// What the list says at the end of the entry's row.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self.kind {
            AppKind::Program => "Program",
            AppKind::Shortcut if has_extension(&self.target, "url") => "Link",
            AppKind::Shortcut | AppKind::Packaged => "App",
        }
    }

    /// Identifies the entry in the launch counts; stable across scans.
    #[must_use]
    pub fn key(&self) -> String {
        let kind = match self.kind {
            AppKind::Shortcut => "shortcut",
            AppKind::Packaged => "packaged",
            AppKind::Program => "program",
        };
        format!(
            "{kind}:{}",
            String::from_utf16_lossy(&lower_invariant(&utf16(&self.target)))
        )
    }
}

/// What was typed: lower case, trimmed, runs of spaces made single.
#[derive(Clone, Debug)]
pub struct Query(Vec<u16>);

impl Query {
    #[must_use]
    pub fn new(typed: &str) -> Self {
        Self(lower_invariant(&utf16(&collapse(typed))))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

const SPACE: u16 = b' ' as u16;
/// Each launch adds this much, up to `MAX_BOOST_LAUNCHES` launches.
const BOOST_PER_LAUNCH: usize = 8;
const MAX_BOOST_LAUNCHES: usize = 30;

/// Higher is better; `None` when the name does not fit at all.
#[must_use]
pub fn score(app: &AppEntry, query: &Query) -> Option<usize> {
    let (name, q) = (&app.lower, &query.0);
    if q.is_empty() {
        return None;
    }
    // Far above the rest, so no number of launches lifts another app over the
    // one whose whole name was typed.
    if name == q {
        return Some(2000);
    }
    if name.starts_with(q) {
        return Some(900 - (name.len() - q.len()).min(50));
    }

    let tokens: Vec<&[u16]> = q.split(|&u| u == SPACE).collect();
    if tokens.len() == 1 {
        if let Some(i) = app.words.iter().position(|w| w.starts_with(q)) {
            return Some(700 - i.min(5) * 10);
        }
    } else if every_token_starts_a_word(&tokens, &app.words) {
        return Some(650);
    }

    if q.len() >= 2 && tokens.len() == 1 && app.initials.starts_with(q) {
        return Some(if app.initials.len() == q.len() { 620 } else { 600 });
    }
    if let Some(at) = find(name, q) {
        return Some(400 - at.min(50));
    }

    // Letters in order with gaps: "vscd" in "visual studio code". Only from the
    // start of a word and with few letters skipped; anything looser matched
    // "code" to Steps Recorder and Microsoft Edge.
    let compact: Vec<u16> = q.iter().copied().filter(|&u| u != SPACE).collect();
    if compact.len() >= 3
        && let Some(gaps) = subsequence_gaps(name, &compact)
        && gaps <= compact.len() * 4
    {
        return Some(100 + 100usize.saturating_sub(gaps * 3));
    }
    None
}

/// The best matches first. Launch counts lift the apps a person actually uses,
/// enough to reorder close matches but not to put a loose one above an exact one.
pub fn rank<'a>(
    apps: &'a [AppEntry],
    typed: &str,
    launches: impl Fn(&AppEntry) -> usize,
    max: usize,
) -> Vec<&'a AppEntry> {
    let query = Query::new(typed);
    let wants_noise = contains(&query.0, &utf16("unin"));
    let mut hits: Vec<(usize, &AppEntry)> = apps
        .iter()
        .filter(|app| !app.noise || wants_noise)
        .filter_map(|app| {
            let score = score(app, &query)?;
            Some((
                score + launches(app).min(MAX_BOOST_LAUNCHES) * BOOST_PER_LAUNCH,
                app,
            ))
        })
        .collect();
    hits.sort_by(|(a_score, a), (b_score, b)| b_score.cmp(a_score).then_with(|| shorter_first(a, b)));
    hits.into_iter().take(max).map(|(_, app)| app).collect()
}

fn shorter_first(a: &AppEntry, b: &AppEntry) -> Ordering {
    let (a, b) = (utf16(&a.name), utf16(&b.name));
    a.len()
        .cmp(&b.len())
        .then_with(|| upper_invariant(&a).cmp(&upper_invariant(&b)))
}

/// Keeps the first entry of each name. Callers pass shortcuts first: they carry
/// the arguments, working folder and taskbar identity the app's installer chose.
///
/// Compared on letters and digits only: the Start menu has both `RecoveryDrive`
/// (a shortcut) and `Recovery Drive` (the program).
#[must_use]
pub fn dedupe(apps: Vec<AppEntry>) -> Vec<AppEntry> {
    let mut seen = HashSet::new();
    apps.into_iter()
        .filter(|app| seen.insert(app.words.concat()))
        .collect()
}

fn split_words(lower: &[u16]) -> Vec<Vec<u16>> {
    let words: Vec<Vec<u16>> = lower
        .split(|&u| !is_letter_or_digit(u))
        .filter(|w| !w.is_empty())
        .map(<[u16]>::to_vec)
        .collect();
    match (words.is_empty(), lower.is_empty()) {
        (false, _) => words,
        (true, false) => vec![lower.to_vec()],
        (true, true) => vec![vec![SPACE]],
    }
}

fn every_token_starts_a_word(tokens: &[&[u16]], words: &[Vec<u16>]) -> bool {
    let mut used = vec![false; words.len()];
    tokens.iter().all(|token| {
        let found = (0..words.len()).find(|&i| !used[i] && words[i].starts_with(token));
        found.is_some_and(|i| {
            used[i] = true;
            true
        })
    })
}

/// Characters skipped to find every letter of `q` in order in `name`, starting
/// at the beginning of a word; the fewest over every such start.
fn subsequence_gaps(name: &[u16], q: &[u16]) -> Option<usize> {
    let (&first, rest) = q.split_first()?;
    (0..name.len())
        .filter(|&start| name[start] == first && (start == 0 || !is_letter_or_digit(name[start - 1])))
        .filter_map(|start| {
            let mut wanted = rest.iter().peekable();
            let mut gaps = 0;
            for unit in &name[start + 1..] {
                match wanted.peek() {
                    None => break,
                    Some(&w) if w == unit => {
                        wanted.next();
                    }
                    Some(_) => gaps += 1,
                }
            }
            wanted.peek().is_none().then_some(gaps)
        })
        .min()
}

/// Whether an id from the Start menu is a Store app's: `Name_PublisherHash!App`,
/// the hash 13 characters long.
#[must_use]
pub fn is_packaged_id(id: &str) -> bool {
    let Some((family, app)) = id.split_once('!') else {
        return false;
    };
    let Some((name, hash)) = family.rsplit_once('_') else {
        return false;
    };
    let is_path = |s: &str| s.contains(['\\', '/']);
    !name.is_empty()
        && !is_path(name)
        && hash.chars().count() == 13
        && hash.chars().all(|c| c.is_ascii_alphanumeric())
        && !app.is_empty()
        && !is_path(app)
}

/// The app id a shortcut such as `explorer.exe shell:AppsFolder\...!App` opens,
/// or `None` when the shortcut is not one of those. Opening such a shortcut
/// starts a second Explorer that hands the launch back through a COM factory,
/// and that has been seen to spawn helpers in a loop.
#[must_use]
pub fn apps_folder_id<'a>(target: &str, arguments: &'a str) -> Option<&'a str> {
    let target = trim(target).trim_matches('"');
    let file = target.rsplit(['\\', '/', ':']).next()?;
    if !same_name(file, "explorer.exe") {
        return None;
    }
    let arguments = trim(trim(arguments).trim_matches('"'));
    [
        "shell:AppsFolder\\",
        "shell:::{4234d49b-0245-4df3-b780-3893943456e1}\\",
    ]
    .iter()
    .find_map(|prefix| {
        let (head, id) = arguments.split_at_checked(prefix.len())?;
        (same_name(head, prefix) && !id.is_empty()).then_some(id)
    })
}

/// `{1AC14E77-...}\magnify.exe` to `C:\Windows\System32\magnify.exe`, for the
/// known folders the Start menu uses this way. `None` for any other kind of id.
#[must_use]
pub fn known_folder_path(id: &str) -> Option<PathBuf> {
    let (guid, file) = id.strip_prefix('{')?.split_once("}\\")?;
    if guid.len() != 36 || file.is_empty() {
        return None;
    }
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let windows = || variable("windir").unwrap_or_else(|| PathBuf::from("C:\\Windows"));
    let folder = match guid.to_ascii_uppercase().as_str() {
        "1AC14E77-02E7-4E5D-B744-2EB1AE5198B7" => windows().join("System32"),
        "D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27" => windows().join("SysWOW64"),
        "F38BF404-1D43-42F2-9305-67DE0B28FC23" => windows(),
        "6D809377-6AF0-444B-8957-A3773F02200E" => {
            variable("ProgramW6432").or_else(|| variable("ProgramFiles"))?
        }
        "7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E" => variable("ProgramFiles(x86)")?,
        _ => return None,
    };
    Some(folder.join(file))
}

/// The address that searches the web for what was typed.
#[must_use]
pub fn web_search(term: &str) -> String {
    "https://www.google.com/search?q=".to_owned() + &escape_data(term)
}

fn has_extension(file: &str, extension: &str) -> bool {
    Path::new(file)
        .extension()
        .is_some_and(|its| its.eq_ignore_ascii_case(extension))
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn find(haystack: &[u16], needle: &[u16]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn contains(haystack: &[u16], needle: &[u16]) -> bool {
    find(haystack, needle).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best(typed: &str) -> Option<String> {
        let apps: Vec<AppEntry> = [
            "Visual Studio Code",
            "Visual Studio 2022",
            "Steps Recorder",
            "Notepad",
            "Uninstall Notepad",
        ]
        .into_iter()
        .map(|n| AppEntry::new(n, AppKind::Shortcut, n))
        .collect();
        rank(&apps, typed, |_| 0, 8).first().map(|a| a.name.clone())
    }

    #[test]
    fn finds_word_starts_and_initials() {
        assert_eq!(best("vsc").as_deref(), Some("Visual Studio Code"));
        assert_eq!(best("code").as_deref(), Some("Visual Studio Code"));
        assert_eq!(best("  NOTE\t").as_deref(), Some("Notepad"));
        assert_eq!(best("uninstall").as_deref(), Some("Uninstall Notepad"));
        assert_eq!(best("zzz"), None);
    }
}
