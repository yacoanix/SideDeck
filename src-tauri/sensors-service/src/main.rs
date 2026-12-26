//! `sidedeck-sensors.exe`: see `docs/architecture.md`.

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    {
        sidedeck_sensors::run(std::env::args().skip(1))
    }
    #[cfg(not(windows))]
    {
        std::process::ExitCode::FAILURE
    }
}
