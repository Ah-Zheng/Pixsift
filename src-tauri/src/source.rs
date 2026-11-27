//! 原圖解碼：每張圖只解碼一次，之後所有試轉共用同一份像素。

use std::path::Path;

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

pub fn load(path: &Path) -> Result<SourceImage, String> {
    let img = image::open(path).map_err(|e| format!("無法解碼 {}：{e}", path.display()))?;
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
