# Norra

A minimal terminal system monitor for Apple Silicon.

![Norra demo](docs/overview.png)

Norra provides a clear, real-time view of your Mac's performance directly from the terminal.

## Features

- Overview and six dedicated views: CPU, Memory, GPU, Network, Disk, and Processes.
- Live hardware metrics and temperature readings.
- Interactive process search, sorting, and management.
- Customizable process columns.
- Three built-in themes: Norra, Nord, and Ember.
- Persistent settings and session-specific overrides.

## Installation

### Homebrew

```sh
brew tap optical4eye/norra
brew install optical4eye/norra/norra
```

Homebrew installation will become available after the first stable release.

### Usage

```sh
norra
```

Start with a specific view or customize the current session:

```sh
norra --view processes
norra --no-gpu
norra --theme nord
```

Run `norra --help` for all available options.

## Controls

| Key | Action |
| --- | --- |
| `1`–`7` | Switch views |
| `v` | Open view menu |
| `↑` `↓` | Navigate |
| `Page Up` / `Page Down` | Scroll |
| `/` | Search processes |
| `s` | Sort processes |
| `Enter` | Process details |
| `c` | Customize process columns |
| `k` | Send a signal to a process |
| `,` | Settings |
| `?` | Help |
| `Esc` | Back or cancel |
| `q` | Quit |

Available actions are displayed in the footer of each view.

Process termination requires confirmation. SIGTERM is selected by default; SIGKILL is also available and may result in unsaved data loss.

## Themes

Norra includes three built-in themes:

- **Norra** — the default dark theme.
- **Nord** — a cool, muted color palette.
- **Ember** — a warm color palette.

Switch themes in Settings or override the saved theme for a single session:

```sh
norra --theme norra
norra --theme nord
norra --theme ember
```

Theme changes apply immediately. The terminal's default background can be used with any theme.

## Configuration

Press `,` to open Settings.

Customize the appearance, refresh interval, temperature units, CPU core visibility, GPU visibility, and process columns without leaving the application.

Settings are saved automatically to:

```text
~/.config/norra/config.toml
```

Norra respects `XDG_CONFIG_HOME` and supports custom configuration paths:

```sh
norra --config /path/to/config.toml
```

Configuration files use owner-only permissions. Concurrent instances merge changes to independent settings, and existing configuration symlinks are preserved.

## Compatibility

- Apple Silicon
- macOS 27

Hardware sensor coverage across Apple Silicon generations is still being verified.

## Acknowledgments

Norra uses [macmon](https://github.com/vladkens/macmon) to read Apple Silicon hardware metrics.

Thanks to Vlad Kens and the macmon contributors for their work.
