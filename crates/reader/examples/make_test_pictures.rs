//! Writes the pictures of `test/images`: `cargo run -p image_metadata_reader --example make_test_pictures test/images`

#[path = "../tests/pictures/mod.rs"]
mod pictures;

use pictures::*;

fn main() -> std::io::Result<()> {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder to write to"));
    let photo = jpeg(4032, 3024, &[exif_segment(&tiff(camera())), xmp_segment(&words())]);
    let edited = credentials(&["digitalCapture", "compositeWithTrainedAlgorithmicMedia"]);
    let mut scan = camera();
    scan.splice(0..0, [(0x0100, Value::Short(2480)), (0x0101, Value::Short(3508))]);
    let files = [
        ("photo.jpg", photo.clone()),
        ("cut-off.jpg", photo[..300].to_vec()),
        ("edited.jpg", jpeg(1600, 900, &credential_segments(&edited, 100))),
        ("generated.png", png(1024, 1024, &[png_xmp(&iptc_mark("trainedAlgorithmicMedia"))])),
        ("stable-diffusion.png", png(1024, 1024, &[png_text("parameters", SETTINGS)])),
        ("comfyui.png", png(768, 512, &[png_text("prompt", STEPS)])),
        ("banner.webp", webp(1200, 628, &[(b"EXIF", tiff(camera())), (b"XMP ", words())])),
        ("phone.heic", heif(b"heic", 5712, 4284, Some(&tiff(camera())), None, &[])),
        ("web.avif", heif(b"avif", 1920, 1080, None, Some(&iptc_mark("compositeSynthetic")), &[])),
        ("scan.tiff", tiff(scan)),
        ("loop.gif", gif(320, 240)),
        ("not-a-picture.txt", b"Only words.\n".to_vec()),
        ("empty.jpg", Vec::new()),
    ];
    for (name, bytes) in files {
        std::fs::write(folder.join(name), bytes)?;
    }
    Ok(())
}
