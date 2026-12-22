# Contributing

Thanks for wanting to improve Nilam. This page is the short version of
what you need; [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains why the
code is shaped the way it is.

## Build and test

You need 64-bit Windows, [Rust](https://rustup.rs), and Visual Studio or the free
Build Tools with "Desktop development with C++". From the `rust` folder:

```
cargo build --release                       target\release\Nilam.exe
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The clear taskbar's helper (`taskbar\`) is C++. From the repository root:

```
.\taskbar\build.cmd    builds bin\taskbar\NilamTaskbar.dll and NilamTaskbarLoader.exe
```

Copy `bin\taskbar` to `rust\target\release\taskbar` to try it. Without it the
setting is greyed out. Its code runs inside Explorer, so keep it small, catch every
exception before it can leave a callback, and test an Explorer restart as well as a
normal start.

[rust/README.md](rust/README.md) has the rest: scripts that check the running app,
the search, the settings window and the installer, and how to make a package.

CI runs the lines above, compares the logic with the C# original, runs
PSScriptAnalyzer over the PowerShell scripts, and installs, updates and removes a
package.

## Try a change without touching your own widgets

Point the app at a scratch state folder. It becomes a separate profile with
its own single-instance lock, so it runs beside your installed copy and never
reads or writes your real layout and notes:

```powershell
$env:NILAM_STATE_DIR = "$env:TEMP\nilam-scratch"
.\rust\target\release\Nilam.exe
.\rust\target\release\Nilam.exe --exit      # asks that copy to save and close
```

The `nilam` command has no such switch. `nilam-cli.exe` started from the build
folder manages the Nilam that is installed on your PC, and so `uninstall` removes
that one. `check-install.ps1` tries it in a pretend account.

## The C# app

Nilam was a C# app up to 2.3.2. That source is still in `src`, `cli` and `tests`,
because the port is compared with it: `rust\tools\compare.ps1` puts the same
questions to both. It is not released any more and gets no new features. If you
change behaviour on purpose, leave the case out of the comparison, in
`rust\oracle\gen_inputs.py`, and say why in `rust\DECISIONS.md`.

It builds with `.\build.cmd`, using the compiler that is part of Windows. Do not
run `bin\cli\nilam.exe uninstall` from a clone: it takes the clone for an install.

## Rules of the house

- **Think twice before adding a dependency.** Two are compiled in, `windows`
  and `unicode-general-category`, and one stamps the exe. Nothing may need installing on a user's PC.
- **Calls into Windows stay in `platform`.** The rest of the app is safe code. An
  `unsafe` block says why it is sound.
- **No panics.** `unwrap`, `expect` and `panic!` are for tests; the lints insist.
- **Plain ASCII in `.cmd` and `.ps1` files.** They are read by hosts that guess
  encodings.
- **No silent failures.** An error is either handled or logged. If ignoring one
  really is correct, say why in a comment.
- **Logic that can be tested goes where it can be tested.** Layout, clock
  formatting, the playback clock, parsing: that is `nilam-core`, which knows no
  windows. Add tests when you change behaviour.
- **Comments explain why**, not what. Much of this code is the way it is because
  of something measured or something that broke; keep that knowledge next to it.

## Before you open a pull request

- the four `cargo` lines above are clean
- if you touched a script, it passes
  `Invoke-ScriptAnalyzer -Path . -Recurse -Settings ./PSScriptAnalyzerSettings.psd1`
- user-visible changes have a line under an `Unreleased` heading in
  `CHANGELOG.md`

## Releasing (maintainers)

1. Set the new number in `VERSION` and in `rust\Cargo.toml`, and run `cargo build`
   there so that `Cargo.lock` follows.
2. In `CHANGELOG.md`, turn the notes into a `## [x.y.z] - date` section, with the
   date as 2026-12-31.
3. Commit, then tag that commit and push the tag:

   ```
   git tag v3.0.1
   git push origin main v3.0.1
   ```

The release workflow refuses to publish unless the tag matches `VERSION`, the
change log has a dated section for it, which becomes the release notes, and
everything CI checks passes. **A pushed tag reaches users**: the one-line install
and `nilam update` take the latest release.
