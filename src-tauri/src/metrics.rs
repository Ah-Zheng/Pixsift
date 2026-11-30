//! 畫質指標：解碼輸出檔後與原圖逐像素比對算 PSNR，WebP 與 AVIF 共用。

use serde::Serialize;

/// PSNR（dB）。兩張圖完全相同時為無限大。
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Psnr {
    Db(f64),
    #[serde(serialize_with = "serialize_inf")]
    Inf,
}

fn serialize_inf<S: serde::Serializer>(s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str("inf")
}

impl std::fmt::Display for Psnr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Psnr::Db(v) => write!(f, "{v:.2}"),
            Psnr::Inf => write!(f, "inf"),
        }
    }
}

/// 算 PSNR，平均只含實際比對到的通道，40 dB 才跟 ffmpeg、ImageMagick 量 RGB 的 40 dB 一致。
/// - 原圖與輸出都完全不透明（JPG、無透明的 PNG）：只比 RGB。alpha 恆為 255、誤差恆為 0，
///   算進平均會把誤差稀釋成 3/4，讓分數虛高約 1.25 dB。
/// - 有透明度：比 RGBA 四個通道。兩邊都完全透明（alpha 為 0）的像素看不見，只比 alpha、不比 RGB：
///   編碼器會改寫這些像素的 RGB 來縮小體積，算進去會讓無損變成「有損 16 dB」。
pub fn psnr_rgba(original: &[u8], decoded: &[u8]) -> Result<Psnr, String> {
    if original.len() != decoded.len() || !original.len().is_multiple_of(4) {
        return Err(format!(
            "像素長度不同：原圖 {}、輸出 {}",
            original.len(),
            decoded.len()
        ));
    }
    if original.is_empty() {
        return Err("影像沒有像素".into());
    }
    let (a, b) = (original.as_chunks::<4>().0, decoded.as_chunks::<4>().0);
    let has_alpha = a.iter().chain(b).any(|p| p[3] != 255);
    let sq = |x: u8, y: u8| {
        let d = x.abs_diff(y) as u64;
        d * d
    };
    let (mut sse, mut samples) = (0u64, 0u64);
    for (p, q) in a.iter().zip(b) {
        if p[3] == 0 && q[3] == 0 {
            samples += 1; // 只比 alpha，兩邊都是 0
        } else {
            sse += (0..3).map(|c| sq(p[c], q[c])).sum::<u64>();
            samples += 3;
            if has_alpha {
                sse += sq(p[3], q[3]);
                samples += 1;
            }
        }
    }
    if sse == 0 {
        return Ok(Psnr::Inf);
    }
    let mse = sse as f64 / samples as f64;
    Ok(Psnr::Db(10.0 * (255.0f64 * 255.0 / mse).log10()))
}

/// 畫質分級，規則同 cpwebp.sh：取整數部分後 ≥40、≥35、≥30，其他為 0；inf 與 99 視為 40。
pub fn tier(psnr: Psnr) -> u8 {
    match psnr {
        Psnr::Inf => 40,
        Psnr::Db(v) if v >= 40.0 => 40,
        Psnr::Db(v) if v >= 35.0 => 35,
        Psnr::Db(v) if v >= 30.0 => 30,
        Psnr::Db(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_images_are_inf() {
        let px = vec![10, 20, 30, 255, 40, 50, 60, 255];
        assert_eq!(psnr_rgba(&px, &px).unwrap(), Psnr::Inf);
    }

    #[test]
    fn known_mse_gives_known_psnr() {
        // 每個樣本差 1 → MSE = 1 → PSNR = 20·log10(255) ≈ 48.13
        let a = vec![100u8; 16];
        let b = vec![101u8; 16];
        let Psnr::Db(v) = psnr_rgba(&a, &b).unwrap() else {
            panic!("應為有限值")
        };
        assert!((v - 48.1308).abs() < 1e-3, "{v}");
    }

    #[test]
    fn opaque_images_ignore_alpha_channel() {
        // 不透明時只平均 RGB：每個 RGB 樣本差 1 → MSE = 1，不會被恆為 0 的 alpha 稀釋成 0.75
        let a = vec![100, 100, 100, 255, 100, 100, 100, 255];
        let b = vec![101, 101, 101, 255, 101, 101, 101, 255];
        let Psnr::Db(v) = psnr_rgba(&a, &b).unwrap() else {
            panic!("應為有限值")
        };
        assert!((v - 48.1308).abs() < 1e-3, "{v}");
    }

    #[test]
    fn length_mismatch_is_error() {
        assert!(psnr_rgba(&[1, 2, 3, 4], &[1, 2, 3]).is_err());
        assert!(psnr_rgba(&[1, 2, 3], &[1, 2, 3]).is_err(), "不是整數個像素");
        assert!(psnr_rgba(&[], &[]).is_err());
    }

    #[test]
    fn invisible_pixels_ignore_rgb() {
        // 兩邊都完全透明的像素看不見，RGB 不同也不算失真；alpha 不同仍要算
        let a = vec![10, 20, 30, 0, 40, 50, 60, 255];
        let b = vec![0, 0, 0, 0, 40, 50, 60, 255];
        assert_eq!(psnr_rgba(&a, &b).unwrap(), Psnr::Inf);
        let c = vec![10, 20, 30, 9, 40, 50, 60, 255];
        assert!(matches!(psnr_rgba(&a, &c).unwrap(), Psnr::Db(_)));
    }

    #[test]
    fn tier_boundaries_match_script() {
        assert_eq!(tier(Psnr::Inf), 40);
        assert_eq!(tier(Psnr::Db(99.0)), 40);
        assert_eq!(tier(Psnr::Db(40.0)), 40);
        assert_eq!(tier(Psnr::Db(39.99)), 35); // 腳本取整數部分 39
        assert_eq!(tier(Psnr::Db(35.0)), 35);
        assert_eq!(tier(Psnr::Db(30.0)), 30);
        assert_eq!(tier(Psnr::Db(29.99)), 0);
    }
}
