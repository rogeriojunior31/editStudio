//! Fetching the model once, from a pinned revision, verified by SHA-256.

use crate::Error;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// MobileSAM exported to ONNX (MIT; weights Apache-2.0), pinned to one revision.
const BASE: &str = "https://huggingface.co/Acly/MobileSAM/resolve/0d3b403339b4674a82493d5e97964dd78089ddc8";
const FILES: [(&str, &str, u64); 2] = [
    ("mobile_sam_image_encoder.onnx", "580f5fb648ea1062c0aabc26217aed56921985f03f0cbbd852bba81d760cc749", 28_157_093),
    ("sam_mask_decoder_multi.onnx", "8976b90a87ba50a6a72217a5ff994f7d25ce16f2229fcc1ed259e1294c622ffe", 16_496_559),
];
/// Total download size.
pub const MODEL_BYTES: u64 = FILES[0].2 + FILES[1].2;

/// Where the model lives: per user, shared by every project.
pub fn model_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))?;
    Some(base.join("editStudio").join("models").join("mobilesam-0d3b403"))
}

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
