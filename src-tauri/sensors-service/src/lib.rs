//! The privileged half of SideDeck's sensors: a Windows service that reads CPU temperature and
//! package power through the PawnIO driver, measures frame rates with its own ETW session, and
//! only ever writes them to a pipe. It takes no input from anyone.

#![cfg(windows)]

pub mod cpu;
mod fps;
mod location;
pub mod monitor;
mod pawnio;
mod service;

use std::process::ExitCode;

/// `install`, `uninstall`, `probe-fps <seconds>` (all need an elevated prompt) or `service`
/// (used by Windows).
pub fn run(args: impl Iterator<Item = String>) -> ExitCode {
    // SAFETY: restricts later DLL loads of this process to System32.
    let _ = unsafe {
        windows::Win32::System::LibraryLoader::SetDefaultDllDirectories(
            windows::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    let args: Vec<String> = args.collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["service"] => service::dispatch(),
        ["install"] => service::install(),
        ["uninstall"] => service::uninstall(),
        ["probe-fps", seconds] => match seconds.parse() {
            Ok(seconds @ 1..=600) => service::protected_exe().and_then(|_| fps::probe(seconds)),
            _ => Err("probe-fps takes a number of seconds from 1 to 600".to_owned()),
        },
        _ => {
            Err("usage: sidedeck-sensors.exe install | uninstall | probe-fps <seconds>".to_owned())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("sidedeck-sensors: {message}");
            ExitCode::FAILURE
        }
    }
}
