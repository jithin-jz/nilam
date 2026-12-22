# Nilam in Rust

A port in progress. The C# app in `src/` is still the one that ships; nothing
here is part of a release yet. [MAP.md](MAP.md) says what has been ported,
[DECISIONS.md](DECISIONS.md) where the port differs and why.

| Folder | What it is |
| --- | --- |
| `crates/nilam-core` | Layout, settings, weather, search and text logic. No windows. |
| `crates/nilam-app` | The desktop app, `Nilam.exe`. Win32, Direct2D and DirectWrite. |
| `crates/nilam-cli` | The `nilam` command: version, update, install, uninstall. |
| `crates/nilam-net` | Small downloads and checksums, for the two above. |
| `crates/nilam-oracle` | `nilam-core` behind a command line, for the comparison below. |
| `install` | The installer. The uninstaller and `install.cmd` are the ones in the repository root. |
| `oracle` | The C# half of the comparison and the inputs both halves get. |
| `app-cases` | What the C# half answered, recorded by [rust-anything]. |

## Building

Needs the stable Rust toolchain for `x86_64-pc-windows-msvc`. From this folder:

```
cargo build --release
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

Set `NILAM_STATE_DIR` to an empty folder to run `target\release\Nilam.exe`
beside an installed copy, with settings of its own. The clear taskbar needs the
helper: copy `bin\taskbar` from the repository root to `target\release\taskbar`.

`target\release\nilam-cli.exe` is the `nilam` command. Run from there it manages the
copy of Nilam that is installed on your PC, if there is one: `uninstall` means it.

## Packaging

```
.\taskbar\build.cmd              # once, from the repository root
pwsh rust\tools\package.ps1
```

That makes `rust\dist`: the installer, stamped with the version and the checksum of
what it installs, the files for it, a portable zip and `SHA256SUMS.txt`. Attached to
a GitHub release under the tag it was stamped with, they are what the one-liner and
`nilam update` look for. The script publishes nothing.

To install a package without a release:

```
rust\install\install.ps1 -SourcePath rust\dist\Nilam-<version>-install-x64.zip
```

Still to be done before a Rust version can ship: `.github/workflows` builds, tests
and releases the C# app only, and `VERSION`, the change log and the documents in the
repository root describe that one.

## Checking the port against the original

`build.cmd oracle` compiles the real C# sources with a small console program in
front of them. It answers one call per line, and `nilam-oracle` answers the same
calls from Rust. From the repository root:

```
.\build.cmd oracle
rust-anything app drift . --build rust\target\release\nilam-oracle.exe
```

That replays the recording against both. After a change to `oracle/Oracle.cs` or
`oracle/gen_inputs.py`, record again:

```
python rust\oracle\gen_inputs.py > rust\oracle\inputs.jsonl
rust-anything app record . --inputs rust/oracle/inputs.jsonl --no-traps --name Oracle -- bin/Oracle.exe
```

Day, month and time formats come from Windows, so a recording made on one
Windows build may not match another; a mismatch there needs a look at both sides
before it is called a bug.

The recording covers `nilam-core` only. The app itself is checked by five
scripts, which run it on throwaway profiles and leave an installed copy alone.
Run them one at a time, on a computer that stays awake, and leave the mouse alone:
two search boxes or settings windows at once disturb each other, and a card that is
being dragged follows the real mouse.

```
pwsh rust\tools\check-app.ps1      # positions, dragging, settings, exit
pwsh rust\tools\check-cards.ps1    # all cards beside the C# ones, notes, menus, tray
pwsh rust\tools\check-search.ps1   # the search box, on screen for a few seconds
pwsh rust\tools\check-settings.ps1 # the settings window, likewise; looks up one city online
pwsh rust\tools\check-install.ps1  # installs, updates and removes rust\dist in a pretend account
```

Its looks are compared by eye. With `NILAM_SAMPLES` set to a folder, `cargo test
painted` leaves a picture of each card and of the search box there, as raw BGRA
with the size in the name.

Five tests use the real thing and only run when told to, with `--ignored`:

| Test | What it uses |
| --- | --- |
| `the_real_service` | The weather service |
| `displays_of_this_computer` | Your displays; `--nocapture` prints them and their brightness |
| `the_real_start_menu` | Your apps; `--nocapture` prints them |
| `the_real_windows` | Your open windows; `--nocapture` prints them |
| `the_real_taskbar` | Your taskbar, which turns clear for a second. An installed Nilam has to have the clear taskbar on. |

[rust-anything]: https://github.com/erkamyaman/rust-anything
