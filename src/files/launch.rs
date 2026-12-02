//! Handing a URL or file to the system's opener (`gx`): `open` on macOS,
//! the URL protocol handler on Windows, `xdg-open` elsewhere. It's started
//! and left to run; only failing to start it is an error.

use std::io::ErrorKind;
use std::process::{Command, Stdio};

/// Opens `target` (a URL or an absolute path) the way the desktop would.
pub fn open_externally(target: &str) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        launch("open", &[], target)
    } else if cfg!(windows) {
        // Not `cmd /c start`, which would read `&` in a URL as a command
        // separator.
        launch("rundll32", &["url.dll,FileProtocolHandler"], target)
    } else {
        launch("xdg-open", &[], target)
    }
}

/// Starts `program` with `args` and `target`. An opener that isn't there
/// (`xdg-open` on a server or in a container) is named as missing, not
/// reported as the target being missing ("No such file or directory").
fn launch(program: &str, args: &[&str], target: &str) -> Result<(), String> {
    Command::new(program)
        .args(args)
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| match e.kind() {
            ErrorKind::NotFound => {
                format!("Couldn't open \"{target}\": {program} isn't installed")
            }
            _ => format!("Couldn't open \"{target}\": {e}"),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_opener_is_named() {
        let err = launch("ferra-no-such-opener", &[], "https://example.com").unwrap_err();
        assert_eq!(
            err,
            "Couldn't open \"https://example.com\": ferra-no-such-opener isn't installed"
        );
    }
}
