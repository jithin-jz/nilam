# Changelog

All notable changes to Nilam are recorded here. Releases before 2.0 were
published under the name Desktop Widgets. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [3.1.1] - 2026-12-24

### Fixed

- The weather card has its link to Open-Meteo again, small, in the bottom right corner.
  Their terms ask for one wherever their data is shown, and 3.1.0 only had it in the
  card's right-click menu and in the settings window.

## [3.1.0] - 2026-12-24

### Changed

- **The cards are tidied up.** Labels, figures and bottom lines are at the same
  height on every card, and everything starts at the same distance from the edge.
  Labels are no longer in capitals, so that longer city names fit.
- **Less colour.** The bars for processor, memory and battery are thin white lines, and
  those for processor and memory are on the same line as the name and the number.
  Only the track that plays has a colour: its wave turns from white to sky blue.
- **The weather icons move.** The sun turns, clouds drift, rain and snow fall. There are
  icons for partly cloudy, drizzle, sleet and hail now, too. They are from
  [Meteocons](https://github.com/basmilius/meteocons) by Bas Milius. They rest while
  other windows cover the card, after a minute without mouse or keyboard, while
  battery saver is on, and when animation effects are off in Windows' settings.
- The clock has the weekday on top, AM or PM beside the time, and the month spelled out.
- The weather card no longer has "Open-Meteo" written on it. The credit and its link are
  in the card's right-click menu and in the settings window.
- In the search box, what you type is in line with the results.
- In the settings window, all icons look the same and are in one column.

### Fixed

- The media card says "Paused" or "Nothing playing" when that is so. It always said
  "Now playing".
- The cover no longer sits right on the wave, below an empty strip.
- A full bar is round at both ends.
- Empty notes say what the card is for.

## [3.0.1] - 2026-12-22

### Fixed

- **`nilam update` works when typed in PowerShell 7.** The installer stopped there
  before it had changed anything, in 2.x too. This also helps when you update from
  2.x, because the installer always comes from the latest release.
- When an update fails, its window stays open until you have read why.

## [3.0.0] - 2026-12-22

### Changed

- **Nilam is written in Rust now, and needs a quarter of the memory.** Where 2.3.2
  uses 52 MB, 3.0 uses 13, and a little less of the processor. Everything is where
  it was: the cards, the settings window, the Alt+Space search, the clear taskbar
  and the `nilam` command. Your settings, layout and notes are kept.
- **The installer brings ready-made programs** instead of compiling Nilam on your
  PC. It installs them only if their checksum is the published one, and only after
  the new version has started once on your PC. Until then the old one keeps running.
- **A 64-bit Windows is needed**, and on Arm Windows 11. On other PCs the installer
  says so and leaves 2.x as it is.
- The weather is also refreshed when you change networks, not only when you were
  offline before.
- A card tells screen readers what it shows. It used to say "Nilam".
- Alt+F4 no longer closes a card, which only came back with the next start.

### Fixed

- Installing works when the path of the temp folder has an "&" in it.
- The bars on the media card, for a track without a cover, always move while it
  plays and rest while it is paused.
- After Alt+F4 in the search box, Alt+Space opens it again.

## [2.3.2] - 2026-12-21

### Fixed

- **Store apps have their icons again in the Alt+Space search.** Calculator,
  Notepad, Settings and every other Store app showed a blank square on current
  Windows builds, which no longer keep the registry key the logo was looked up
  through. The package's folder now comes from the package API.
- **Typing never waits for an icon.** Icons are read on a background thread.
  The first one can take more than a second while Windows' icon list starts,
  and the box used to freeze for that long on the first letter.
- **Enter in the first seconds after start-up no longer searches the web.**
  While the app list was still being read, the only row was the web search, so
  "notepad" and Enter sent "notepad" to Google. The box now says it is finding
  apps, and Enter opens the best match as soon as the list is there.
- When a new app list arrives while the box is open, the row you moved to stays
  chosen.
- The box moves up on short screens instead of running off the bottom.
- Text pasted with tabs or line breaks is searched as words, and the box takes
  at most 200 characters.
- A web search that cannot be opened is logged and the box closes, instead of
  staying on screen.
- The app list is no longer read twice when the box is opened in the first
  eight seconds.

## [2.3.1] - 2026-12-18

### Fixed

- **Shortcuts that open an app through Explorer no longer start that way.** A
  Start menu shortcut whose target is `explorer.exe shell:AppsFolder\...` -
  often made to give a Store app a custom icon - was opened as it is by the
  Alt+Space search. That route starts a second Explorer which hands the work
  back through a helper, and it has been seen to spawn helpers in a loop with a
  busy cursor that will not clear. The search now starts the app itself,
  keeping the shortcut's name and icon, and leaves out such a shortcut when it
  points at anything other than a Store app.

## [2.3.0] - 2026-12-18

### Added

- **Search apps with Alt+Space.** A search box opens over whatever you are
  doing; type part of an app's name and press Enter to open it. It finds
  everything in the Start menu, Store apps included, by the start of the name,
  the start of any word ("code" for Visual Studio Code), initials ("vsc") or
  letters in order ("vscd"). The apps you open most rise to the top. The last
  row searches the web for what you typed. Up and Down choose, Escape closes,
  and Ctrl+Shift+Enter runs the app as administrator.
- Turn it on in **Settings > Launcher**. It is off until you do, because
  Alt+Space is also Windows' shortcut for a window's move and size menu. If
  another launcher already holds the key, Nilam waits and takes it as soon as
  the other app lets go.
- Apps start the way the Start menu starts them: through Explorer, as 64-bit
  programs, with the shortcut's own arguments and working folder.

## [2.2.2] - 2026-11-10

### Changed

- **Less memory after you have used Settings.** The settings window now runs in
  a process of its own, which ends when you close it. Opened inside the
  widgets, it left about 7 MB behind for the rest of the session - roughly a
  third more than the widgets need on their own (about 20 MB) - and nothing
  could give it back. It opens just as quickly, and Save applies your changes
  the same way. While it is open, Task Manager shows two Nilam processes.

## [2.2.1] - 2026-11-10

### Fixed

- **Cards follow the screen they are on.** Only a card you drag is remembered
  where you put it; the others take the default layout of the screen as it is
  now. Until now every card's default spot was saved the first time it was
  shown, so cards first shown on a laptop sat in the middle of a larger monitor,
  with the banner off centre. **If your cards are stuck like that, right-click
  any card and choose Reset positions once** - from then on they follow each
  screen.
- **Reset positions** forgets the saved spots instead of saving the current
  screen's defaults, so the cards go on following the screen afterwards.
- After a display change, the clear taskbar sends every taskbar its state again
  rather than only what changed, so a taskbar Windows has rebuilt does not stay
  solid.
- The clear taskbar's line in Settings is no longer cut off at the window's
  normal width, and the reason shown when it is unavailable wraps instead.

### Changed

- The README again says that only one taskbar tool can work at a time and where
  the clear taskbar's log is, and its settings picture shows the Taskbar switch.
- The installer's closing summary mentions `nilam uninstall`.

## [2.2.0] - 2026-11-10

### Added

- **Clear taskbar** (Windows 11, off by default). In Settings, under Taskbar:
  each monitor's taskbar turns fully see-through - background and top line -
  while nothing is open on it, and returns to exactly how Windows draws it when
  a window, Start, Search or Task View opens. It works by loading a small 64-bit
  helper into Explorer; turning the option off, exiting Nilam or Nilam crashing
  all put the taskbar back at once. The helper is C++ built by the release
  workflow, and the installer downloads it and checks its checksum. It cannot
  run alongside TranslucentTB or similar tools.
- **`nilam uninstall`** removes Nilam from the command line - the same uninstaller
  as Settings > Apps. It asks first (`--yes` skips the question) and keeps your
  layout, notes and settings unless you add `--purge`.

### Changed

- The README's opening picture is now a screenshot of a real desktop.

## [2.1.0] - 2026-11-09

### Added

- **Brightness in Settings.** A slider for each connected display: the laptop's
  own screen, and any external monitor that supports DDC/CI. Changes show as you
  drag, Save keeps them and Cancel puts them back. A monitor that cannot be
  dimmed from Windows gets a line saying so.

### Changed

- **Redesigned settings window** in the style of Windows 11's own Settings:
  cards with icons and a line of explanation, a switch tile for each widget,
  segmented choices for units and time format, and a Save button in the
  accent colour. It follows the Windows light or dark app mode and accent
  colour, its title bar matches, and under a contrast theme it uses the
  system colours. The window can be resized and scrolls when the screen is short.
- The picture folder has a **Browse** button that opens the standard Windows
  folder picker.

## [2.0.0] - 2026-10-13

A major version because the project has a new name, the launcher is gone, the
settings folder moved, and updates now come from published releases rather than
from the `main` branch. Installing 2.0 over Desktop Widgets 1.x replaces it and
carries your layout, notes and weather location over.

### Added

- **Settings window**, from any card's right-click menu or the notification
  icon: city search for the weather, Celsius or Fahrenheit, 12- or 24-hour
  clock, which cards to show, the idle-picture folder, card opacity, and start
  with Windows.
- **Notification-area icon**, so the app can be reached when no card is.
- **Michroma** is bundled (SIL Open Font License) as the banner's default font.
  Anurati is still preferred when you have added your own copy.
- A log file, `widgets.log`, capped at about half a megabyte, and crash handlers
  that write to it.
- Start menu shortcut and an entry under **Settings > Apps**.
- `Nilam.exe --exit` asks a running copy to save and close.
- The exe carries a version, product name, icon and manifest.
- A test suite and CI, both using the compiler that ships in Windows.
- Open-Meteo credit on the weather card and in the settings window.

### Changed

- **Renamed to Nilam.** The app, its exe (`Nilam.exe`), its install folder
  (`%LOCALAPPDATA%\Nilam`) and its repository carry the new name. *Nilam* is
  Malayalam for the ground: the layer the widgets sit on.
- **The command-line tool is `nilam`**, replacing `dwx`. It is found through a
  `PATH` entry for the install's `bin\cli` folder.
- **Updates come from releases.** The one-line installer and `nilam update`
  install the latest published release and verify its checksum. Previously both
  ran whatever was on `main` at that moment.
- Settings, layout and notes now live in `%APPDATA%\Nilam`.
- Start with Windows is a `Run` registry value pointing at the exe.
- The installer builds in a staging folder and only replaces a working copy once
  the new one has built. It no longer asks for latitude and longitude.
- The weather card refreshes when the machine wakes or the network returns,
  shows the age of a stale reading, and shows a moon on a clear night.
- The media buttons control the player shown on the card, falling back to a
  media key only when there is no session.
- The cards' drop shadow is removed and their background set to the equivalent
  flat colour. Idle CPU use measured 0.20% of one core against 2.34% before.

### Fixed

- A failed one-line install closed the PowerShell window before the error could
  be read.
- The installer misread coordinates on systems that use a decimal comma:
  `11.2448` was stored as `112448`, or rejected.
- The clock showed 20:23 as `08:23` with no AM/PM in 24-hour locales.
- On 1080p at 150% scaling the notes card overlapped the row above it.
- An install path containing `&` stopped the app at start-up without a message.
- Updating failed with duplicate-type errors once any source file had been
  renamed or removed upstream, leaving the widgets stopped.
- The cards disappeared whenever Show Desktop (Win+D) was used, because Windows
  raises the desktop above any window that cannot be minimised.
- A card dragged to a second monitor jumped back on every start.
- Notes could be lost: an unreadable file was treated as empty and then saved
  over, and writes were not atomic.
- The banner split weekday names by UTF-16 unit, breaking Indic, Thai, Arabic
  and Hebrew names.
- The battery card said "Charging" whenever mains power was connected.
- Disk space was read from `C:` rather than the system drive; the build and
  installer assumed Windows is in `C:\Windows`.
- Cover art was lost for the rest of a track after a transient session error.
- The uninstaller would delete any folder it was pointed at.

### Removed

- The VBScript launcher (`launcher\DesktopWidgets.vbs`). VBScript is deprecated
  in Windows and the exe never needed it.
- The copy of `dwx.exe` in `%LOCALAPPDATA%\Microsoft\WindowsApps`.
- The "Kiro" name from the namespace, settings folder, mutex, window title and
  user agent.

## [1.4.2] and earlier

Published as Desktop Widgets. See the
[commit history](https://github.com/jithin-jz/nilam/commits/main).
