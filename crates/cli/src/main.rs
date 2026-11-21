//! `monday-cli`: a headless dev tool that drives the core engine.

use std::error::Error;
use std::io::{self, BufRead};
use std::process::ExitCode;
use std::thread;

use monday_core::data_dir::DataDir;
use monday_core::{Command, Config, Engine};

const USAGE: &str = "\
Usage: monday-cli <command>

Commands:
  record   Start a recording, stop it on Enter (or end of input), print engine events
  help     Show this message";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["record"] => record(),
        [] | ["help" | "-h" | "--help"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn record() -> Result<(), Box<dyn Error>> {
    let root = DataDir::default_root().ok_or("no per-user data folder")?;
    let (engine, events) = Engine::start(Config::new(DataDir::new(root)))?;
    // Ends when the engine thread exits and closes the channel.
    let printer = thread::spawn(move || {
        for event in events {
            println!("event: {event:?}");
        }
    });

    engine.send(Command::StartRecording)?;
    eprintln!("Recording. Press Enter to stop.");
    io::stdin().lock().read_line(&mut String::new())?;
    engine.send(Command::StopRecording)?;

    engine.shutdown().map_err(|_| "engine thread panicked")?;
    printer.join().map_err(|_| "event printer panicked")?;
    Ok(())
}
