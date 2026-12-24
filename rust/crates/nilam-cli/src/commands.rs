//! What each command says and does.

use std::fmt::Write as _;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use nilam_core::{atomic_file, semver, text};

use crate::release::{Latest, Release, Site, checksum_of};
use crate::shell::Script;

const INSTALLER: &str = "install.ps1";
const UNINSTALLER: &str = "uninstall.ps1";
const CHECKSUMS: &str = "SHA256SUMS.txt";

const HELP: &str = "\
nilam - command-line tool for Nilam, desktop widgets for Windows

  nilam version     Show the installed version and the latest release
  nilam update      Install the latest release if it is newer
  nilam install     Install or reinstall the latest release
  nilam uninstall   Remove Nilam; your layout, notes and settings are kept
                    --purge  delete those as well
                    --yes    do not ask first

To open the widgets themselves, find Nilam in the Start menu.";

/// The command, with everything outside of it that it touches.
pub struct Tool<'a> {
    pub site: Site,
    /// Where Nilam is, or would be, installed.
    pub folder: PathBuf,
    pub temp: PathBuf,
    pub out: &'a mut dyn Write,
    /// `None` when there is nobody to ask.
    pub answers: Option<&'a mut dyn BufRead>,
    pub start: &'a dyn Fn(&Script) -> Result<(), String>,
}

/// Says something. When nobody listens any more, as in `nilam version | select
/// -first 1`, that is no reason to stop halfway through an update.
macro_rules! say {
    ($tool:expr, $($text:tt)*) => {{
        let _ = writeln!($tool.out, $($text)*);
    }};
}

impl Tool<'_> {
    /// Whether all went well.
    pub fn run(mut self, args: &[String]) -> bool {
        let command = args
            .first()
            .map_or("version".to_owned(), |arg| arg.to_lowercase());
        let has = |flag: &str| args.iter().skip(1).any(|arg| arg.eq_ignore_ascii_case(flag));
        match command.as_str() {
            "version" | "-v" | "--version" => self.version(),
            // Both run the same installer, which can be run over an existing copy.
            // `update` stops when there is nothing newer; `install` repairs.
            "install" => return self.install(true),
            "update" => return self.install(false),
            "uninstall" => return self.uninstall(has("--purge"), has("--yes") || has("-y")),
            _ => say!(self, "{HELP}"),
        }
        true
    }

    fn version(&mut self) {
        let installed = self.installed();
        say!(self, "Nilam");
        say!(
            self,
            "  installed: {}",
            installed.as_deref().unwrap_or("not installed")
        );
        let release = match self.site.latest() {
            Latest::Unreachable => {
                say!(
                    self,
                    "  latest   : could not check (no network / GitHub unreachable)"
                );
                return;
            }
            Latest::None => {
                say!(self, "  latest   : no release has been published yet");
                return;
            }
            Latest::Release(release) => release,
        };
        let latest = release.version();
        say!(self, "  latest   : {latest}\n");
        match installed {
            None => say!(self, "Not installed yet. Run: nilam install"),
            Some(installed) if semver::is_newer(latest, &installed) => {
                say!(
                    self,
                    "Update available: {installed} -> {latest}\nRun: nilam update"
                );
            }
            Some(_) => say!(self, "Up to date."),
        }
    }

    fn install(&mut self, even_if_current: bool) -> bool {
        let release = match self.site.latest() {
            Latest::Unreachable => {
                say!(
                    self,
                    "Could not reach GitHub to look for the latest release. Check the connection and try again."
                );
                return false;
            }
            Latest::None => {
                say!(
                    self,
                    "No release has been published yet, so there is nothing to install from."
                );
                say!(
                    self,
                    "To run a development copy, build it from the source at {}.",
                    self.site.address()
                );
                return false;
            }
            Latest::Release(release) => release,
        };
        let latest = release.version();
        let installed = self.installed();
        if let Some(installed) = &installed
            && !even_if_current
            && !semver::is_newer(latest, installed)
        {
            say!(
                self,
                "Already up to date ({installed}). Use `nilam install` to reinstall anyway."
            );
            return true;
        }
        let what = if installed.is_none() {
            "Installing"
        } else {
            "Updating to"
        };
        say!(self, "{what} Nilam {latest} ...");

        let file = match self.fetch_installer(&release) {
            Ok(file) => file,
            Err(why) => {
                say!(self, "{why}");
                return false;
            }
        };
        say!(self, "A new window will show installer progress.");
        let script = Script {
            file,
            install_folder: self.folder.clone(),
            purge: false,
            working_folder: self.temp.clone(),
        };
        self.start(&script, "installer")
    }

    /// The installer is about to be run, so it has to be the file the release was
    /// published with. That catches a download that was cut short or damaged. It is
    /// no signature: it does not help against a release published by someone who
    /// should not have been able to.
    fn fetch_installer(&self, release: &Release) -> Result<PathBuf, String> {
        let tag = &release.tag;
        let failed = |why: String| format!("Could not download the installer for {tag}: {why}");
        let installer = self.site.download(release, INSTALLER).map_err(failed)?;
        let sums = self.site.download(release, CHECKSUMS).map_err(failed)?;
        let sums = String::from_utf8_lossy(&sums);
        let expected = checksum_of(INSTALLER, &sums);
        let actual = hex(&nilam_net::sha256(&installer)?);
        if !expected.is_some_and(|expected| expected.eq_ignore_ascii_case(&actual)) {
            let expected = expected.map_or_else(|| format!("(no entry for {INSTALLER})"), str::to_owned);
            return Err(format!(
                "The downloaded installer does not match the checksum published with {tag}.
  expected: {expected}
  actual  : {actual}
Nothing was installed. Try again; if it keeps happening, report it at {}/issues",
                self.site.address()
            ));
        }
        // One folder, used again each time, so that updates leave no trail.
        let folder = self.temp.join("Nilam-update");
        let file = folder.join(INSTALLER);
        std::fs::create_dir_all(&folder)
            .and_then(|()| std::fs::write(&file, &installer))
            .map_err(|error| failed(error.to_string()))?;
        Ok(file)
    }

    /// Runs the install's own `uninstall.ps1`, as the button under Settings > Apps
    /// does, so that there is one way of removing Nilam and not two.
    fn uninstall(&mut self, purge: bool, yes: bool) -> bool {
        let folder = self.folder.clone();
        let file = folder.join(UNINSTALLER);
        if !file.is_file() {
            say!(
                self,
                "No Nilam install was found at {}, so there is nothing to remove.",
                folder.display()
            );
            return false;
        }
        let version = self
            .installed()
            .map(|version| format!(" {version}"))
            .unwrap_or_default();
        say!(self, "This removes Nilam{version} from {},", folder.display());
        say!(
            self,
            "with its Start menu entry, start-with-Windows entry and this command."
        );
        say!(
            self,
            "{}",
            if purge {
                "Your layout, notes and settings will be deleted as well."
            } else {
                "Your layout, notes and settings are kept. Add --purge to delete them too."
            }
        );
        if !yes && !self.may_remove() {
            return false;
        }
        let script = Script {
            file,
            install_folder: folder,
            purge,
            working_folder: self.temp.clone(),
        };
        let started = self.start(&script, "uninstaller");
        if started {
            say!(self, "A new window shows the uninstaller's progress.");
        }
        started
    }

    fn may_remove(&mut self) -> bool {
        let Some(answers) = &mut self.answers else {
            say!(
                self,
                "Nothing was removed. Run `nilam uninstall --yes` to confirm without a prompt."
            );
            return false;
        };
        let _ = write!(self.out, "Remove it? [y/N] ");
        let _ = self.out.flush();
        let mut answer = String::new();
        let is_yes = answers.read_line(&mut answer).is_ok() && text::trim(&answer).starts_with(['y', 'Y']);
        if !is_yes {
            say!(self, "Nothing was removed.");
        }
        is_yes
    }

    fn start(&mut self, script: &Script, what: &str) -> bool {
        let started = (self.start)(script);
        if let Err(why) = &started {
            say!(self, "Could not start the {what}: {why}");
        }
        started.is_ok()
    }

    fn installed(&self) -> Option<String> {
        version_in(&self.folder)
    }
}

fn version_in(folder: &Path) -> Option<String> {
    let version = atomic_file::read_all_text(&folder.join("VERSION")).ok()??;
    Some(text::trim(&version).to_owned())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::io::Read as _;
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    /// A stand-in for GitHub, with a release `v3.1.0` or without one.
    fn github(tag: Option<&'static str>, sums: &'static str) -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                // All of it. Hanging up with something unread resets the connection,
                // and the answer may be lost with it.
                let (mut request, mut chunk) = (Vec::new(), [0u8; 2048]);
                while !request.ends_with(b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(length @ 1..) => request.extend_from_slice(&chunk[..length]),
                        _ => break,
                    }
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                let ok =
                    |body: &str| format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                let moved = |to: &str| {
                    format!(
                        "HTTP/1.1 302 Found\r\nLocation: https://github.com/jithin-jz/nilam/releases{to}\r\nContent-Length: 0\r\n\r\n"
                    )
                };
                let files = "/jithin-jz/nilam/releases/download/v3.1.0/";
                // Somebody who connects and says nothing gets no answer.
                let Some(path) = request.split(' ').nth(1) else {
                    continue;
                };
                let answer = match path {
                    "/jithin-jz/nilam/releases/latest" => {
                        moved(&tag.map(|tag| format!("/tag/{tag}")).unwrap_or_default())
                    }
                    path if path == format!("{files}install.ps1") => ok("abc"),
                    path if path == format!("{files}SHA256SUMS.txt") => ok(sums),
                    _ => "HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n".to_owned(),
                };
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        Site {
            host: "127.0.0.1",
            port,
            secure: false,
        }
    }

    /// The checksum of "abc".
    const RIGHT: &str =
        "00  Nilam.zip\nBA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD  install.ps1\n";

    struct Outcome {
        went_well: bool,
        said: String,
        started: Vec<Script>,
    }

    struct Bench {
        root: PathBuf,
        folder: PathBuf,
    }

    impl Bench {
        fn new(name: &str, version: Option<&str>) -> Self {
            let root = std::env::temp_dir().join(format!("nilam-cli-{name}-{}", std::process::id()));
            let folder = root.join("Nilam");
            fs::create_dir_all(&folder).unwrap();
            if let Some(version) = version {
                fs::write(folder.join("VERSION"), format!("{version}\r\n")).unwrap();
                fs::write(folder.join("uninstall.ps1"), "").unwrap();
            }
            Self { root, folder }
        }

        fn run(&self, site: Site, args: &str, answer: Option<&str>) -> Outcome {
            let (mut out, started) = (Vec::new(), RefCell::new(Vec::new()));
            let mut answer = answer.map(str::as_bytes);
            let tool = Tool {
                site,
                folder: self.folder.clone(),
                temp: self.root.clone(),
                out: &mut out,
                answers: answer.as_mut().map(|answer| answer as &mut dyn BufRead),
                start: &|script| {
                    started.borrow_mut().push(script.clone());
                    Ok(())
                },
            };
            let args: Vec<String> = args.split_whitespace().map(str::to_owned).collect();
            Outcome {
                went_well: tool.run(&args),
                said: String::from_utf8(out).unwrap(),
                started: started.into_inner(),
            }
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    /// Bound and closed again, so nobody answers.
    fn nobody() -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        Site {
            host: "127.0.0.1",
            port: listener.local_addr().unwrap().port(),
            secure: false,
        }
    }

    #[test]
    fn version_compares_with_the_latest_release() {
        let older = Bench::new("older", Some("2.3.2"));
        let outcome = older.run(github(Some("v3.1.0"), RIGHT), "", None);
        assert!(outcome.went_well);
        assert_eq!(
            outcome.said,
            "Nilam\n  installed: 2.3.2\n  latest   : 3.1.0\n\nUpdate available: 2.3.2 -> 3.1.0\nRun: nilam update\n"
        );
        let same = Bench::new("same", Some("3.1.0"));
        let outcome = same.run(github(Some("v3.1.0"), RIGHT), "--VERSION", None);
        assert!(outcome.said.ends_with("  latest   : 3.1.0\n\nUp to date.\n"));
        let none = Bench::new("none", None);
        let outcome = none.run(github(None, RIGHT), "-v", None);
        assert_eq!(
            outcome.said,
            "Nilam\n  installed: not installed\n  latest   : no release has been published yet\n"
        );
        let outcome = none.run(nobody(), "version", None);
        assert!(outcome.went_well && outcome.said.contains("could not check"));
    }

    #[test]
    fn an_update_starts_the_installer_it_checked() {
        let bench = Bench::new("update", Some("3.0.9"));
        let outcome = bench.run(github(Some("v3.1.0"), RIGHT), "update", None);
        assert!(outcome.went_well, "{}", outcome.said);
        let file = bench.root.join(r"Nilam-update\install.ps1");
        assert_eq!(fs::read(&file).unwrap(), b"abc");
        assert_eq!(
            outcome.started,
            [Script {
                file,
                install_folder: bench.folder.clone(),
                purge: false,
                working_folder: bench.root.clone(),
            }]
        );
        assert!(outcome.said.starts_with("Updating to Nilam 3.1.0 ...\n"));
    }

    #[test]
    fn an_update_needs_something_newer_and_a_repair_does_not() {
        let bench = Bench::new("current", Some("3.1.0"));
        let site = github(Some("v3.1.0"), RIGHT);
        let outcome = bench.run(site, "update", None);
        assert!(outcome.went_well && outcome.started.is_empty());
        assert_eq!(
            outcome.said,
            "Already up to date (3.1.0). Use `nilam install` to reinstall anyway.\n"
        );
        let outcome = bench.run(site, "install", None);
        assert_eq!(outcome.started.len(), 1, "{}", outcome.said);
        let nothing = Bench::new("nothing", None);
        let outcome = nothing.run(site, "update", None);
        assert_eq!(outcome.started.len(), 1, "{}", outcome.said);
        assert!(outcome.said.starts_with("Installing Nilam 3.1.0 ...\n"));
    }

    #[test]
    fn a_damaged_installer_is_not_run() {
        for sums in ["", "ba78  install.ps1\n"] {
            let bench = Bench::new("damaged", Some("2.3.2"));
            let outcome = bench.run(github(Some("v3.1.0"), sums), "install", None);
            assert!(!outcome.went_well && outcome.started.is_empty());
            assert!(
                outcome
                    .said
                    .contains("does not match the checksum published with v3.1.0")
            );
            assert!(!bench.root.join("Nilam-update").exists(), "nor kept");
        }
    }

    #[test]
    fn a_release_without_an_installer_or_no_release_installs_nothing() {
        let bench = Bench::new("without", Some("2.3.2"));
        for (site, why) in [
            (
                github(Some("v9.0.0"), RIGHT),
                "installer for v9.0.0: 127.0.0.1 answered 404",
            ),
            (github(None, RIGHT), "No release has been published yet"),
            (nobody(), "Could not reach GitHub"),
        ] {
            let outcome = bench.run(site, "update", None);
            assert!(!outcome.went_well && outcome.started.is_empty());
            assert!(outcome.said.contains(why), "{}", outcome.said);
        }
    }

    #[test]
    fn removing_needs_a_yes() {
        let bench = Bench::new("remove", Some("3.1.0"));
        for (answer, says) in [
            (None, "Run `nilam uninstall --yes`"),
            (Some("\n"), "Nothing was removed."),
            (Some(""), "Nothing was removed."),
            (Some("no, yes\n"), "Nothing was removed."),
        ] {
            let outcome = bench.run(nobody(), "uninstall --purge", answer);
            assert!(!outcome.went_well && outcome.started.is_empty(), "{answer:?}");
            assert!(outcome.said.contains(says), "{}", outcome.said);
        }
        for (args, answer, purge) in [
            ("uninstall", Some(" Yes\n"), false),
            ("uninstall --yes", None, false),
            ("Uninstall -Y --PURGE", None, true),
        ] {
            let outcome = bench.run(nobody(), args, answer);
            assert!(outcome.went_well, "{}", outcome.said);
            assert_eq!(outcome.started[0].purge, purge);
            assert_eq!(outcome.started[0].file, bench.folder.join("uninstall.ps1"));
            assert_eq!(outcome.started[0].working_folder, bench.root);
        }
        let none = Bench::new("remove-none", None);
        let outcome = none.run(nobody(), "uninstall --yes", None);
        assert!(!outcome.went_well && outcome.said.starts_with("No Nilam install was found at"));
    }

    #[test]
    fn anything_else_gets_help() {
        let bench = Bench::new("help", None);
        for args in ["help", "--help", "remove"] {
            let outcome = bench.run(nobody(), args, None);
            assert!(outcome.went_well && outcome.said.contains("nilam uninstall   Remove Nilam;"));
        }
    }
}
