mod cli;
mod filter;
mod ops;

use std::process::ExitCode;

fn main() -> ExitCode {
    match cli::parse(std::env::args_os().skip(1)) {
        Ok(cli::Invocation::Help) => {
            print!("{}", cli::help());
            ExitCode::SUCCESS
        }
        Ok(cli::Invocation::Version) => {
            println!("frm {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(cli::Invocation::Completions(shell)) => {
            print!("{}", cli::completions(shell));
            ExitCode::SUCCESS
        }
        Ok(cli::Invocation::Run(options)) => ops::run(&options),
        Err(message) => {
            eprintln!("frm: {message}");
            eprintln!("Try 'frm --help' for more information.");
            ExitCode::FAILURE
        }
    }
}
