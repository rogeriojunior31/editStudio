//! Where the smart select model lives and what it consists of. The review app
//! downloads it (crate `editstudio-segment`); `editstudio doctor` reports it.

use std::path::PathBuf;

/// MobileSAM exported to ONNX (MIT; weights Apache-2.0), pinned to one revision.
pub const BASE_URL: &str = "https://huggingface.co/Acly/MobileSAM/resolve/0d3b403339b4674a82493d5e97964dd78089ddc8";

/// Name, SHA-256 and size of each file: the encoder, then the decoder.
pub const FILES: [(&str, &str, u64); 2] = [
    ("mobile_sam_image_encoder.onnx", "580f5fb648ea1062c0aabc26217aed56921985f03f0cbbd852bba81d760cc749", 28_157_093),
    ("sam_mask_decoder_multi.onnx", "8976b90a87ba50a6a72217a5ff994f7d25ce16f2229fcc1ed259e1294c622ffe", 16_496_559),
];

/// Total download size.
pub const MODEL_BYTES: u64 = FILES[0].2 + FILES[1].2;

/// Per user, shared by every project.
pub fn model_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))?;
    Some(base.join("editStudio").join("models").join("mobilesam-0d3b403"))
}

/// Whether every file is present with its expected size (hashes are checked on load).
pub fn model_present() -> bool {
    model_dir().is_some_and(|dir| FILES.iter().all(|(name, _, size)| dir.join(name).metadata().is_ok_and(|m| m.len() == *size)))
}
