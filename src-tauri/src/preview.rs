//! 報告「比對」用的預覽：把原圖或輸出解碼後轉成 PNG 給前端顯示。
//!
//! 不讓 WebView 直接讀檔：macOS 10.15 的 WebKit 不認得 WebP、13 以前不認得 AVIF，
//! 而且原圖要和試轉時一樣先套用 EXIF 方向，新舊圖才會對得齊。

use std::path::Path;

use image::ImageEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};

use crate::encoders::{avif, webp};
use crate::source;

/// 只接受轉檔會讀寫的格式。
const EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "avif"];

pub fn render(path: &Path) -> Result<Vec<u8>, String> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if !EXTS.contains(&ext.as_str()) {
        return Err(format!("不支援預覽 .{ext} 檔"));
    }
    let read = || std::fs::read(path).map_err(|e| format!("無法讀取 {}：{e}", path.display()));
    let (w, h, rgba) = match ext.as_str() {
        "webp" => webp::decode_rgba(&read()?)?,
        "avif" => avif::decode_rgba(&read()?)?,
        _ => {
            let src = source::load(path)?;
            (src.width, src.height, src.rgba)
        }
    };
    // 只給畫面看，壓縮選最快的，大圖也不會等太久
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Sub)
        .write_image(&rgba, w, h, image::ExtendedColorType::Rgba8)
        .map_err(|e| format!("預覽產生失敗：{e}"))?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoders::webp::WebpParams;
    use crate::source::SourceImage;

    fn tmp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cpwebp-preview-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn decode_png(data: &[u8]) -> image::RgbaImage {
        image::load_from_memory_with_format(data, image::ImageFormat::Png)
            .unwrap()
            .to_rgba8()
    }

    #[test]
    fn png_round_trips_pixels() {
        let dir = tmp("png");
        let img = image::RgbaImage::from_fn(5, 3, |x, y| {
            image::Rgba([x as u8 * 40, y as u8 * 80, 7, 200])
        });
        let path = dir.join("a.png");
        img.save(&path).unwrap();
        assert_eq!(decode_png(&render(&path).unwrap()), img);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn webp_output_is_decoded() {
        let dir = tmp("webp");
        let src = SourceImage {
            width: 4,
            height: 2,
            rgba: vec![120; 4 * 2 * 4],
            has_alpha: true,
            is_gray: false,
            icc: None,
        };
        let data = webp::encode(&src, WebpParams::LosslessPreset { level: 6 }).unwrap();
        let path = dir.join("a.webp");
        std::fs::write(&path, data).unwrap();
        let out = decode_png(&render(&path).unwrap());
        assert_eq!(out.dimensions(), (4, 2));
        assert_eq!(out.into_raw(), src.rgba);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_other_files_and_missing_files() {
        assert!(
            render(Path::new("/etc/hosts"))
                .unwrap_err()
                .contains("不支援")
        );
        assert!(render(Path::new("/nope/none.png")).is_err());
    }
}
