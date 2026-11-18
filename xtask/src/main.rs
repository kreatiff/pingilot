//! `cargo xtask <command>`: repo automation. See docs/SPEC.md "Recipes" and "Milestones".

use std::process::ExitCode;

const HELP: &str = "\
Usage: cargo xtask <command>

Commands:
  import-ferdium <ferdium-recipes-path> <id>...  Import Ferdium recipes (M2)
  check-recipes                                 Validate bundled recipes (M2)
  serve-test-pages                              Serve tests/pages on localhost (M2)
  package                                       Build the signed installer (M5)
  help                                          Show this message
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("help" | "-h" | "--help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some(cmd @ ("import-ferdium" | "check-recipes" | "serve-test-pages")) => not_yet(cmd, "M2"),
        Some(cmd @ "package") => not_yet(cmd, "M5"),
        Some(other) => {
            eprintln!("unknown command: {other}\n\n{HELP}");
            ExitCode::FAILURE
        }
    }
}

fn not_yet(cmd: &str, milestone: &str) -> ExitCode {
    eprintln!("`{cmd}` is not implemented yet. It lands in {milestone} (see docs/SPEC.md).");
    ExitCode::FAILURE
}
