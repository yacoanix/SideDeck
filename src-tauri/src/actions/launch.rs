//! Validation of `launch` actions and Windows command-line argument quoting.

const MAX_TARGET: usize = 1024;
const MAX_ARGS: usize = 32;
const MAX_ARG: usize = 1024;

/// URL scheme of a target (`https` in `https://x`), ignoring drive letters such as `C:\`.
fn scheme(target: &str) -> Option<&str> {
    let (scheme, _) = target.split_once(':')?;
    let valid = scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some(scheme)
}

fn clean(text: &str) -> bool {
    !text.contains(['\0', '\r', '\n'])
}

/// A launch target is a path/program or an `http(s)` URL; any other scheme is refused.
pub fn valid_launch(target: &str, args: &[String], cwd: Option<&str>) -> bool {
    if target.trim().is_empty() || target.len() > MAX_TARGET || !clean(target) {
        return false;
    }
    if args.len() > MAX_ARGS || args.iter().any(|a| a.len() > MAX_ARG || !clean(a)) {
        return false;
    }
    if cwd.is_some_and(|c| c.is_empty() || c.len() > MAX_TARGET || !clean(c)) {
        return false;
    }
    match scheme(target) {
        None => true,
        Some(s) if s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https") => {
            let rest = target[s.len()..].strip_prefix("://").unwrap_or("");
            // URLs take no arguments and must have a host.
            !rest.is_empty() && !rest.starts_with(['/', '?', '#']) && args.is_empty()
        }
        Some(_) => false,
    }
}

/// Quotes one argument following the `CommandLineToArgvW` rules.
fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

/// Joins arguments into the `lpParameters` string of `ShellExecuteExW`.
pub fn join_args(args: &[String]) -> String {
    args.iter()
        .map(|a| quote_arg(a))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(target: &str) -> bool {
        valid_launch(target, &[], None)
    }

    #[test]
    fn accepts_programs_paths_and_http_urls() {
        assert!(ok("notepad.exe"));
        assert!(ok(r"C:\Program Files\App\app.exe"));
        assert!(ok(r"D:\"));
        assert!(ok(r"\\server\share\file.txt"));
        assert!(ok("https://github.com/yacoanix/SideDeck"));
        assert!(ok("HTTP://localhost:8080/x"));
    }

    #[test]
    fn rejects_other_schemes_and_malformed_targets() {
        for bad in [
            "",
            "  ",
            "file:///C:/x.exe",
            "javascript:alert(1)",
            "ms-settings:network",
            "mailto:a@b.c",
            "ftp://host/x",
            "https://",
            "https:///path",
            "https:example.com",
            "a\0b",
            "a\nb",
        ] {
            assert!(!ok(bad), "{bad:?}");
        }
        assert!(!ok(&"x".repeat(2000)));
    }

    #[test]
    fn args_and_cwd_limits() {
        let args = vec!["--flag".to_owned(), "two words".to_owned()];
        assert!(valid_launch("app.exe", &args, Some(r"C:\work")));
        assert!(!valid_launch("https://x.org/", &args, None));
        assert!(!valid_launch("app.exe", &["a\0".to_owned()], None));
        assert!(!valid_launch("app.exe", &vec!["a".to_owned(); 33], None));
        assert!(!valid_launch("app.exe", &[], Some("")));
    }

    #[test]
    fn quotes_arguments_like_the_windows_parser() {
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg("two words"), "\"two words\"");
        assert_eq!(quote_arg(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quote_arg(r"C:\dir with space\"), r#""C:\dir with space\\""#);
        assert_eq!(join_args(&["a".to_owned(), "b c".to_owned()]), "a \"b c\"");
    }
}
