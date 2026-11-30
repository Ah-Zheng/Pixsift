//! AVIF 編碼：libavif（aom 編碼與解碼），參數對應 `convert_to_webp.sh` 的 avifenc 指令。
//!
//! 沿用 avifenc 的預設：透明通道品質跟色彩品質相同、自動切 tile、BT.601 矩陣、full range、8-bit。
//! 原圖的 ICC 描述檔會嵌入（同 avifenc），EXIF／XMP 不複製。

use std::ffi::CStr;

use libavif_sys as sys;
use serde::{Deserialize, Serialize};

use crate::source::SourceImage;

/// 色彩取樣。`Auto` 照 avifenc：JPG 沿用原檔的取樣，灰階 PNG 用 400，其他用 444。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Yuv {
    #[serde(rename = "444")]
    Yuv444,
    #[serde(rename = "422")]
    Yuv422,
    #[serde(rename = "420")]
    Yuv420,
    #[serde(rename = "400")]
    Yuv400,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AvifParams {
    /// 0..=100，100 為無損。
    pub quality: i32,
    /// 0..=10，越小越慢、檔案越小。
    pub speed: i32,
    pub yuv: Yuv,
}

impl AvifParams {
    /// 報告「採用參數」欄的名稱，例如 `avif_q80_s3_444`。
    pub fn name(&self, resolved: Yuv) -> String {
        format!(
            "avif_q{}_s{}_{}",
            self.quality,
            self.speed,
            yuv_label(resolved)
        )
    }

    /// 等效的 avifenc 參數，供比對。
    pub fn avifenc_args(&self) -> Vec<String> {
        let mut args = vec![
            "-s".into(),
            self.speed.to_string(),
            "-q".into(),
            self.quality.to_string(),
        ];
        if self.yuv != Yuv::Auto {
            args.extend(["--yuv".into(), yuv_label(self.yuv).into()]);
        }
        args
    }
}

fn yuv_label(y: Yuv) -> &'static str {
    match y {
        Yuv::Yuv444 => "444",
        Yuv::Yuv422 => "422",
        Yuv::Yuv420 => "420",
        Yuv::Yuv400 => "400",
        Yuv::Auto => "auto",
    }
}

/// `convert_to_webp.sh` 的固定參數：PNG `-s 3 -q 80 --yuv 444`、JPG `-s 4 -q 75`。
pub fn script_params(is_png: bool) -> AvifParams {
    if is_png {
        AvifParams {
            quality: 80,
            speed: 3,
            yuv: Yuv::Yuv444,
        }
    } else {
        AvifParams {
            quality: 75,
            speed: 4,
            yuv: Yuv::Auto,
        }
    }
}

/// AVIF 的參數策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AvifStrategy {
    /// 照 `convert_to_webp.sh` 每張編碼一次（`script_params`）。
    #[default]
    Fixed,
    /// 在品質範圍內二分搜尋 PSNR ≥ 40 的最低品質；速度與色彩取樣沿用固定參數。
    Search { min_quality: i32, max_quality: i32 },
}

/// 品質搜尋的級距。每 5 一級，範圍 50 到 95 時有 10 級，每張最多編碼 4 次。
pub const SEARCH_STEP: i32 = 5;

/// 品質搜尋要試的品質，由低到高；最高一級一定是 `max`。
pub fn search_levels(min: i32, max: i32) -> Result<Vec<i32>, String> {
    if !(0..=100).contains(&min) || !(0..=100).contains(&max) {
        return Err(format!("AVIF 品質範圍需在 0 到 100：{min} 到 {max}"));
    }
    if min > max {
        return Err(format!("AVIF 最低品質 {min} 不可大於最高品質 {max}"));
    }
    let mut levels: Vec<i32> = (min..=max).step_by(SEARCH_STEP as usize).collect();
    if levels.last() != Some(&max) {
        levels.push(max);
    }
    Ok(levels)
}

impl AvifStrategy {
    pub fn validate(&self) -> Result<(), String> {
        match *self {
            AvifStrategy::Fixed => Ok(()),
            AvifStrategy::Search {
                min_quality,
                max_quality,
            } => search_levels(min_quality, max_quality).map(|_| ()),
        }
    }
}

/// 把 `Auto` 換成實際的色彩取樣。`jpeg_bytes` 為原始 JPG 檔內容（非 JPG 傳 None）。
pub fn resolve_yuv(requested: Yuv, src: &SourceImage, jpeg_bytes: Option<&[u8]>) -> Yuv {
    if requested != Yuv::Auto {
        return requested;
    }
    if let Some(y) = jpeg_bytes.and_then(jpeg_subsampling) {
        return y;
    }
    if src.is_gray {
        Yuv::Yuv400
    } else {
        Yuv::Yuv444
    }
}

/// 從 JPG 的 SOF 標記讀出色彩取樣。讀不到時回傳 None。
pub fn jpeg_subsampling(data: &[u8]) -> Option<Yuv> {
    if data.get(0..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut i = 2;
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            return None;
        }
        let marker = data[i + 1];
        if marker == 0xFF {
            i += 1; // 填充位元組
            continue;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        // SOF0..SOF15，排除 DHT(C4)、JPG(C8)、DAC(CC)
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            let seg = data.get(i + 4..i + 2 + len)?;
            let comps = *seg.get(5)? as usize;
            if comps == 1 {
                return Some(Yuv::Yuv400);
            }
            if comps != 3 {
                return None;
            }
            let factors = |k: usize| seg.get(6 + k * 3 + 1).map(|b| (b >> 4, b & 0x0F));
            let (y, cb, cr) = (factors(0)?, factors(1)?, factors(2)?);
            if cb != (1, 1) || cr != (1, 1) {
                return None; // 色度不是 1×1 的特殊排列，交給預設
            }
            return match y {
                (1, 1) => Some(Yuv::Yuv444),
                (2, 1) => Some(Yuv::Yuv422),
                (2, 2) => Some(Yuv::Yuv420),
                _ => None,
            };
        }
        if marker == 0xDA {
            return None; // 已到影像資料，沒有 SOF
        }
        i += 2 + len;
    }
    None
}

fn check(r: sys::avifResult, what: &str) -> Result<(), String> {
    if r == sys::AVIF_RESULT_OK {
        return Ok(());
    }
    let msg = unsafe { CStr::from_ptr(sys::avifResultToString(r)) }.to_string_lossy();
    Err(format!("{what} 失敗：{msg}"))
}

/// 釋放 libavif 物件的守衛，任何提早 return 都不會漏記憶體。
struct Guard<T>(*mut T, unsafe extern "C" fn(*mut T));
impl<T> Drop for Guard<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.1)(self.0) }
        }
    }
}

/// 把整張原圖編成 AVIF，回傳檔案位元組。`yuv` 必須已經 resolve（不可為 Auto）。
/// `threads` 為這張圖可用的執行緒數；工作池已經同時處理多張圖，這裡要壓低。
pub fn encode(
    src: &SourceImage,
    params: AvifParams,
    yuv: Yuv,
    threads: usize,
) -> Result<Vec<u8>, String> {
    encode_with(src, params, yuv, false, threads)
}

/// 數學無損的 AVIF（同 avifenc `--lossless`）：4:4:4、identity 矩陣、品質 100。
/// 供「未達畫質下限時改用無損」使用；`speed` 沿用原本的設定。
pub fn encode_lossless(src: &SourceImage, speed: i32, threads: usize) -> Result<Vec<u8>, String> {
    let params = AvifParams {
        quality: sys::AVIF_QUALITY_LOSSLESS as i32,
        speed,
        yuv: Yuv::Yuv444,
    };
    encode_with(src, params, Yuv::Yuv444, true, threads)
}

/// 無損版的報告名稱，例如 `avif_lossless_s3`。
pub fn lossless_name(speed: i32) -> String {
    format!("avif_lossless_s{speed}")
}

fn encode_with(
    src: &SourceImage,
    params: AvifParams,
    yuv: Yuv,
    lossless: bool,
    threads: usize,
) -> Result<Vec<u8>, String> {
    if !(0..=100).contains(&params.quality) {
        return Err(format!("AVIF 品質需在 0 到 100：{}", params.quality));
    }
    if !(0..=10).contains(&params.speed) {
        return Err(format!("AVIF 速度需在 0 到 10：{}", params.speed));
    }
    let format = match yuv {
        Yuv::Yuv444 => sys::AVIF_PIXEL_FORMAT_YUV444,
        Yuv::Yuv422 => sys::AVIF_PIXEL_FORMAT_YUV422,
        Yuv::Yuv420 => sys::AVIF_PIXEL_FORMAT_YUV420,
        Yuv::Yuv400 => sys::AVIF_PIXEL_FORMAT_YUV400,
        Yuv::Auto => return Err("色彩取樣尚未決定".into()),
    };

    unsafe {
        let image = Guard(
            sys::avifImageCreate(src.width, src.height, 8, format),
            sys::avifImageDestroy,
        );
        if image.0.is_null() {
            return Err("avifImageCreate 失敗（記憶體不足？）".into());
        }
        let img = &mut *image.0;
        img.yuvRange = sys::AVIF_RANGE_FULL;
        // 無損要用 identity（直接存 RGB），BT.601 轉 YUV 會有捨入誤差
        img.matrixCoefficients = if lossless {
            sys::AVIF_MATRIX_COEFFICIENTS_IDENTITY as _
        } else {
            sys::AVIF_MATRIX_COEFFICIENTS_BT601 as _
        };
        // 與 avifenc 相同：primaries、transfer 不指定；有 ICC 時由描述檔決定色彩空間。
        // 灰階 400 只有亮度平面，配 RGB 描述檔不合規格，不嵌入。
        if let Some(icc) = src.icc.as_deref().filter(|_| yuv != Yuv::Yuv400) {
            check(
                sys::avifImageSetProfileICC(image.0, icc.as_ptr(), icc.len()),
                "嵌入色彩描述檔",
            )?;
        }

        let mut rgb = sys::avifRGBImage::default();
        sys::avifRGBImageSetDefaults(&mut rgb, image.0);
        rgb.format = sys::AVIF_RGB_FORMAT_RGBA;
        rgb.depth = 8;
        rgb.ignoreAlpha = (!src.has_alpha) as sys::avifBool;
        rgb.pixels = src.rgba.as_ptr().cast_mut(); // RGBToYUV 只讀不寫
        rgb.rowBytes = src.width * 4;
        check(sys::avifImageRGBToYUV(image.0, &rgb), "RGB 轉 YUV")?;

        let encoder = Guard(sys::avifEncoderCreate(), sys::avifEncoderDestroy);
        if encoder.0.is_null() {
            return Err("avifEncoderCreate 失敗".into());
        }
        let enc = &mut *encoder.0;
        enc.codecChoice = sys::AVIF_CODEC_CHOICE_AOM;
        enc.maxThreads = threads.clamp(1, 64) as i32;
        enc.speed = params.speed;
        enc.quality = params.quality;
        enc.qualityAlpha = params.quality;
        enc.autoTiling = 1;

        let mut out = sys::avifRWData::default();
        let r = sys::avifEncoderWrite(encoder.0, image.0, &mut out);
        let result =
            check(r, "AVIF 編碼").map(|_| std::slice::from_raw_parts(out.data, out.size).to_vec());
        sys::avifRWDataFree(&mut out);
        result
    }
}

/// 把 AVIF 解碼回 8-bit RGBA，供算 PSNR。
pub fn decode_rgba(data: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    unsafe {
        let decoder = Guard(sys::avifDecoderCreate(), sys::avifDecoderDestroy);
        if decoder.0.is_null() {
            return Err("avifDecoderCreate 失敗".into());
        }
        (*decoder.0).codecChoice = sys::AVIF_CODEC_CHOICE_AOM;
        (*decoder.0).maxThreads = 1;
        let image = Guard(sys::avifImageCreateEmpty(), sys::avifImageDestroy);
        if image.0.is_null() {
            return Err("avifImageCreateEmpty 失敗".into());
        }
        check(
            sys::avifDecoderReadMemory(decoder.0, image.0, data.as_ptr(), data.len()),
            "AVIF 解碼",
        )?;

        let mut rgb = sys::avifRGBImage::default();
        sys::avifRGBImageSetDefaults(&mut rgb, image.0);
        rgb.format = sys::AVIF_RGB_FORMAT_RGBA;
        rgb.depth = 8;
        let (w, h) = ((*image.0).width, (*image.0).height);
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        rgb.pixels = pixels.as_mut_ptr();
        rgb.rowBytes = w * 4;
        check(sys::avifImageYUVToRGB(image.0, &mut rgb), "YUV 轉 RGB")?;
        Ok((w, h, pixels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::{Psnr, psnr_rgba, tier};

    fn gradient(with_alpha: bool) -> SourceImage {
        let (w, h) = (64u32, 48u32);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let a = if with_alpha && x < 16 { 128 } else { 255 };
                rgba.extend_from_slice(&[(x * 4) as u8, (y * 5) as u8, ((x + y) * 2) as u8, a]);
            }
        }
        SourceImage {
            width: w,
            height: h,
            rgba,
            has_alpha: with_alpha,
            is_gray: false,
            icc: None,
        }
    }

    fn roundtrip(src: &SourceImage, params: AvifParams, yuv: Yuv) -> (usize, Psnr) {
        let data = encode(src, params, yuv, 1).expect("編碼應成功");
        assert_eq!(&data[4..12], b"ftypavif");
        let (w, h, px) = decode_rgba(&data).expect("解碼應成功");
        assert_eq!((w, h), (src.width, src.height));
        (data.len(), psnr_rgba(&src.rgba, &px).unwrap())
    }

    #[test]
    fn script_params_roundtrip_with_good_quality() {
        for alpha in [false, true] {
            let src = gradient(alpha);
            let (_, psnr) = roundtrip(&src, script_params(true), Yuv::Yuv444);
            assert!(tier(psnr) >= 35, "png alpha={alpha} psnr={psnr}");
            let (_, psnr) = roundtrip(&src, script_params(false), Yuv::Yuv420);
            assert!(tier(psnr) >= 30, "jpg alpha={alpha} psnr={psnr}");
        }
    }

    /// 解碼後讀出嵌入的 ICC。
    fn read_icc(data: &[u8]) -> Vec<u8> {
        unsafe {
            let decoder = Guard(sys::avifDecoderCreate(), sys::avifDecoderDestroy);
            let image = Guard(sys::avifImageCreateEmpty(), sys::avifImageDestroy);
            check(
                sys::avifDecoderReadMemory(decoder.0, image.0, data.as_ptr(), data.len()),
                "解碼",
            )
            .unwrap();
            let icc = (*image.0).icc;
            if icc.size == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(icc.data, icc.size).to_vec()
            }
        }
    }

    #[test]
    fn icc_profile_is_embedded_except_gray() {
        let icc = crate::source::tests::fake_icc(b"RGB ");
        let src = SourceImage {
            icc: Some(icc.clone()),
            ..gradient(true)
        };
        let params = script_params(true);
        assert_eq!(
            read_icc(&encode(&src, params, Yuv::Yuv444, 1).unwrap()),
            icc
        );
        assert_eq!(read_icc(&encode_lossless(&src, 6, 1).unwrap()), icc);
        assert!(read_icc(&encode(&src, params, Yuv::Yuv400, 1).unwrap()).is_empty());
        assert!(read_icc(&encode(&gradient(true), params, Yuv::Yuv444, 1).unwrap()).is_empty());
    }

    #[test]
    fn lossless_is_pixel_exact() {
        for alpha in [false, true] {
            let src = gradient(alpha);
            let data = encode_lossless(&src, 6, 1).expect("編碼應成功");
            let (w, h, px) = decode_rgba(&data).expect("解碼應成功");
            assert_eq!((w, h), (src.width, src.height));
            assert_eq!(
                psnr_rgba(&src.rgba, &px).unwrap(),
                Psnr::Inf,
                "alpha={alpha}"
            );
        }
        assert_eq!(lossless_name(3), "avif_lossless_s3");
    }

    #[test]
    fn opaque_source_has_no_alpha_plane_loss() {
        let src = gradient(false);
        let data = encode(&src, script_params(true), Yuv::Yuv444, 1).unwrap();
        let (_, _, px) = decode_rgba(&data).unwrap();
        assert!(px.chunks(4).all(|p| p[3] == 255));
    }

    #[test]
    fn higher_quality_is_not_smaller() {
        let src = gradient(true);
        let p = |q| AvifParams {
            quality: q,
            speed: 8,
            yuv: Yuv::Yuv444,
        };
        let (s50, _) = roundtrip(&src, p(50), Yuv::Yuv444);
        let (s90, _) = roundtrip(&src, p(90), Yuv::Yuv444);
        assert!(s50 <= s90, "q50 {s50} 應不大於 q90 {s90}");
    }

    #[test]
    fn invalid_params_are_rejected() {
        let src = gradient(false);
        let bad_q = AvifParams {
            quality: 101,
            ..script_params(true)
        };
        assert!(encode(&src, bad_q, Yuv::Yuv444, 1).is_err());
        assert!(encode(&src, script_params(false), Yuv::Auto, 1).is_err());
        assert!(decode_rgba(b"not an avif").is_err());
    }

    /// 手工組最小的 SOF0：FFD8 + FFC0，三個分量，Y 的取樣係數為 `y`，色度為 1×1。
    fn sof(y: u8) -> Vec<u8> {
        let mut d = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 8, 0, 16, 0, 16, 3];
        for (id, f) in [(1u8, y), (2, 0x11), (3, 0x11)] {
            d.extend_from_slice(&[id, f, 0]);
        }
        d
    }

    #[test]
    fn reads_jpeg_subsampling() {
        assert_eq!(jpeg_subsampling(&sof(0x11)), Some(Yuv::Yuv444));
        assert_eq!(jpeg_subsampling(&sof(0x21)), Some(Yuv::Yuv422));
        assert_eq!(jpeg_subsampling(&sof(0x22)), Some(Yuv::Yuv420));
        assert_eq!(jpeg_subsampling(&sof(0x12)), None, "4:4:0 交給預設");

        // 真的編碼器輸出（前面有 APP0、DQT 等區段）也要讀得到 SOF
        let gray = image::GrayImage::from_pixel(8, 8, image::Luma([90]));
        let mut buf = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut buf)
            .encode_image(&gray)
            .unwrap();
        assert_eq!(jpeg_subsampling(&buf), Some(Yuv::Yuv400));

        assert_eq!(jpeg_subsampling(b"\x89PNG"), None);
        assert_eq!(jpeg_subsampling(&[0xFF, 0xD8, 0xFF]), None, "截斷的檔案");
    }

    #[test]
    fn search_levels_cover_range() {
        assert_eq!(
            search_levels(50, 95).unwrap(),
            [50, 55, 60, 65, 70, 75, 80, 85, 90, 95]
        );
        assert_eq!(
            search_levels(60, 72).unwrap(),
            [60, 65, 70, 72],
            "最高一級一定試到"
        );
        assert_eq!(search_levels(80, 80).unwrap(), [80]);
        assert!(search_levels(90, 50).is_err());
        assert!(search_levels(-1, 50).is_err());
        assert!(search_levels(50, 101).is_err());
    }

    #[test]
    fn strategy_json_shape() {
        let s: AvifStrategy =
            serde_json::from_str(r#"{"kind":"search","minQuality":50,"maxQuality":95}"#).unwrap();
        assert_eq!(
            s,
            AvifStrategy::Search {
                min_quality: 50,
                max_quality: 95
            }
        );
        let f: AvifStrategy = serde_json::from_str(r#"{"kind":"fixed"}"#).unwrap();
        assert_eq!(f, AvifStrategy::Fixed);
    }

    #[test]
    fn resolve_auto() {
        let mut src = gradient(false);
        assert_eq!(resolve_yuv(Yuv::Auto, &src, None), Yuv::Yuv444);
        src.is_gray = true;
        assert_eq!(resolve_yuv(Yuv::Auto, &src, None), Yuv::Yuv400);
        assert_eq!(resolve_yuv(Yuv::Yuv420, &src, None), Yuv::Yuv420);
        assert_eq!(resolve_yuv(Yuv::Auto, &src, Some(&sof(0x22))), Yuv::Yuv420);
    }
}
