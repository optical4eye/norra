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
macOS 27.3. Hardware sensor coverage across Apple Silicon generations is
still being verified.

On Apple Silicon, the [macmon library](https://github.com/vladkens/macmon)
provides per-tier and per-core active residency, GPU activity, memory pressure,
and available frequency, temperature and power readings without sudo. The
Overview CPU frequency is the highest reported tier frequency. When the
library cannot distinguish a missing counter from an idle reading, Norra shows
the field as unavailable. Hardware counters rely on macOS interfaces that can
vary across models and OS versions. See the [macmon license](macmon-LICENSE).

Overview shows the local clock, thread count and the number of processes with
at least one running thread. A ≥ prefix marks a partial count. Press `2` to
inspect all cores. If swap statistics are unavailable, Overview omits the
swap card. Chart time ranges use the sample timestamps. If updates
stop, Norra warns about stale readings and disables signalling until fresh
data arrives. It retries the main collector after five seconds and the Apple
hardware collector after 30 seconds if either disconnects.

Network All sums physical-facing Ethernet and Wi-Fi interfaces, excluding
tunnel and bridge overlays. Disk All sums physical disk counters. The separate
APFS section reports mounted volume capacity as provided by macOS, including
shared space. Volume capacity is never summed across mounts.

## Acknowledgments

Thanks to Vlad Kens and the macmon contributors for their work on Apple Silicon
monitoring and for the library Norra uses to read hardware metrics. [macmon on GitHub](https://github.com/vladkens/macmon)

## Development

GitHub Actions runs formatting checks, Clippy, tests, dependency audits and release builds
with the pinned Rust toolchain on macOS 27 runners with Apple Silicon.
For a stable tag matching Cargo.toml, the release workflow publishes the ARM64
archive with both licenses and a separate `SHA256SUMS` file to GitHub Releases.
The tap checks for updates every six hours and also supports manual updates.

The local Docker and Make setup stays in the maintainer's working copy.
