# Decisions

What the port does on purpose, where that is not obvious from the original.

## Approach

- **Win32 and Direct2D, no UI framework.** The point of the port is a small
  process. A web view or a widget toolkit would give that back.
- **Drawn in software**, as in the original (`src/Program.cs`): a graphics driver
  costs more memory than the cards are worth.
- **64-bit.** The original is 32-bit. Its taskbar helper is a separate C++
  component and stays as it is.
- **Behaviour is recorded, not remembered.** Where C# or .NET does something odd
  that a user can see, the port does it too.
- **rust-anything records and replays; the Rust is written by hand.** The tool
  can only call `public static` C# methods and Nilam has none, so it is pointed
  at a console program built from the original sources.

## Differences from the original

- **Letters newer than 2015.** App search compares letters and digits only. .NET
  Framework's table of letters stops at Unicode 8; the port's is current. The 259
  characters concerned are left out of that one comparison, in
  `oracle/gen_inputs.py`. No other character differs.
- **The 17th digit of a number in `layout.json`.** .NET Framework prints it one
  off now and then; the number read back is the same. The written file is
  compared up to 15 digits, the numbers read from it exactly. The app writes
  multiples of 8.
- **The clock wakes once a minute**, not once a second. It showed nothing that
  changes in between.
- **The card's window title is its content** ("01.30 PM, Tuesday, 22 December 2026"),
  so that a screen reader has something to say. The original's is "Nilam".
- **Notes use Windows' rich edit engine**, set to plain text. Right-to-left text
  and input methods come with it. The scroll bar is a slim one
  with its room always kept, so lines break a little later than in the original
  with its bar showing. Tab and Escape do nothing.
- **Saved notes have Windows line ends**, whatever the file had before.
- **The bars of a track without a cover** move while it plays and rest while it
  is paused, as a comment in `src/MediaCard.cs` says they should. The original
  only decides when the cover changes: they may stay at rest during a track, or
  go on moving after a pause.
- **Alt+F4 does not close a card.** There would be no way to get it back but a restart.
- **Any new network address** makes the weather and the rest refresh, not only
  the change from offline to online.
- **The search box is made when it opens** and gone when it closes, rather than
  kept hidden. It is there as quickly, and a contrast theme or another monitor
  counts from the next time on.
- **Alt+F4 closes the search box** like Escape. By its source, the original keeps
  the closed window and cannot show it again.
- **A click on a result needs the press and the release on the same row.** The
  original only looks at the release.
- **An app is started in the background** and the box closes at once. The original
  waits for Windows first. A start is counted once Windows says it worked.
- **App icons come from Windows** alone, which finds those of Store apps too. The
  original looks through the packages for them. A shortcut to a Store app without
  an icon of its own shows the app's, where the original shows File Explorer's.
- **Screen readers get the search box and the settings window** through UI
  Automation, with the names, order and positions the original has. Icons without
  a name are left out, and what is scrolled away is marked as off screen.
- **The log says why** when the clear taskbar is on but cannot work.
- **`MOVED.txt`**, left behind when an old folder is imported, has no date.

## The looks of the cards

Up to 3.0.1 the cards looked like the original's. Since then they have a design of
their own, so comparing them with it by eye says nothing any more:

- **One grid**, in `cards/mod.rs`. Cards stand side by side, so their labels, figures
  and bottom lines are at the same heights. The original places each card's lines
  by their own heights, and starts them 18, 19 or 21 from the edge.
- **Two whites for text**, one for what a card says and one for what that is about. The
  original has six that can hardly be told apart.
- **One accent**, sky blue, for the track that plays: its wave turns from white to that
  on the way to the end, as in the original. The bars for processor, memory and battery
  are plain white lines, because each has its label and its number.
- **Weather icons that move**, in `cards/sky`. Meteocons come as SVG and Lottie files,
  and a player for either would be larger than the rest of the app. The thirteen icons
  the forecast needs only shift, turn and fade, so the app has their shapes and does
  that itself. The sun turns and lightning strikes less often than in the original.
- **No capitals.** `date_line`, `disk_text` and the capitals of `age_text` in `nilam-core`
  are only there for the comparison; the cards have texts of their own.

## The settings window

It runs in a process of its own, as in the original, and is gone from memory once
it closes. Its layout, rounding included, follows WPF's to the pixel. What still
looks different:

- The icons of the widgets are like those of the other settings and in one column with
  them. The original has them in the accent colour, each on a tile.
- Descriptions of the cards end in an ellipsis where a narrow window cuts them off.
  The original cuts through the letters.
- Text in the two text boxes is set by Windows' rich edit engine and can be a pixel
  narrower or wider.
- Switches and buttons in the accent colour have no faint ring where WPF's border
  and filling meet.
- In a contrast theme all four sides of a border are equally thick.

The arrow keys go where WPF sends them, which is not always the nearest control:
its rules were worked out from the original's answers, and those are the test in
`movement.rs`.

## Installing and updating

- **The programs come ready made.** The original installer compiles the C# source on
  the user's PC, with the compiler that is part of Windows. There is none for Rust.
  What it installs is checked against a checksum instead, always, and it does not
  touch the installed copy before the new one has started once on this PC.
- **`install.ps1` and `SHA256SUMS.txt` keep their names and `-InstallDir` its
  meaning.** `nilam update` of 2.x fetches the first two from the latest release and
  runs the installer with the third, so that is how everybody gets from 2.x to here.
  It is a 32-bit program and starts a 32-bit PowerShell; the installer allows for it.
- **64-bit Windows only**, and on Arm Windows 11. The original is 32-bit and runs on
  any Windows 10. The installer says so and leaves 2.x in place.
- **Microsoft's C++ runtime is compiled in.** It is not part of Windows, and without
  it the programs would not start. `package.ps1` refuses programs that need it.
- **No signature**, as before. Files that a browser downloaded are marked by Windows;
  the installer takes the mark off what it installs, or Windows would ask at every
  sign-in.
- **PowerShell is started by its full path**, not by name.
- **Versions like 3.0.0-alpha.1 are for trying things out.** Versions are compared
  as in the original, by their numbers, so `nilam update` does not see that 3.0.0 is
  newer than 3.0.0-alpha.1.

## Painting

A card is painted whole, into one bitmap that all cards share. The exceptions
are the bars and the progress wave, which move while nothing else does. For
those only their own part is painted and handed to Windows: 0.3 ms instead of
1.5 for each of 15 frames a second.

The window title changes only when its words do, since a screen reader may read
it out each time.

## Text colours

WPF draws translucent text more solid than its colour says; Direct2D does not. The
numbers in `theme.rs` are for Direct2D, and lighter than those in `src/Markup.cs` that
look the same.

The original fits the text of the search box to whole pixels ("Display" mode). The port
draws it like all other text, so words are up to 3% narrower or wider there.

## Left out of the comparison

- Text with half a surrogate pair. Rust strings cannot hold it and the app
  cannot produce it.
- `Rank` with two names that differ only in case. `Dedupe` runs first in the app
  and removes one.
