//! The privileged half of SideDeck's CPU sensors: a Windows service that reads temperature and
//! package power through the PawnIO driver and only ever writes them to a pipe. It takes no
//! input from anyone.

#![cfg(windows)]

pub mod cpu;
mod location;
pub mod monitor;
mod pawnio;
mod service;

use std::process::ExitCode;

/// `install`, `uninstall` (both need an elevated prompt) or `service` (used by Windows).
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
        _ => Err("usage: sidedeck-sensors.exe install | uninstall".to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("sidedeck-sensors: {message}");
            ExitCode::FAILURE
        }
    }
}
