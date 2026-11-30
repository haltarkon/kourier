//! The `kourier-engine` binary: [`kourier_engine::run`] with the process set-up of the app's
//! own binary (the arena cap, the trace clock, no core dumps, the redacted panic line), and the
//! history transfer at link time switched off.
//!
//! Exit status: 0 stopped (asked, idle, signal), 1 failed (also a restart that could not start
//! the new engine), 2 bad arguments, 3 another engine serves the socket (a client attaches to
//! that one). A restart (`engine.closing` with `restart`) does not exit: the process replaces
//! itself, so its PID stays.

use std::process::ExitCode;

/// A panic's one redacted line goes to stderr (the extension's output channel shows it).
fn panic_sink(line: &str) {
    eprintln!("{line}");
}

fn main() -> ExitCode {
    kourier_engine::switch_off_history_transfer();
    // First, before any thread exists (as the app's binary does); the history switch above
    // writes the environment, so it goes before even these.
    kourier_app::process::cap_malloc_arenas();
    kourier_app::trace::init();
    kourier_app::process::deny_dumps();
    // The engine's stderr goes to engine.log: std's default hook would print the panic's message
    // there (a slice error quotes the text it sliced), so the hook the app's one chains to
    // prints nothing; the redacted line is all that is written.
    std::panic::set_hook(Box::new(|_| {}));
    kourier_app::process::install_panic_hook(panic_sink);
    let opts = match kourier_engine::parse_args(std::env::args().skip(1)) {
        Ok(kourier_engine::Command::Run(o)) => o,
        Ok(kourier_engine::Command::Help) => {
            print!("{}", kourier_engine::USAGE);
            return ExitCode::SUCCESS;
        }
        Ok(kourier_engine::Command::Version) => {
            println!("kourier-engine {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("kourier-engine: {e}");
            eprint!("{}", kourier_engine::USAGE);
            return ExitCode::from(2);
        }
    };
    match kourier_engine::run(&opts) {
        Ok(_) => ExitCode::SUCCESS,
        Err(kourier_engine::RunError::AlreadyRunning) => {
            eprintln!("kourier-engine: already running");
            ExitCode::from(3)
        }
        Err(e) => {
            eprintln!("kourier-engine: {e}");
            ExitCode::from(1)
        }
    }
}
