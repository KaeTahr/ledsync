use ledsync::commands;
use ledsync::config::DEFAULT_PATH;
use std::time::Duration;

const USAGE: &str = "ledsync — screen sync for Robobloq SyncLight LED strips

usage:
  ledsync list                 strips and monitors
  ledsync init [FILE]          write a starter config (default ledsync.toml)
  ledsync init [FILE] --upgrade  rewrite an existing config in the current format
  ledsync fill R G B [N|all]   set strip N (from `list`) or all strips to one colour
  ledsync off                  turn all strips off
  ledsync test [FILE]          edge pattern: left red, top green, right blue, LED #1 white
  ledsync stress [FILE]        10 s rainbow at full frame rate on every strip
  ledsync run [FILE]           screen sync (default)

options:
  --secs N                     stop `test` / `run` after N seconds (default: Ctrl+C)
";

/// Command-line arguments: positionals plus the options.
struct Args {
    positional: Vec<String>,
    limit: Option<Duration>,
    upgrade: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args { positional: Vec::new(), limit: None, upgrade: false };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--secs" => {
                let n = it.next().and_then(|v| v.parse().ok()).ok_or("--secs needs a number")?;
                args.limit = Some(Duration::from_secs(n));
            }
            "--upgrade" => args.upgrade = true,
            _ => args.positional.push(a),
        }
    }
    Ok(args)
}

fn main() {
    let args = parse_args().unwrap_or_else(|e| {
        eprint!("{e}\n\n{USAGE}");
        std::process::exit(2);
    });
    let pos = &args.positional;
    let file = || pos.get(1).map_or(DEFAULT_PATH, String::as_str);
    let result = match pos.first().map_or("run", String::as_str) {
        "list" => commands::list(),
        "init" if args.upgrade => commands::upgrade(file()),
        "init" => commands::init(file()),
        "fill" => commands::fill(&pos[1..]),
        "off" => commands::off(),
        "test" => commands::test(file(), args.limit),
        "stress" => commands::stress(file()),
        "run" => commands::run(file(), args.limit),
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
    ledsync::shutdown::finished();
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
