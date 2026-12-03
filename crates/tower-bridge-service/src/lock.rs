//! One running instance per data folder: the desktop app or the CLI's
//! service, never both. Both would want the bridge (which only one program
//! can open) and would overwrite each other's settings. Short CLI commands
//! take no lock; they only look whether an instance runs.
//!
//! The lock is an OS file lock on `tower-bridge.lock`, so it goes away with
//! the process, also after a crash. The file names the holder for messages.
//! Locks work on read-only files too: a lock file created by another user
//! still guards the folder.
//!
//! The same kind of lock marks the API server. A program that wants to send
//! the access token (the CLI, the MCP stdio bridge) must be sure that it
//! reaches the server of the instance that runs in this data folder, not
//! whatever else listens on the configured port. The instance therefore
//! holds `api-server-<port>.lock` for as long as its server listens, and a
//! port counts as confirmed only while that lock is held. The port is in the
//! name because a locked file cannot be read on Windows. A mark left by a
//! crash is not locked, so it confirms nothing, and the file is private to
//! its user, so no other user can lock a mark of their own into place.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Held while the instance runs.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

/// Who holds the lock, as far as the file says (`None` where the platform
/// does not let others read a locked file, as on Windows).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub program: Option<String>,
    pub pid: Option<u32>,
}

impl std::fmt::Display for Holder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.program, self.pid) {
            (Some(program), Some(pid)) => write!(f, "{program} (process {pid})"),
            (Some(program), None) => write!(f, "{program}"),
            _ => write!(f, "TOWER Bridge"),
        }
    }
}

impl InstanceLock {
    /// Take the lock for `program`, or say who has it.
    pub fn acquire(path: &Path, program: &str) -> std::io::Result<Result<Self, Holder>> {
        // Not truncated before the lock is ours: it names the holder.
        let opened = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path);
        let (mut file, writable) = match opened {
            Ok(file) => (file, true),
            // Someone else's file: it can still be locked, only not named.
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                (File::open(path)?, false)
            }
            Err(e) => return Err(e),
        };
        // `holder()` takes the lock for an instant to probe it: try again a
        // few times before calling the folder taken.
        let mut tries = 0;
        let locked = loop {
            match file.try_lock() {
                Err(TryLockError::WouldBlock) if tries < 10 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(30));
                }
                other => break other,
            }
        };
        match locked {
            Ok(()) => {
                if writable {
                    file.set_len(0)?;
                    file.rewind()?;
                    writeln!(file, "{program} {}", std::process::id())?;
                    file.flush()?;
                }
                Ok(Ok(Self { _file: file }))
            }
            Err(TryLockError::WouldBlock) => Ok(Err(read_holder(&mut file))),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }

    /// Who runs now, without taking the lock; `None` when nobody does.
    pub fn holder(path: &Path) -> Option<Holder> {
        let mut file = File::open(path).ok()?;
        match file.try_lock() {
            // Free: released again when `file` closes.
            Ok(()) => None,
            Err(TryLockError::WouldBlock) => Some(read_holder(&mut file)),
            Err(TryLockError::Error(_)) => None,
        }
    }
}

/// Held while the API server of this instance listens on `port`.
#[derive(Debug)]
pub struct ServerMark {
    file: Option<File>,
    path: PathBuf,
}

impl ServerMark {
    /// Mark `port` as the API server of the instance running in `dir`. Call
    /// it once the server has bound the port.
    pub fn hold(dir: &Path, port: u16, program: &str) -> std::io::Result<Self> {
        let path = mark_path(dir, port);
        let mut options = OpenOptions::new();
        // Not truncated before the lock is ours: a probe may be reading it.
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&path)?;
        #[cfg(unix)]
        file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        // A probe holds a shared lock for an instant: try again a few times.
        let mut tries = 0;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if tries < 10 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(30));
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::AddrInUse,
                        format!("another process holds the mark of port {port}"),
                    ));
                }
                Err(TryLockError::Error(e)) => return Err(e),
            }
        }
        // For people looking at the folder; nothing reads it.
        file.set_len(0)?;
        file.rewind()?;
        writeln!(file, "{program} {}", std::process::id())?;
        file.flush()?;
        Ok(Self {
            file: Some(file),
            path,
        })
    }
}

impl Drop for ServerMark {
    fn drop(&mut self) {
        // Unlocked and closed before the file goes, so that a probe that
        // opened it meanwhile finds it free (and Windows can delete it).
        if let Some(file) = self.file.take() {
            let _ = file.unlock();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The port of the API server that the instance running in `dir` has marked
/// as its own now, if any (the lowest, when there are several).
pub fn confirmed_port(dir: &Path) -> Option<u16> {
    let mut ports: Vec<u16> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| mark_port(&entry.ok()?.file_name().to_string_lossy()))
        .collect();
    ports.sort_unstable();
    ports
        .into_iter()
        .find(|port| is_held(&mark_path(dir, *port)))
}

/// Remove the marks nobody holds: the leftovers of an instance that crashed.
/// The instance calls it after it has taken the instance lock.
pub fn clear_marks(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if mark_port(&entry.file_name().to_string_lossy()).is_some() && !is_held(&entry.path()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn mark_path(dir: &Path, port: u16) -> PathBuf {
    dir.join(format!("api-server-{port}.lock"))
}

/// The port a mark's file name says. Strict: only ASCII digits, no leading
/// zero (`"+80".parse::<u16>()` would pass), a port that exists.
fn mark_port(name: &str) -> Option<u16> {
    let digits = name.strip_prefix("api-server-")?.strip_suffix(".lock")?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Whether another handle holds the file's exclusive lock. A shared lock
/// (the probe of another reader) does not conflict with ours and is
/// released again when `file` closes.
fn is_held(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

fn read_holder(file: &mut File) -> Holder {
    let mut text = String::new();
    let _ = file.read_to_string(&mut text);
    let mut words = text.split_whitespace();
    Holder {
        program: words.next().map(str::to_string),
        pid: words.next().and_then(|p| p.parse().ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_instance_learns_who_runs() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("tower-bridge.lock");
        assert_eq!(InstanceLock::holder(&path), None, "no file yet");
        let first = InstanceLock::acquire(&path, "tower-bridge-cli")?;
        assert!(first.is_ok());
        let second = InstanceLock::acquire(&path, "tower-bridge")?;
        let holder = second.err();
        assert!(holder.is_some(), "locked");
        if cfg!(unix) {
            let pid = std::process::id();
            assert_eq!(
                holder,
                Some(Holder {
                    program: Some("tower-bridge-cli".into()),
                    pid: Some(pid)
                })
            );
            assert_eq!(InstanceLock::holder(&path).and_then(|h| h.pid), Some(pid));
        }
        drop(first);
        assert_eq!(InstanceLock::holder(&path), None, "released");
        assert!(InstanceLock::acquire(&path, "tower-bridge")?.is_ok());
        Ok(())
    }

    fn held(dir: &Path, name: &str) -> std::io::Result<File> {
        let file = File::create(dir.join(name))?;
        file.lock()?;
        Ok(file)
    }

    #[test]
    fn a_held_mark_confirms_its_port() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        assert_eq!(confirmed_port(dir.path()), None, "no mark yet");
        let mark = ServerMark::hold(dir.path(), 8180, "tower-bridge")?;
        assert_eq!(confirmed_port(dir.path()), Some(8180));
        assert!(dir.path().join("api-server-8180.lock").exists());
        drop(mark);
        assert_eq!(confirmed_port(dir.path()), None, "gone with the server");
        assert!(!dir.path().join("api-server-8180.lock").exists());
        Ok(())
    }

    #[test]
    fn a_stale_mark_confirms_nothing() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        // What a crashed instance leaves: the file, but nobody holds it.
        std::fs::write(dir.path().join("api-server-8180.lock"), "tower-bridge 1")?;
        assert_eq!(confirmed_port(dir.path()), None);
        // Another probe looking at the same time holds a shared lock; that
        // is no instance either.
        let probe = File::open(dir.path().join("api-server-8180.lock"))?;
        probe.lock_shared()?;
        assert_eq!(confirmed_port(dir.path()), None);
        drop(probe);
        // The probe's own lock is gone again afterwards.
        let mark = ServerMark::hold(dir.path(), 8180, "tower-bridge")?;
        assert_eq!(confirmed_port(dir.path()), Some(8180));
        drop(mark);
        Ok(())
    }

    #[test]
    fn a_port_is_marked_once() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let first = ServerMark::hold(dir.path(), 8180, "tower-bridge")?;
        assert!(ServerMark::hold(dir.path(), 8180, "other").is_err());
        assert!(
            dir.path().join("api-server-8180.lock").exists(),
            "the failed attempt leaves the first mark alone"
        );
        assert_eq!(confirmed_port(dir.path()), Some(8180));
        drop(first);
        Ok(())
    }

    #[test]
    fn only_mark_names_count() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut locks = Vec::new();
        for name in [
            "api-server-+80.lock",
            "api-server-080.lock",
            "api-server-0.lock",
            "api-server-65536.lock",
            "api-server-.lock",
            "api-server- 80.lock",
            "api-server-80.txt",
            "api-server-80.lock.bak",
            "x-api-server-80.lock",
            "tower-bridge.lock",
        ] {
            locks.push(held(dir.path(), name)?);
        }
        assert_eq!(confirmed_port(dir.path()), None);
        // Several held: the lowest port.
        locks.push(held(dir.path(), "api-server-9000.lock")?);
        locks.push(held(dir.path(), "api-server-8180.lock")?);
        assert_eq!(confirmed_port(dir.path()), Some(8180));
        assert_eq!(confirmed_port(&dir.path().join("missing")), None);
        Ok(())
    }

    #[test]
    fn clear_marks_removes_only_marks() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        for name in [
            "api-server-8180.lock",
            "api-server-9000.lock",
            "api-server-080.lock",
            "tower-bridge.lock",
            "settings.json",
        ] {
            std::fs::write(dir.path().join(name), "x")?;
        }
        // One that something still holds is not ours to remove.
        let live = held(dir.path(), "api-server-8181.lock")?;
        clear_marks(dir.path());
        let mut left: Vec<String> = std::fs::read_dir(dir.path())?
            .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect::<Result<_, _>>()?;
        left.sort();
        assert_eq!(
            left,
            [
                "api-server-080.lock",
                "api-server-8181.lock",
                "settings.json",
                "tower-bridge.lock"
            ]
        );
        drop(live);
        clear_marks(&dir.path().join("missing"));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn the_mark_is_private() -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        // A leftover with the usual permissions is tightened too.
        let path = dir.path().join("api-server-8180.lock");
        std::fs::write(&path, "x")?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
        let _mark = ServerMark::hold(dir.path(), 8180, "tower-bridge")?;
        assert_eq!(
            std::fs::metadata(&path)?.permissions().mode() & 0o777,
            0o600
        );
        let fresh = ServerMark::hold(dir.path(), 8181, "tower-bridge")?;
        let mode = std::fs::metadata(dir.path().join("api-server-8181.lock"))?
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        drop(fresh);
        Ok(())
    }
}
