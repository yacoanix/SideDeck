//! Development-only helper so automated device tests can pair the tablet without the editor.
//! The whole module is compiled only with `debug_assertions`; release builds do not contain it.

use crate::commands::{PairingCode, issue_pairing_code};
use crate::state::AppState;

/// Environment variable that asks for a code right after startup: `usb` or `wifi`.
pub const ENV_VAR: &str = "SIDEDECK_DEV_PAIR";

/// Parses the variable value into the mode label, or `None` when it is not supported.
pub fn parse_mode(value: &str) -> Option<&'static str> {
    match value.trim().to_ascii_lowercase().as_str() {
        "usb" => Some("usb"),
        "wifi" => Some("wifi"),
        _ => None,
    }
}

/// Formats the dev log block for an issued code.
pub fn format_block(mode: &str, code: &PairingCode, fingerprint: &[u8; 32]) -> String {
    let hex: Vec<String> = fingerprint.iter().map(|b| format!("{b:02X}")).collect();
    let fingerprint = hex.join(":");
    format!(
        "[dev] pairing code ({mode}): {}-{} (expires in {}s)\n[dev] tls sha256 fingerprint: {fingerprint}",
        code.code, code.tag, code.expires_in_secs
    )
}

/// Prints an issued code and the certificate fingerprint to stdout.
pub fn announce(mode: &str, issued: &(PairingCode, [u8; 32])) {
    println!("{}", format_block(mode, &issued.0, &issued.1));
}

/// Generates and prints a code for the mode named by `SIDEDECK_DEV_PAIR`, if set.
pub fn run_from_env(state: &AppState) {
    let Ok(value) = std::env::var(ENV_VAR) else {
        return;
    };
    let Some(mode) = parse_mode(&value) else {
        eprintln!("[dev] ignoring {ENV_VAR}={value:?}: expected \"usb\" or \"wifi\"");
        return;
    };
    match issue_pairing_code(state) {
        Ok(issued) => announce(mode, &issued),
        Err(e) => eprintln!("[dev] could not issue a pairing code: {e:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_known_modes() {
        assert_eq!(parse_mode("usb"), Some("usb"));
        assert_eq!(parse_mode(" WiFi "), Some("wifi"));
        assert_eq!(parse_mode("lan"), None);
        assert_eq!(parse_mode(""), None);
    }

    #[test]
    fn block_has_prefix_code_tag_and_fingerprint() {
        let code = PairingCode {
            code: "123456".into(),
            tag: "K7QF".into(),
            expires_in_secs: 120,
            qr: None,
        };
        let block = format_block("usb", &code, &[0xAB; 32]);
        assert!(block.starts_with("[dev] pairing code (usb): 123456-K7QF"));
        assert!(block.contains("[dev] tls sha256 fingerprint: AB:AB:AB"));
    }
}
