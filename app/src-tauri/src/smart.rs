//! Smart select in the window: the model is fetched and loaded in the
//! background, pages are prepared as they are shown, and hovering asks for the
//! objects under the pointer. Until it is ready, detected regions still work.

use editstudio_core::{Point, Rect};
use editstudio_segment::{ensure_model, model_dir, Objects, PageIndex, Segmenter, MODEL_BYTES};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
enum Status {
    Starting,
    Downloading(u64),
    Ready,
    Unavailable(String),
}

/// A page ready for smart select, with the look it was prepared for.
type Prepared = (u64, Arc<Mutex<PageIndex>>);

#[derive(Default)]
pub struct Smart {
    status: Mutex<Option<Status>>,
    segmenter: Mutex<Option<Segmenter>>,
    /// Prepared pages by id, with the look they were prepared for.
    pages: Mutex<HashMap<String, Prepared>>,
}

impl Smart {
    fn set(&self, status: Status) {
        *self.status.lock().unwrap() = Some(status);
    }

    pub fn status(&self) -> Value {
        match self.status.lock().unwrap().clone() {
            None | Some(Status::Starting) => json!({ "state": "starting" }),
            Some(Status::Downloading(done)) => json!({ "state": "downloading", "done": done, "total": MODEL_BYTES }),
            Some(Status::Ready) => json!({ "state": "ready" }),
            Some(Status::Unavailable(reason)) => json!({ "state": "unavailable", "reason": reason }),
        }
    }

    /// Fetches (first run only) and loads the model, once per app run.
    pub fn start(self: &Arc<Self>) {
        {
            let mut status = self.status.lock().unwrap();
            if status.is_some() {
                return;
            }
            *status = Some(Status::Starting);
        }
        let smart = self.clone();
        std::thread::spawn(move || {
            let result = (|| {
                let dir = model_dir().ok_or_else(|| "no folder for app data".to_string())?;
                let mut last = 0u64;
                ensure_model(&dir, &mut |done| {
                    // Report every ~512 KB, not every chunk.
                    if done - last > 1 << 19 || done == MODEL_BYTES {
                        last = done;
                        smart.set(Status::Downloading(done));
                    }
                })
                .map_err(|e| e.to_string())?;
                Segmenter::load(&dir).map_err(|e| e.to_string())
            })();
            match result {
                Ok(segmenter) => {
                    *smart.segmenter.lock().unwrap() = Some(segmenter);
                    smart.set(Status::Ready);
                }
                Err(reason) => smart.set(Status::Unavailable(reason)),
            }
        });
    }

    fn prepared(&self, page: &str, look: u64) -> Option<Arc<Mutex<PageIndex>>> {
        self.pages.lock().unwrap().get(page).filter(|(l, _)| *l == look).map(|(_, e)| e.clone())
    }

    /// Prepares a page for hovering; cheap when already prepared.
    pub fn prepare(&self, page: &str, look: u64, image: impl FnOnce() -> Option<Arc<image::RgbaImage>>) {
        if self.prepared(page, look).is_some() {
            return;
        }
        let mut guard = self.segmenter.lock().unwrap();
        let Some(segmenter) = guard.as_mut() else { return };
        if self.prepared(page, look).is_some() {
            return;
        }
        let Some(image) = image() else { return };
        if let Ok(index) = PageIndex::new(segmenter, image) {
            self.pages.lock().unwrap().insert(page.to_owned(), (look, Arc::new(Mutex::new(index))));
        }
    }

    /// Objects under `at` on a prepared page; `None` while not ready.
    pub fn objects_at(&self, page: &str, look: u64, at: Point) -> Option<Objects> {
        let index = self.prepared(page, look)?;
        let mut guard = self.segmenter.lock().unwrap();
        let mut index = index.lock().unwrap();
        index.objects_at(guard.as_mut()?, at).ok()
    }

    /// The object a loose box was drawn around; `None` while not ready or when
    /// the model sees nothing in it.
    pub fn object_in(&self, page: &str, look: u64, rect: Rect) -> Option<Rect> {
        let index = self.prepared(page, look)?;
        let mut guard = self.segmenter.lock().unwrap();
        let mut index = index.lock().unwrap();
        index.object_in(guard.as_mut()?, rect).ok().flatten()
    }
}
