# Norra

Norra is a terminal system monitor for Apple Silicon macOS. Its Overview and
six dedicated views show live CPU, memory, GPU, network, disk, and process
metrics.

![Norra Overview on macOS 27 with GPU and usernames hidden](docs/overview.png)

### Homebrew

The [Homebrew tap](https://github.com/optical4eye/homebrew-norra) installs
the prebuilt Apple Silicon binary on macOS 27. Installation becomes available
after the first stable release and formula update.

```sh
brew tap optical4eye/norra
brew install optical4eye/norra/norra
```

## Controls

Use `v` to open Views or `1`–`7` to switch directly between Overview, CPU,
Memory, GPU, Network, Disk and Processes. Arrows select processes or devices,
Page Up/Down scroll, `?` opens Help, Esc returns or closes a menu, and `q` quits.
The footer shows actions for the active screen.
Use `/` to search by command, PID, or user, `s` to sort, and Enter to open
process details. In Overview and Processes, `k` opens signal confirmation
with SIGTERM selected. Down selects SIGKILL, which can discard unsaved work.
Press Enter to send the signal or Esc to cancel. In terminals with bracketed
paste support, Norra accepts pasted text only in search.
In Processes, `c` changes the visible columns.
Norra follows the selected process across updates by PID and
start time once you navigate the table or apply a sort. Usernames fall back to
numeric IDs when account lookup fails.

Press `,` to open Settings. Use the up and down arrows to select a setting and
the left and right arrows or Enter to change it. Background, refresh interval,
temperature units and visibility, CPU cores, and GPU visibility take effect
immediately. Norra saves these settings, sort order, and visible columns
to `~/.config/norra/config.toml`, respecting `XDG_CONFIG_HOME` and
`--config PATH`. Reset to defaults requires confirmation.

Use `--no-gpu` to hide GPU readings for the session. Use `--view processes` to open a view at startup,
or run `--help` for the CLI options.

The config file is written with owner-only permissions. Existing positional
column lists are read automatically. Changing process preferences saves named
columns under `[processes.columns]`. PID and command are always visible.

When several instances are open, Norra merges changes to different settings.
For the same setting, the last save wins. A sibling file named `config.toml.lock`
coordinates writes. If the config is a symlink, Norra updates its target and
keeps the link intact. The target must exist.

## Themes

Norra is the default dark theme. Open Settings with `,`, select Theme and use
Left or Right to switch between Norra, Nord and Ember. Changes apply immediately
and are saved as `theme` in the `[display]` section of `config.toml`. Background
can still use the terminal default. Reset to defaults restores Norra.

Use a theme for one session without changing your saved choice.

```sh
norra --theme norra
norra --theme nord
norra --theme ember
```

## Compatibility and metrics

Norra targets macOS 27 on Apple Silicon. The preview has been exercised on
macOS 27 Hardware sensor coverage across Apple Silicon generations is
still being verified.

## Acknowledgments

Thanks to Vlad Kens and the macmon contributors for their work on Apple Silicon
monitoring and for the library Norra uses to read hardware metrics. [macmon on GitHub](https://github.com/vladkens/macmon)
