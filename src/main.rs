use std::{
    io::{self, IsTerminal, Write},
    panic::{self, AssertUnwindSafe},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use clap::{CommandFactory, Parser, Subcommand, ValueEnum, ValueHint};
use crossterm::{
    cursor::Show,
    event::{self, DisableBracketedPaste, EnableBracketedPaste},
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use norra::{interaction::View, overview};
mod app;
mod stream;
use app::App;
use ratatui::{Terminal, backend::CrosstermBackend};
use stream::Stream;

#[derive(Parser)]
#[command(
    version,
    about,
    disable_help_subcommand = true,
    args_conflicts_with_subcommands = true
)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,

    /// Override the saved color theme for this session.
    #[arg(long, value_enum)]
    theme: Option<norra::Theme>,

    /// Hide GPU readings for this session.
    #[arg(long)]
    no_gpu: bool,

    /// Path to the TOML configuration file.
    #[arg(long, value_hint = ValueHint::FilePath)]
    config: Option<PathBuf>,

    /// Start in the named view.
    #[arg(long, value_enum, ignore_case = true)]
    view: Option<View>,
}

#[derive(Subcommand)]
enum Command {
    /// Write a shell completion script to stdout.
    Completions { shell: Shell },
}

#[derive(Clone, Copy, ValueEnum)]
enum Shell {
    Bash,
    Zsh,
    Fish,
}

fn completions(shell: Shell) -> io::Result<()> {
    let mut command = Args::command();
    let mut script = Vec::new();
    let generator = match shell {
        Shell::Bash => clap_complete::Shell::Bash,
        Shell::Zsh => clap_complete::Shell::Zsh,
        Shell::Fish => {
            // Fish's subcommand helper rejects unfinished options such as
            // "--view " and does not complete positional arguments.
            command = clap::Command::new("norra")
                .version(env!("CARGO_PKG_VERSION"))
                .args(command.get_arguments().cloned());
            clap_complete::Shell::Fish
        }
    };
    clap_complete::generate(generator, &mut command, "norra", &mut script);
    if matches!(shell, Shell::Fish) {
        writeln!(
            script,
            "complete -c norra -f -n '__fish_use_subcommand' -a completions"
        )?;
        writeln!(
            script,
            "complete -c norra -f -n '__fish_seen_subcommand_from completions' -a 'bash zsh fish'"
        )?;
    }
    io::stdout().lock().write_all(&script)
}

fn main() -> io::Result<()> {
    let args = Args::parse();
    if let Some(Command::Completions { shell }) = args.command {
        return completions(shell);
    }
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Norra requires macOS on Apple Silicon",
        ));
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("Norra requires an interactive terminal"));
    }

    terminal::enable_raw_mode()?;
    let result = panic::catch_unwind(AssertUnwindSafe(|| run(args)));
    let restore_screen = execute!(
        io::stdout(),
        DisableBracketedPaste,
        LeaveAlternateScreen,
        Show
    );
    let restore_mode = terminal::disable_raw_mode();

    match result {
        Ok(result) => result.and(restore_screen).and(restore_mode),
        Err(payload) => panic::resume_unwind(payload),
    }
}

fn local_clock() -> Option<String> {
    let seconds = libc::time_t::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs(),
    )
    .ok()?;
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    // localtime_r fills the caller-owned tm on success.
    if unsafe { libc::localtime_r(&seconds, local.as_mut_ptr()) }.is_null() {
        return None;
    }
    let time = unsafe { local.assume_init() };
    Some(format!(
        "{:02}:{:02}:{:02}",
        time.tm_hour, time.tm_min, time.tm_sec
    ))
}

fn run(args: Args) -> io::Result<()> {
    execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    terminal.hide_cursor()?;
    let mut app = App::new(args);
    let mut stream = Stream::new(Arc::clone(&app.refresh));
    while !app.quit {
        app.save_preferences();
        if let Some(latest) = stream.poll() {
            app.update(latest);
        }
        let stale = stream.unavailable(app.applied.display.refresh_ms);
        app.navigation.metrics_unavailable = stale;
        if app
            .navigation
            .processes
            .notice
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(3))
        {
            app.navigation.processes.notice = None;
        }
        app.navigation.clock = local_clock();
        let drawn = terminal
            .draw(|frame| {
                overview::render_screen(
                    frame,
                    &app.state,
                    &app.navigation,
                    app.snapshot.sampled_at.map(|_| &app.snapshot),
                );
            })?
            .area;
        let tick = Instant::now();
        loop {
            if event::poll(Duration::from_millis(100))? {
                let input = event::read()?;
                let size = terminal.size()?;
                if (size.width, size.height) == (drawn.width, drawn.height) {
                    app.input(input, drawn.width, drawn.height);
                }
                break;
            }
            if let Some(latest) = stream.poll() {
                app.update(latest);
                break;
            }
            if tick.elapsed() >= Duration::from_secs(1) {
                break;
            }
        }
    }
    app.flush_preferences()
}

#[cfg(test)]
#[test]
fn invalid_options_fail_before_terminal_initialization() {
    use clap::error::ErrorKind;
    for (args, kind) in [
        (vec!["--view", "invalid"], ErrorKind::InvalidValue),
        (vec!["--theme"], ErrorKind::InvalidValue),
        (vec!["--no-gpu", "--no-gpu"], ErrorKind::ArgumentConflict),
        (vec!["--unknown"], ErrorKind::UnknownArgument),
    ] {
        let error = Args::try_parse_from(std::iter::once("norra").chain(args))
            .err()
            .unwrap();
        assert_eq!(error.kind(), kind, "{error}");
        assert_eq!(error.exit_code(), 2);
    }
}

#[cfg(test)]
#[test]
fn view_names_accept_ui_labels_and_lowercase() {
    for (_, label, view) in norra::interaction::VIEWS {
        for name in [label, &label.to_ascii_lowercase()] {
            let args = Args::try_parse_from(["norra", "--view", name]).unwrap();
            assert_eq!(args.view, Some(view));
        }
    }
}
