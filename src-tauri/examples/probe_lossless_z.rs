//! PNG 無損各 -z 等級的耗時與體積。用法：cargo run --release --example probe_lossless_z -- 圖.png ...
use cpwebp_desktop_lib::encoders::webp::{WebpParams, encode};
use cpwebp_desktop_lib::source;
use std::time::Instant;

fn main() {
    println!("圖\tz\tB\tms");
    for f in std::env::args().skip(1) {
        let src = source::load(std::path::Path::new(&f)).unwrap();
        let name = std::path::Path::new(&f)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        for z in [5, 6, 7, 8, 9] {
            let t = Instant::now();
            let d = encode(&src, WebpParams::LosslessPreset { level: z }).unwrap();
            println!("{name}\t{z}\t{}\t{}", d.len(), t.elapsed().as_millis());
        }
    }
}
