use ledsync::commands;
use ledsync::config::DEFAULT_PATH;

const USAGE: &str = "ledsync — screen sync for Robobloq SyncLight LED strips

usage:
  ledsync list                 strips and monitors
  ledsync init [FILE]          write a starter config (default ledsync.toml)
  ledsync fill R G B [N|all]   set strip N (from `list`) or all strips to one colour
  ledsync off                  turn all strips off
  ledsync test [FILE]          edge pattern: left red, top green, right blue, LED #1 white
  ledsync stress [FILE]        10 s rainbow at full frame rate on every strip
  ledsync run [FILE]           screen sync (default)
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = || args.get(1).map_or(DEFAULT_PATH, String::as_str);
    let result = match args.first().map_or("run", String::as_str) {
        "list" => commands::list(),
        "init" => commands::init(file()),
        "fill" => commands::fill(&args[1..]),
        "off" => commands::off(),
        "test" => commands::test(file()),
        "stress" => commands::stress(file()),
        "run" => commands::run(file()),
        "help" | "-h" | "--help" => {
            print!("{USAGE}");
            Ok(())
        }
        other => {
            eprint!("unknown command '{other}'\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
