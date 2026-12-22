# What is ported

| C# | Rust | Checked by |
| --- | --- | --- |
| `LayoutPlanner.cs` | `nilam-core/layout.rs` | recording, tests |
| `Settings.cs`, `Json.cs` | `nilam-core/settings.rs`, `json.rs` | recording, tests |
| `Store.cs` (settings, layout) | `nilam-core/store.rs`, `atomic_file.rs` | recording, tests |
| Clock and banner text | `nilam-core/time_text.rs`, `banner_text.rs`, `nls.rs` | recording, tests |
| Weather parsing, address, age | `nilam-core/weather.rs` | recording, tests |
| `Stats.cs` | `nilam-core/stats.rs`, `nilam-app/platform/machine.rs` | recording, tests |
| Import from a release before 2.0 | `nilam-core/store.rs` | tests |
| Playback position | `nilam-core/playback.rs` | recording, tests |
| Search: names, ranking, apps, counts | `nilam-core/apps.rs`, `text.rs`, `store.rs` | recording, tests |
| `Launcher.cs`: rows, selection, a waiting Enter | `nilam-core/search.rs` | tests |
| `Launcher.cs`: the box | `nilam-app/launcher.rs` | tests, `check-search.ps1`, pixel comparison |
| `AppIndex.cs`: reading the Start menu | `nilam-app/platform/start_menu.rs` | tests, list compared with the original's |
| `ShellLaunch.cs` | `nilam-app/platform/start_menu.rs` | `check-search.ps1`, except as administrator |
| Taskbar: which windows count | `nilam-core/taskbar.rs` | recording, tests, open windows compared |
| `TaskbarStyle.cs` | `nilam-app/clear_taskbar.rs`, `platform/taskbar.rs` | `the_real_taskbar`, except loading the helper |
| Update check: versions | `nilam-core/semver.rs` | recording, tests |
| `Program.cs`, `Log.cs` | `nilam-app/main.rs`, `log.rs` | `check-app.ps1` |
| `WidgetApp.cs`, `Card.cs` | `nilam-app/app.rs`, `platform/` | `check-app.ps1` |
| `DesktopLayer.cs` | `nilam-app/desktop_layer.rs` | `check-app.ps1`, except Show Desktop |
| `Tray.cs` and menus | `nilam-app/platform/tray.rs`, `window.rs` | `check-cards.ps1` |
| `SimpleCards.cs`: Clock, System, Battery | `nilam-app/cards/` | by eye and pixel comparison |
| `DayBanner.cs` | `nilam-app/cards/day_banner.rs`, `platform/shadow.rs` | tests, pixel comparison |
| `WeatherCard.cs` | `nilam-app/cards/weather.rs`, `platform/http.rs` | tests against a local server |
| `MediaCard.cs`, `MediaMonitor.cs`, `PhotoShuffle.cs` | `nilam-app/cards/media.rs`, `photos.rs`, `platform/media.rs` | tests, by hand with a test player |
| `SimpleCards.cs`: Notes | `nilam-app/cards/notes.rs`, `platform/edit.rs` | tests, `check-cards.ps1` |
| `SettingsHost.cs`, `SettingsWindow.cs`: the window | `nilam-app/settings/mod.rs`, `page.rs`, `paint.rs` | tests, `check-settings.ps1`, pixel comparison |
| `SettingsWindow.cs`: what is chosen, and saving it | `nilam-app/settings/form.rs`, `file.rs` | tests, `check-settings.ps1` |
| What WPF does with Tab, arrow keys and scrolling | `nilam-app/settings/movement.rs` | tests with the original's answers |
| What WPF tells screen readers | `nilam-app/platform/access.rs` | tests, `check-search.ps1`, `check-settings.ps1` |
| `Brightness.cs` | `nilam-app/platform/monitors.rs`, `settings/dimmer.rs` | `displays_of_this_computer`, tests, by hand with a laptop panel and an HDMI monitor |
| `StartupEntry.cs` | `nilam-app/settings/startup.rs` | tests on a registry key of their own |
| `cli/Nilam.cs`: the command, the update check | `nilam-cli/` | tests against a local server, answers compared with the original's |
| `install.ps1` | `install/install.ps1`, `tools/package.ps1` | `check-install.ps1` |
| `uninstall.ps1`, `install.cmd` | the same files | `check-install.ps1`, the uninstaller only |
| `FolderPicker.cs` | `nilam-app/platform/shell.rs` | not checked yet |

Everything is ported. What has to change before it can ship is in
[README.md](README.md#packaging).
