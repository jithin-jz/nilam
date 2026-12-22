//! What the Alt+Space box shows for what is typed, and what its keys do.

use crate::apps::{AppEntry, Query, rank, web_search};
use crate::store::Launches;
use crate::text::collapse;

pub const MAX_RESULTS: usize = 8;

/// As who an app is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rights {
    User,
    Administrator,
}

#[derive(Clone, Debug)]
pub enum Choice {
    /// The list of apps is still being read. Not something to start.
    Finding,
    App(Box<AppEntry>),
    /// An address to open in the browser.
    Web(String),
}

#[derive(Clone, Debug)]
pub struct Row {
    pub title: String,
    pub label: &'static str,
    pub choice: Choice,
}

/// The box while it is open.
#[derive(Clone, Debug, Default)]
pub struct Search {
    text: String,
    rows: Vec<Row>,
    selected: usize,
    /// Enter was pressed before there were any apps to start.
    waiting: Option<Rights>,
}

/// The apps to look in: `None` until they were read once, found or not.
pub type Apps<'a> = Option<&'a [AppEntry]>;

impl Search {
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    #[must_use]
    pub fn selected(&self) -> usize {
        self.selected
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Shows what fits the text. The best match is selected.
    pub fn type_text(&mut self, text: &str, apps: Apps, launches: &Launches) {
        // An Enter that waits for the apps was for the earlier text.
        self.waiting = None;
        text.clone_into(&mut self.text);
        self.fill(apps, launches);
        self.selected = 0;
    }

    /// The apps were read anew while the box was open. The row the user has
    /// moved to stays selected if it is still there.
    ///
    /// Returns what an earlier Enter now starts. With no apps at all the only
    /// row left is the web search, and what was typed is not sent there unasked.
    pub fn apps_changed(&mut self, apps: Apps, launches: &Launches) -> Option<(Choice, Rights)> {
        let kept = self.rows.get(self.selected).map(|row| row.title.clone());
        self.fill(apps, launches);
        self.selected = self
            .rows
            .iter()
            .position(|row| Some(&row.title) == kept.as_ref())
            .unwrap_or(0);
        let rights = self.waiting.take()?;
        apps.is_some_and(|apps| !apps.is_empty())
            .then(|| self.choose(0, rights))?
    }

    /// One row down or up, and around at the ends.
    pub fn step(&mut self, down: bool) {
        let count = self.rows.len();
        if count > 0 {
            self.selected = (self.selected + if down { 1 } else { count - 1 }) % count;
        }
    }

    pub fn select(&mut self, row: usize) {
        if row < self.rows.len() {
            self.selected = row;
        }
    }

    /// What to start for a row. `None` when there is nothing to start yet: that
    /// is then done as soon as the apps are there.
    pub fn choose(&mut self, row: usize, rights: Rights) -> Option<(Choice, Rights)> {
        match &self.rows.get(row)?.choice {
            Choice::Finding => {
                self.waiting = Some(rights);
                None
            }
            choice => Some((choice.clone(), rights)),
        }
    }

    fn fill(&mut self, apps: Apps, launches: &Launches) {
        self.rows.clear();
        if Query::new(&self.text).is_empty() {
            return;
        }
        if apps.is_none() {
            self.rows.push(Row {
                title: "Finding apps\u{2026}".to_owned(),
                label: "",
                choice: Choice::Finding,
            });
        }
        let started = |app: &AppEntry| launches.get(&app.key()) as usize;
        let found = rank(apps.unwrap_or_default(), &self.text, started, MAX_RESULTS);
        self.rows.extend(found.into_iter().map(|app| Row {
            title: app.name.clone(),
            label: app.label(),
            choice: Choice::App(Box::new(app.clone())),
        }));
        let term = collapse(&self.text);
        self.rows.push(Row {
            title: format!("Search the web for \u{201c}{term}\u{201d}"),
            label: "Google",
            choice: Choice::Web(web_search(&term)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::AppKind;

    fn apps() -> Vec<AppEntry> {
        [
            ("Visual Studio Code", AppKind::Shortcut, r"C:\s\Code.lnk"),
            ("Visual Studio 2022", AppKind::Shortcut, r"C:\s\VS.URL"),
            ("Visma", AppKind::Packaged, "Visma_0000000000000!App"),
            (
                "Vista Tools With A Long Name",
                AppKind::Program,
                r"C:\s\vista.exe",
            ),
        ]
        .map(|(name, kind, target)| AppEntry::new(name, kind, target))
        .into()
    }

    fn shown(search: &Search) -> Vec<String> {
        let rows = search.rows().iter();
        rows.map(|row| format!("{}/{}", row.title, row.label)).collect()
    }

    fn typed(text: &str, apps: Apps) -> Search {
        let mut search = Search::default();
        search.type_text(text, apps, &Launches::default());
        search
    }

    fn started(chosen: Option<(Choice, Rights)>) -> Option<(String, Rights)> {
        chosen.map(|(choice, rights)| match choice {
            Choice::App(app) => (app.name, rights),
            Choice::Web(url) => (url, rights),
            Choice::Finding => ("nothing".to_owned(), rights),
        })
    }

    #[test]
    fn rows_are_the_apps_and_then_the_web() {
        let apps = apps();
        assert_eq!(
            shown(&typed("vis", Some(&apps))),
            [
                "Visma/App",
                "Visual Studio 2022/Link",
                "Visual Studio Code/App",
                "Vista Tools With A Long Name/Program",
                "Search the web for \u{201c}vis\u{201d}/Google"
            ]
        );
        assert!(typed(" \t", Some(&apps)).rows().is_empty());
        let mut none = typed("  c&a \u{e9}\n+1 ", Some(&[]));
        assert_eq!(
            shown(&none),
            ["Search the web for \u{201c}c&a \u{e9} +1\u{201d}/Google"]
        );
        assert_eq!(
            started(none.choose(0, Rights::User)).unwrap().0,
            "https://www.google.com/search?q=c%26a%20%C3%A9%20%2B1"
        );
    }

    #[test]
    fn the_selection_goes_around_and_survives_a_new_list() {
        let mut apps = apps();
        let mut search = typed("vis", Some(&apps));
        search.step(false);
        assert_eq!(search.selected(), 4);
        search.step(true);
        search.step(true);
        assert_eq!(search.rows()[search.selected()].title, "Visual Studio 2022");
        apps.remove(2);
        assert!(search.apps_changed(Some(&apps), &Launches::default()).is_none());
        assert_eq!((search.selected(), search.rows().len()), (0, 4));
        apps.remove(1);
        let _ = search.apps_changed(Some(&apps), &Launches::default());
        assert_eq!(search.selected(), 0, "gone, so back to the best match");
        typed("", Some(&apps)).step(true);
    }

    #[test]
    fn enter_waits_for_the_apps_but_not_for_the_web() {
        let (apps, launches) = (apps(), Launches::default());
        let mut search = typed("code", None);
        assert_eq!(shown(&search)[0], "Finding apps\u{2026}/");
        assert!(search.choose(0, Rights::Administrator).is_none());
        let chosen = search.apps_changed(Some(&apps), &launches);
        let expected = Some(("Visual Studio Code".to_owned(), Rights::Administrator));
        assert_eq!(started(chosen), expected);
        assert!(search.apps_changed(Some(&apps), &launches).is_none(), "only once");

        let mut search = typed("code", None);
        assert!(search.choose(0, Rights::User).is_none());
        assert!(
            search.apps_changed(Some(&[]), &launches).is_none(),
            "no apps at all"
        );

        let mut search = typed("code", None);
        assert!(search.choose(0, Rights::User).is_none());
        search.type_text("cod", None, &launches);
        assert!(search.apps_changed(Some(&apps), &launches).is_none(), "typed on");
    }

    #[test]
    fn what_is_started_often_comes_first() {
        let apps = apps();
        let mut launches = Launches::default();
        for _ in 0..5 {
            launches.count(&apps[0].key());
        }
        let mut search = Search::default();
        search.type_text("visual", Some(&apps), &launches);
        assert_eq!(search.rows()[0].title, "Visual Studio Code");
    }
}
