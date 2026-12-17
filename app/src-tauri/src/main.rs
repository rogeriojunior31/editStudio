// No console window behind the review UI on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    editstudio_app::run();
}
