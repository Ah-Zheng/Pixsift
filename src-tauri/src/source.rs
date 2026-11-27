//! 原圖解碼：每張圖只解碼一次，之後所有試轉共用同一份像素。

use std::path::Path;

use image::ImageDecoder;

/// 解碼後的原圖，像素固定為 8-bit RGBA（16-bit PNG 會降為 8-bit，與 cwebp 讀 PNG 的行為相同）。
pub struct SourceImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// 原圖是否帶 alpha 通道（不代表一定有透明像素）。
    pub has_alpha: bool,
    /// 原圖是灰階（AVIF 的 auto 色彩取樣會用 400）。
    pub is_gray: bool,
}

/// 會套用 EXIF 方向：輸出不帶 EXIF，不先轉正的話手機直拍的照片會躺著。
pub fn load(path: &Path) -> Result<SourceImage, String> {
    let fail = |e: image::ImageError| format!("無法解碼 {}：{e}", path.display());
    let mut decoder = image::ImageReader::open(path)
        .map_err(|e| fail(e.into()))?
        .into_decoder()
        .map_err(fail)?;
    // 讀不到方向資訊就照原樣，不因此判定失敗
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(fail)?;
    img.apply_orientation(orientation);
    let has_alpha = img.color().has_alpha();
    let is_gray = !img.color().has_color();
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(SourceImage {
        width,
        height,
        rgba: rgba.into_raw(),
        has_alpha,
        is_gray,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 在 JPG 的 SOI 後面插入只含 Orientation 的 EXIF（APP1）。
    fn with_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        let mut tiff = b"MM\0\x2a\0\0\0\x08".to_vec();
        tiff.extend_from_slice(&1u16.to_be_bytes()); // 1 個欄位
        tiff.extend_from_slice(&0x0112u16.to_be_bytes()); // Orientation
        tiff.extend_from_slice(&3u16.to_be_bytes()); // SHORT
        tiff.extend_from_slice(&1u32.to_be_bytes());
        tiff.extend_from_slice(&orientation.to_be_bytes());
        tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // 補齊數值欄、下一個 IFD 為 0
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let mut out = jpeg[..2].to_vec();
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&app1);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    #[test]
    fn jpeg_exif_orientation_is_applied() {
        // 手機直拍的照片：像素是橫的，靠 EXIF 標示要轉 90°；輸出不帶 EXIF，所以解碼時就要轉正
        let dir = std::env::temp_dir().join(format!("cpwebp-src-orient-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(40, 20, image::Rgb([200, 10, 10]))
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        let path = dir.join("portrait.jpg");
        std::fs::write(&path, with_orientation(&jpeg, 6)).unwrap();
        let src = load(&path).unwrap();
        assert_eq!((src.width, src.height), (20, 40));
        assert_eq!(src.rgba.len(), 20 * 40 * 4);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
