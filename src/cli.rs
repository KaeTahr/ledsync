//! The command line: parse arguments, run one command, report its error.

use crate::commands;
use crate::config::DEFAULT_PATH;
use std::time::Duration;

const USAGE: &str = "ledsync — Robobloq SyncLight LED strips: screen sync, effects, colours

usage:
  ledsync start [FILE]         do what `mode` in the config says (default command)
  ledsync run [FILE]           screen sync, whatever the mode
  ledsync list                 strips and monitors
  ledsync init [FILE]          write a starter config (default ledsync.toml)
  ledsync init [FILE] --upgrade  bring an older config to the current format (keeps a .bak);
                               a current one is only checked
  ledsync fill R G B [N|all]   set strip N (from `list`) or all strips to one colour
  ledsync off                  turn all strips off
  ledsync test [FILE]          edge pattern: left red, top green, right blue, LED #1 white
  ledsync stress [FILE]        10 s rainbow at full frame rate on every strip

options:
  --secs N                     stop `start` / `run` / `test` after N seconds
  --pause-on-error             on an error, wait for Enter before closing (for shortcuts)
";

/// Command-line arguments: positionals plus the options.
struct Args {
    positional: Vec<String>,
    limit: Option<Duration>,
    upgrade: bool,
    pause_on_error: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args =
        Args { positional: Vec::new(), limit: None, upgrade: false, pause_on_error: false };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--secs" => {
                let n = it.next().and_then(|v| v.parse().ok()).ok_or("--secs needs a number")?;
                args.limit = Some(Duration::from_secs(n));
            }
            "--upgrade" => args.upgrade = true,
            "--pause-on-error" => args.pause_on_error = true,
            "--help" => args.positional.push(a),
            // A mistyped option would otherwise be taken as the settings file.
            unknown if unknown.starts_with("--") => {
                return Err(format!("unknown option '{unknown}'"));
            }
            _ => args.positional.push(a),
        }
    }
    Ok(args)
}

/// Keep a shortcut's window open long enough to read an error.
fn pause() {
    eprintln!("\nPress Enter to close this window.");
    let _ = std::io::stdin().read_line(&mut String::new());
}

/// The `ledsync` program.
pub fn main() {
    // Listen for Ctrl+C / closing the window before any strip is touched, so a stop during
    // startup still ends with the LEDs off.
    crate::shutdown::install();
    let args = parse_args().unwrap_or_else(|e| {
        eprint!("{e}\n\n{USAGE}");
        // The option we didn't recognise may be a mistyped --pause-on-error, so always
        // pause: a shortcut's window would otherwise vanish before the error is read.
        pause();
        std::process::exit(2);
    });
    let pos = &args.positional;
    let file = || pos.get(1).map_or(DEFAULT_PATH, String::as_str);
    let result = match pos.first().map_or("start", String::as_str) {
        "start" => commands::start(file(), args.limit),
        "run" => commands::run(file(), args.limit),
        "list" => commands::list(),
        "init" if args.upgrade => commands::upgrade(file()),
        "init" => commands::init(file()),
        "fill" => commands::fill(&pos[1..]),
        "off" => commands::off(),
        "test" => commands::test(file(), args.limit),
        "stress" => commands::stress(file()),
        "help" | "-h" | "--help" => {
            print!("{USAGE}");
            Ok(())
        }
        other => {
            eprint!("unknown command '{other}'\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    // Every command has turned its LEDs off by now; let a waiting close handler finish.
    crate::shutdown::finished();
    if let Err(e) = result {
        eprintln!("error: {e}");
        if args.pause_on_error {
            pause();
        }
        std::process::exit(1);
    }
}
