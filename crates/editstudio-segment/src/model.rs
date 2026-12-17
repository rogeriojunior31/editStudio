//! Fetching the model once, from a pinned revision, verified by SHA-256.

use crate::Error;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use editstudio_core::smart_model::{BASE_URL as BASE, FILES};
pub use editstudio_core::smart_model::{model_dir, MODEL_BYTES};

pub(crate) fn paths(dir: &Path) -> (PathBuf, PathBuf) {
    (dir.join(FILES[0].0), dir.join(FILES[1].0))
}

/// Bytes fetched so far out of [`MODEL_BYTES`].
pub type Progress<'a> = &'a mut dyn FnMut(u64);

fn sha256(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

/// Makes sure the model is in `dir`, downloading what is missing or damaged.
pub fn ensure_model(dir: &Path, progress: Progress) -> Result<(), Error> {
    let io = |e: std::io::Error| Error(format!("model folder {}: {e}", dir.display()));
    std::fs::create_dir_all(dir).map_err(io)?;
    let mut done = 0u64;
    for (name, expected, size) in FILES {
        let dest = dir.join(name);
        if dest.metadata().is_ok_and(|m| m.len() == size) && sha256(&dest).map_err(io)? == expected {
            done += size;
            progress(done);
            continue;
        }
        let part = dir.join(format!("{name}.part"));
        let response = ureq::get(&format!("{BASE}/{name}"))
            .call()
            .map_err(|e| Error(format!("could not download the smart select model: {e}")))?;
        let mut body = response.into_body().into_reader();
        let mut file = std::fs::File::create(&part).map_err(io)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = body.read(&mut buf).map_err(|e| Error(format!("download interrupted: {e}")))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(io)?;
            hash.update(&buf[..n]);
            done += n as u64;
            progress(done);
        }
        drop(file);
        if format!("{:x}", hash.finalize()) != expected {
            let _ = std::fs::remove_file(&part);
            return Err(Error(format!("downloaded {name} does not match its checksum")));
        }
        std::fs::rename(&part, &dest).map_err(io)?;
    }
    Ok(())
}
