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

/// 以 RGBA 四個通道合計算 PSNR，對應 cwebp `-print_psnr` 的 Total。
pub fn psnr_rgba(original: &[u8], decoded: &[u8]) -> Result<Psnr, String> {
    if original.len() != decoded.len() {
        return Err(format!(
            "像素長度不同：原圖 {}、輸出 {}",
            original.len(),
            decoded.len()
        ));
    }
    if original.is_empty() {
        return Err("影像沒有像素".into());
    }
    let sse: u64 = original
        .iter()
        .zip(decoded)
        .map(|(&a, &b)| {
            let d = a.abs_diff(b) as u64;
            d * d
        })
        .sum();
    if sse == 0 {
        return Ok(Psnr::Inf);
    }
    let mse = sse as f64 / original.len() as f64;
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
    fn length_mismatch_is_error() {
        assert!(psnr_rgba(&[1, 2, 3, 4], &[1, 2, 3]).is_err());
        assert!(psnr_rgba(&[], &[]).is_err());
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
