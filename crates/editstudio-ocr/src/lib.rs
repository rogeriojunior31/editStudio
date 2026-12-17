//! The text inside a marked area of a screenshot, read with the system's own
//! OCR (Windows.Media.Ocr: offline, in the languages the user has installed).
//! Elsewhere, and when no OCR language is installed, nothing is read.

use image::RgbaImage;

/// Longest text kept for one area; a note points at a label or a paragraph,
/// not at a whole page.
const MAX_CHARS: usize = 600;

/// Reads text in images. Create it once and reuse it: starting the engine
/// is the slow part.
pub struct Reader {
    #[cfg(windows)]
    engine: windows::Media::Ocr::OcrEngine,
}

impl Reader {
    /// The system's OCR in the user's languages, if it has one.
    pub fn new() -> Option<Reader> {
        #[cfg(windows)]
        {
            let engine = windows::Media::Ocr::OcrEngine::TryCreateFromUserProfileLanguages().ok()?;
            Some(Reader { engine })
        }
        #[cfg(not(windows))]
        None
    }

    /// The lines of text in `image`, top to bottom, or None when there is none.
    pub fn read(&self, image: &RgbaImage) -> Option<String> {
        if image.width() < 8 || image.height() < 8 {
            return None;
        }
        // UI text is small for OCR: small areas read better at 2x (large ones
        // already have enough pixels per letter, and 2x would only be slow).
        let scale = match image.width().max(image.height()) {
            0..=800 => 2,
            _ => 1,
        };
        let image = image::imageops::resize(image, image.width() * scale, image.height() * scale, image::imageops::FilterType::CatmullRom);
        let text = self.lines(&image)?.join("\n");
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        Some(match text.char_indices().nth(MAX_CHARS) {
            Some((at, _)) => format!("{}…", &text[..at]),
            None => text.to_owned(),
        })
    }

    #[cfg(windows)]
    fn lines(&self, image: &RgbaImage) -> Option<Vec<String>> {
        use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
        use windows::Media::Ocr::OcrEngine;
        use windows::Storage::Streams::DataWriter;
        let max = OcrEngine::MaxImageDimension().ok()?;
        if image.width() > max || image.height() > max {
            return None;
        }
        let mut bgra = image.as_raw().clone();
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        let writer = DataWriter::new().ok()?;
        writer.WriteBytes(&bgra).ok()?;
        let buffer = writer.DetachBuffer().ok()?;
        let bitmap =
            SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, image.width() as i32, image.height() as i32).ok()?;
        let result = self.engine.RecognizeAsync(&bitmap).ok()?.join().ok()?;
        let lines = result.Lines().ok()?;
        Some(lines.into_iter().filter_map(|l| l.Text().ok()).map(|t| t.to_string()).collect())
    }

    #[cfg(not(windows))]
    fn lines(&self, _image: &RgbaImage) -> Option<Vec<String>> {
        None
    }
}
