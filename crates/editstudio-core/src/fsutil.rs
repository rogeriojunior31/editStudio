//! File operations shared by processes that work on one project at the same
//! time (the agent's CLI and the review UI).

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Lock file in the project folder. It stays on disk; the OS lock on it is what
/// matters, and the OS releases it when its process ends.
pub const LOCK_FILE: &str = ".editstudio.lock";

/// How long to wait for another process to finish writing the project.
const LOCK_TIMEOUT: Duration = Duration::from_secs(30);

/// Exclusive access to a project while it is read-checked and written.
/// Not reentrant: take it once per operation.
pub struct ProjectLock {
    _file: File,
}

impl ProjectLock {
    pub fn acquire(dir: &Path) -> io::Result<ProjectLock> {
        std::fs::create_dir_all(dir)?;
        let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(LOCK_FILE))?;
        let deadline = Instant::now() + LOCK_TIMEOUT;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(ProjectLock { _file: file }),
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "another process kept the project locked"))
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e),
            }
        }
    }
}

/// Unique temporary name next to `dest`, so concurrent writers never share one.
fn temp_path(dest: &Path) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dest.with_file_name(format!(".{name}.{}-{n}.tmp", std::process::id()))
}

/// Writes `bytes` to `dest` so readers see the old or the new file, never half.
///
/// On Windows the final rename fails while another program has `dest` open
/// without delete sharing (a UI or antivirus reading it); that is retried.
pub fn write_atomic(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = temp_path(dest);
    std::fs::write(&tmp, bytes)?;
    let mut delay = Duration::from_millis(10);
    for attempt in 0.. {
        match std::fs::rename(&tmp, dest) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && attempt < 12 => {
                std::thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_millis(250));
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        }
    }
    unreachable!()
}
