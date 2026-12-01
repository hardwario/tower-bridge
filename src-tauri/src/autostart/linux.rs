//! The desktop entry of Open at login on Linux. The plugin (auto-launch
//! 0.6.0) writes `Exec=` with the program's path as it is, and a path with a
//! space then runs as a broken command at login (an AppImage in
//! `~/My Apps`). The app therefore rewrites that one line after the plugin has
//! written the file, quoted as the Desktop Entry Specification asks:
//!
//! - an argument that holds a reserved character (space, tab, newline, the
//!   quotes, `\`, `<`, `>`, `~`, `|`, `&`, `;`, `$`, `*`, `?`, `#`, the
//!   parentheses and the backtick) goes in double quotes, with a backslash
//!   before each `"`, backtick, `$` and `\` inside;
//! - `%` is a field code, so a literal one is written `%%`;
//! - the value is a string of the key file format as well, which reads `\\`
//!   as one backslash: every backslash of the above is doubled again.

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};
use tracing::warn;

/// Characters that make an `Exec` argument need quotes.
const RESERVED: &[char] = &[
    ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(', ')',
    '`',
];

/// One argument of an `Exec` command, quoted if it needs it (before the
/// key file's own escaping).
fn exec_arg(arg: &str) -> String {
    // A field code starts with `%`; `%%` is the percent sign itself, quoted
    // or not.
    let arg = arg.replace('%', "%%");
    if !arg.contains(RESERVED) {
        return arg;
    }
    let mut quoted = String::from('"');
    for c in arg.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

/// The `Exec=` line that starts `program` with `args`, as it is written to
/// the file.
pub(super) fn exec_line(program: &str, args: &[&str]) -> String {
    let command: Vec<String> = std::iter::once(program)
        .chain(args.iter().copied())
        .map(exec_arg)
        .collect();
    let mut line = String::from("Exec=");
    for c in command.join(" ").chars() {
        match c {
            '\\' => line.push_str("\\\\"),
            '\n' => line.push_str("\\n"),
            '\t' => line.push_str("\\t"),
            '\r' => line.push_str("\\r"),
            c => line.push(c),
        }
    }
    line
}

/// `entry` with its `Exec=` line replaced by `line`, and nothing else
/// changed (not even a missing final newline); `None` when there is no such
/// line, which is not an entry of ours.
fn with_exec(entry: &str, line: &str) -> Option<String> {
    let mut found = false;
    let lines: Vec<&str> = entry
        .split('\n')
        .map(|l| {
            if l.starts_with("Exec=") {
                found = true;
                line
            } else {
                l
            }
        })
        .collect();
    found.then(|| lines.join("\n"))
}

/// Where the plugin writes the entry (auto-launch 0.6.0), named by the app.
fn entry_path(home: &Path, app_name: &str) -> PathBuf {
    home.join(".config")
        .join("autostart")
        .join(format!("{app_name}.desktop"))
}

/// Quote the `Exec=` line the plugin has just written for `program`. Whatever
/// goes wrong is logged and leaves the plugin's line, as before.
pub(super) fn quote_exec(app: &AppHandle, program: &Path) {
    let Some(program) = program.to_str() else {
        warn!("open at login: the program's path is not text, keeping the plugin's Exec line");
        return;
    };
    let Ok(home) = app.path().home_dir() else {
        warn!("open at login: no home folder, keeping the plugin's Exec line");
        return;
    };
    let file = entry_path(&home, &app.package_info().name);
    let entry = match std::fs::read_to_string(&file) {
        Ok(entry) => entry,
        Err(e) => {
            warn!("open at login: cannot read {}: {e}", file.display());
            return;
        }
    };
    let Some(fixed) = with_exec(&entry, &exec_line(program, &[super::ARG])) else {
        warn!(
            "open at login: no Exec line in {}, keeping the plugin's entry",
            file.display()
        );
        return;
    };
    if fixed != entry
        && let Err(e) = std::fs::write(&file, fixed)
    {
        warn!("open at login: cannot write {}: {e}", file.display());
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn exec_lines_follow_the_desktop_entry_specification() {
        // Quoted for the Exec key (a double quote, a backtick, `$` and a
        // backslash get a backslash), then the backslashes doubled for the
        // key file, which reads `\\` as one. Expected lines are raw.
        for (program, line) in [
            (
                r"/home/u/Apps/tower-bridge.AppImage",
                r"Exec=/home/u/Apps/tower-bridge.AppImage --autostart",
            ),
            (
                r"/home/u/My Apps/tower-bridge.AppImage",
                r#"Exec="/home/u/My Apps/tower-bridge.AppImage" --autostart"#,
            ),
            (
                r#"/home/u/a"b/tower-bridge.AppImage"#,
                r#"Exec="/home/u/a\\"b/tower-bridge.AppImage" --autostart"#,
            ),
            (
                r"/home/u/a$b/tower-bridge.AppImage",
                r#"Exec="/home/u/a\\$b/tower-bridge.AppImage" --autostart"#,
            ),
            (
                r"/home/u/a\b/tower-bridge.AppImage",
                r#"Exec="/home/u/a\\\\b/tower-bridge.AppImage" --autostart"#,
            ),
            (
                r"/home/u/100%/tower-bridge.AppImage",
                r"Exec=/home/u/100%%/tower-bridge.AppImage --autostart",
            ),
            (
                r"/home/u/it's/tower-bridge.AppImage",
                r#"Exec="/home/u/it's/tower-bridge.AppImage" --autostart"#,
            ),
        ] {
            assert_eq!(exec_line(program, &["--autostart"]), line, "{program}");
        }
    }

    /// What the plugin writes (auto-launch 0.6.0), with a path as it is.
    fn plugin_entry(program: &str) -> String {
        format!(
            "[Desktop Entry]\nType=Application\nVersion=1.0\nName=TOWER Bridge\nComment=TOWER Bridge startup script\nExec={program} --autostart\nStartupNotify=false\nTerminal=false"
        )
    }

    #[test]
    fn only_the_exec_line_of_the_plugins_entry_changes() {
        let entry = plugin_entry("/home/u/My Apps/tower-bridge.AppImage");
        let line = exec_line("/home/u/My Apps/tower-bridge.AppImage", &["--autostart"]);
        let fixed = with_exec(&entry, &line);
        assert_eq!(
            fixed.as_deref(),
            Some(
                "[Desktop Entry]\nType=Application\nVersion=1.0\nName=TOWER Bridge\nComment=TOWER Bridge startup script\nExec=\"/home/u/My Apps/tower-bridge.AppImage\" --autostart\nStartupNotify=false\nTerminal=false"
            ),
            "nothing else, not even the missing final newline"
        );
        // Used on its own result, it changes nothing.
        assert_eq!(fixed.as_deref().and_then(|e| with_exec(e, &line)), fixed);
        // An entry without an Exec line is none of ours.
        assert_eq!(with_exec("[Desktop Entry]\nName=x\n", &line), None);
        // A key that only starts like it is not the line.
        assert_eq!(with_exec("[Desktop Entry]\nExecutable=x\n", &line), None);
    }

    #[test]
    fn the_entry_is_where_the_plugin_writes_it() {
        // auto-launch 0.6.0: `<home>/.config/autostart/<app name>.desktop`;
        // the app name is the product name.
        assert_eq!(
            entry_path(Path::new("/home/u"), "TOWER Bridge"),
            Path::new("/home/u/.config/autostart/TOWER Bridge.desktop")
        );
    }

    /// What GLib, which starts the entry at login, reads from the quoted
    /// line: needs `desktop-file-validate` and `gio` (and no session).
    /// `cargo test -p tower-bridge -- --ignored glib_reads`
    ///
    /// Not among the folders: a `%` in the path. The line is right for it
    /// (`%%`, as the specification says), but GLib 2.80 looks the program up
    /// before it expands `%%`, finds nothing and refuses the whole entry
    /// ("Unable to load application information"), however it is quoted.
    #[test]
    #[ignore = "needs desktop-file-validate and gio"]
    fn glib_reads_the_quoted_exec_back() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;
        let root = tempfile::tempdir()?;
        for folder in [
            "plain",
            "My Apps",
            "quo\"te",
            "dol$lar",
            "back\\slash",
            "it's",
        ] {
            let dir = root.path().join(folder);
            std::fs::create_dir(&dir)?;
            let script = dir.join("record.sh");
            std::fs::write(
                &script,
                "#!/bin/sh\nprintf '%s\\n' \"$0\" \"$@\" > \"$(dirname \"$0\")/args.txt\"\n",
            )?;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
            let program = script.to_str().ok_or("path")?;
            let entry = with_exec(
                &plugin_entry(program),
                &exec_line(program, &["--autostart"]),
            )
            .ok_or("no Exec line")?;
            let desktop = root.path().join(format!("entry-{}.desktop", folder.len()));
            std::fs::write(&desktop, format!("{entry}\n"))?;

            let validated = Command::new("desktop-file-validate")
                .arg(&desktop)
                .output()?;
            assert!(
                validated.status.success(),
                "{folder}: {}",
                String::from_utf8_lossy(&validated.stderr)
            );
            let launched = Command::new("gio").arg("launch").arg(&desktop).output()?;
            assert!(
                launched.status.success(),
                "{folder}: {}",
                String::from_utf8_lossy(&launched.stderr)
            );
            // The script runs on its own, a moment after `gio` returns.
            let record = dir.join("args.txt");
            for _ in 0..50 {
                if record.exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            let text = std::fs::read_to_string(&record)?;
            assert_eq!(text, format!("{program}\n--autostart\n"), "{folder}");
        }
        Ok(())
    }
}
