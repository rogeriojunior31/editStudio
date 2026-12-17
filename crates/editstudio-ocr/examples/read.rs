//! cargo run -p editstudio-ocr --example read -- image.png [x,y,w,h]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut image = image::open(&args[1]).unwrap().to_rgba8();
    if let Some(r) = args.get(2) {
        let v: Vec<u32> = r.split(',').map(|n| n.parse().unwrap()).collect();
        image = image::imageops::crop_imm(&image, v[0], v[1], v[2], v[3]).to_image();
    }
    let t = std::time::Instant::now();
    let reader = editstudio_ocr::Reader::new().expect("no OCR");
    println!("{:?} in {:?}", reader.read(&image), t.elapsed());
}
