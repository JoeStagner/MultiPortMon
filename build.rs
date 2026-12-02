#[path = "src/icon.rs"]
mod icon;

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let rgba = icon::network_icon_rgba();
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    ico.extend_from_slice(&[32, 32, 0, 0, 1, 0, 32, 0]);
    let image_size: u32 = 40 + 32 * 32 * 4 + 32 * 4;
    ico.extend_from_slice(&image_size.to_le_bytes());
    ico.extend_from_slice(&22_u32.to_le_bytes());
    ico.extend_from_slice(&40_u32.to_le_bytes());
    ico.extend_from_slice(&32_i32.to_le_bytes());
    ico.extend_from_slice(&64_i32.to_le_bytes());
    ico.extend_from_slice(&1_u16.to_le_bytes());
    ico.extend_from_slice(&32_u16.to_le_bytes());
    ico.extend_from_slice(&[0; 24]);
    for row in rgba.chunks_exact(32 * 4).rev() {
        for pixel in row.chunks_exact(4) {
            ico.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    ico.extend_from_slice(&[0; 32 * 4]);
    let path = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("network.ico");
    std::fs::write(&path, ico).expect("write Windows icon");
    winresource::WindowsResource::new()
        .set_icon(path.to_str().expect("icon path is not UTF-8"))
        .compile()
        .expect("embed Windows icon");
}