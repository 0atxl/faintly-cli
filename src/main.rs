use std::process::ExitCode;

const HELP: &str = "\
0xbin — a lightweight command-line client for 0xbin

Usage:
  0xbin put [FILE|-]
  0xbin get <SLUG|URL>
  0xbin consume <SLUG|URL>
  0xbin help

The command implementations are being built. See implementation.md for the
local delivery plan.
";

fn main() -> ExitCode {
    let mut arguments = std::env::args_os();
    let _program = arguments.next();

    match arguments.next().and_then(|value| value.into_string().ok()) {
        None => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some(command) if command == "help" || command == "--help" || command == "-h" => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some(command) if command == "version" || command == "--version" || command == "-V" => {
            println!("0xbin {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(command) => {
            eprintln!("0xbin: command `{command}` is not implemented yet");
            ExitCode::from(2)
        }
    }
}
