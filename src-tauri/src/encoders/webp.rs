//! WebP 編碼：直接呼叫 libwebp 進階 API，結果留在記憶體，不寫暫存檔。

use libwebp_sys as sys;
use serde::{Deserialize, Serialize};

use crate::source::SourceImage;

/// 一組 WebP 編碼參數，對應 cwebp 的命令列旗標。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WebpParams {
    /// `-q N -m 6 -sharp_yuv`
    Lossy { quality: f32 },
    /// `-near_lossless N`（cwebp 會隱含開啟 lossless，品質與 method 用預設 75／4）
    NearLossless { level: i32 },
    /// `-lossless -z N`
    LosslessPreset { level: i32 },
}

impl WebpParams {
    /// 等效的 cwebp 參數，供與腳本比對。
    pub fn cwebp_args(&self) -> Vec<String> {
        match *self {
            WebpParams::Lossy { quality } => {
                vec![
                    "-q".into(),
                    format!("{quality}"),
                    "-m".into(),
                    "6".into(),
                    "-sharp_yuv".into(),
                ]
            }
            WebpParams::NearLossless { level } => vec!["-near_lossless".into(), level.to_string()],
            WebpParams::LosslessPreset { level } => {
                vec!["-lossless".into(), "-z".into(), level.to_string()]
            }
        }
    }

    fn to_config(self) -> Result<sys::WebPConfig, String> {
        let mut config =
            sys::WebPConfig::new().map_err(|_| "WebPConfigInit 失敗（ABI 版本不符）")?;
        match self {
            WebpParams::Lossy { quality } => {
                config.quality = quality;
                config.method = 6;
                config.use_sharp_yuv = 1;
            }
            WebpParams::NearLossless { level } => {
                config.lossless = 1;
                config.near_lossless = level;
            }
            WebpParams::LosslessPreset { level } => {
                if unsafe { sys::WebPConfigLosslessPreset(&mut config, level) } == 0 {
                    return Err(format!("無效的 lossless preset：{level}"));
                }
            }
        }
        if unsafe { sys::WebPValidateConfig(&config) } == 0 {
            return Err(format!("參數不合法：{self:?}"));
        }
        Ok(config)
    }
}

/// 試轉清單中的一項。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Trial {
    pub name: String,
    pub params: WebpParams,
}

/// `cpwebp.sh` 的預設試轉順序（桌面版改用 `search_plan`，這份留給 probe 與腳本比對）：PNG 先試無損，再依序試 lossy 與 near_lossless。
pub fn script_trials(is_png: bool) -> Vec<Trial> {
    let mut trials = Vec::new();
    let t = |name: &str, params| Trial {
        name: name.into(),
        params,
    };
    if is_png {
        trials.push(t("lossless", WebpParams::LosslessPreset { level: 9 }));
    }
    for q in [90.0, 95.0, 100.0, 85.0, 80.0] {
        trials.push(t(&format!("lossy_{q}"), WebpParams::Lossy { quality: q }));
    }
    trials.push(t("near_95", WebpParams::NearLossless { level: 95 }));
    trials.push(t("near_90", WebpParams::NearLossless { level: 90 }));
    trials
}

/// 有損品質搜尋的範圍（整數，由低到高）。下限 50 與 AVIF 搜尋預設相同，避免低品質時的色塊。
pub const LOSSY_MIN_QUALITY: i32 = 50;
pub const LOSSY_MAX_QUALITY: i32 = 100;

pub fn lossy_levels() -> Vec<i32> {
    (LOSSY_MIN_QUALITY..=LOSSY_MAX_QUALITY).collect()
}

pub fn lossy_trial(quality: i32) -> Trial {
    Trial {
        name: format!("lossy_{quality}"),
        params: WebpParams::Lossy {
            quality: quality as f32,
        },
    }
}

/// WebP 無損（PNG 第一組試轉、未達 40 dB 時的改用無損）要壓多用力。
/// 實測（docs/architecture.md「速度實測」）：`-z 9` 比 `-z 6` 慢約 20 倍，
/// 體積一般只小 1%～2%，漸層或大色塊的截圖可小到一半。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LosslessEffort {
    /// `-lossless -z 6`
    #[default]
    Balanced,
    /// `-lossless -z 9`（同 cpwebp.sh）
    Smallest,
}

impl LosslessEffort {
    pub fn level(self) -> i32 {
        match self {
            LosslessEffort::Balanced => 6,
            LosslessEffort::Smallest => 9,
        }
    }

    /// 試轉名稱，例如 `lossless_z6`。
    pub fn name(self) -> String {
        format!("lossless_z{}", self.level())
    }

    pub fn params(self) -> WebpParams {
        WebpParams::LosslessPreset {
            level: self.level(),
        }
    }
}

/// 近無損要試的等級，由低到高（越低越小、失真越多）。
/// libwebp 只取 `level / 20`（`VP8LNearLosslessBits`），0～19、20～39……各為同一級，
/// 100 是完全無損，交給無損試轉。實測 20、30、39 輸出逐 byte 相同。
pub const NEAR_LOSSLESS_LEVELS: [i32; 5] = [0, 20, 40, 60, 80];

pub fn near_trial(level: i32) -> Trial {
    Trial {
        name: format!("near_{level}"),
        params: WebpParams::NearLossless { level },
    }
}

/// 桌面版的試轉計畫：
/// 1. PNG 先試無損（`lossless_z6`／`lossless_z9`），比原圖小且到 Tier 40 就直接採用。
/// 2. 以整數品質二分搜尋有損（`lossy`，找 PSNR ≥ 40 的最低品質）。
/// 3. 在近無損等級上二分（`near`，找 ≥ 40 dB 的最低一級）。PNG 一律跑；JPG 只在前面
///    沒有「比原圖小且 ≥ 40 dB」的結果時才跑（`near_always` 為 false）。
///
/// WebP 有損固定 4:2:0，4:4:4 的 JPG 配上彩色細字，q100 也可能只有 37 dB；
/// 原本這時直接改用無損，體積常是原圖的 1.5 到 2 倍，近無損可在 40 dB 以上、比原圖小。
/// JPG 平常不跑近無損：照片用近無損的體積遠大於 40 dB 的有損，實測 17 張一次都沒被選中。
pub struct SearchPlan {
    pub lossless: Option<Trial>,
    pub lossy: Vec<i32>,
    pub near: Vec<i32>,
    pub near_always: bool,
}

pub fn search_plan(is_png: bool, effort: LosslessEffort) -> SearchPlan {
    SearchPlan {
        lossless: is_png.then(|| Trial {
            name: effort.name(),
            params: effort.params(),
        }),
        lossy: lossy_levels(),
        near: NEAR_LOSSLESS_LEVELS.to_vec(),
        near_always: is_png,
    }
}

impl SearchPlan {
    /// 一定會跑的部分最多要編碼幾次（進度顯示用；二分搜尋可能少跑一次）。
    /// JPG 要補跑近無損時，再加上 `near_steps`。
    pub fn max_trials(&self) -> usize {
        self.lossless.is_some() as usize
            + crate::select::bisect_steps(self.lossy.len())
            + if self.near_always { self.near_steps() } else { 0 }
    }

    pub fn near_steps(&self) -> usize {
        crate::select::bisect_steps(self.near.len())
    }
}

/// 把整張原圖編成 WebP，回傳檔案位元組。原圖有 ICC 描述檔時一併嵌入（體積含描述檔）。
pub fn encode(src: &SourceImage, params: WebpParams) -> Result<Vec<u8>, String> {
    let data = encode_pixels(src, params)?;
    match &src.icc {
        Some(icc) => attach_icc(&data, icc),
        None => Ok(data),
    }
}

/// 用 libwebp mux 把 ICC 描述檔放進 `ICCP` chunk（會改成 VP8X 延伸格式，同 cwebp `-metadata icc`）。
fn attach_icc(webp: &[u8], icc: &[u8]) -> Result<Vec<u8>, String> {
    struct Mux(*mut sys::WebPMux);
    impl Drop for Mux {
        fn drop(&mut self) {
            unsafe { sys::WebPMuxDelete(self.0) }
        }
    }
    let ok = |r: sys::WebPMuxError, what: &str| {
        if r == sys::WebPMuxError::WEBP_MUX_OK {
            Ok(())
        } else {
            Err(format!("嵌入色彩描述檔失敗（{what}：{r:?}）"))
        }
    };
    let mux = Mux(sys::WebPMuxNew());
    if mux.0.is_null() {
        return Err("WebPMuxNew 失敗（記憶體不足？）".into());
    }
    unsafe {
        let image = sys::WebPData {
            bytes: webp.as_ptr(),
            size: webp.len(),
        };
        let profile = sys::WebPData {
            bytes: icc.as_ptr(),
            size: icc.len(),
        };
        // copy_data = 0：兩份資料在 Assemble 前都還活著，不必複製
        ok(sys::WebPMuxSetImage(mux.0, &image, 0), "SetImage")?;
        ok(
            sys::WebPMuxSetChunk(mux.0, c"ICCP".as_ptr(), &profile, 0),
            "SetChunk",
        )?;
        let mut out = sys::WebPData {
            bytes: std::ptr::null(),
            size: 0,
        };
        let r = sys::WebPMuxAssemble(mux.0, &mut out);
        let result =
            ok(r, "Assemble").map(|_| std::slice::from_raw_parts(out.bytes, out.size).to_vec());
        sys::WebPFree(out.bytes.cast_mut().cast());
        result
    }
}

fn encode_pixels(src: &SourceImage, params: WebpParams) -> Result<Vec<u8>, String> {
    let config = params.to_config()?;
    let mut picture = sys::WebPPicture::new().map_err(|_| "WebPPictureInit 失敗")?;
    // 匯入為 ARGB，讓 RGB→YUV 轉換延到 WebPEncode 才做，sharp_yuv 才會生效（cwebp 同樣做法）。
    picture.use_argb = 1;
    picture.width = src.width as i32;
    picture.height = src.height as i32;

    let mut writer = std::mem::MaybeUninit::<sys::WebPMemoryWriter>::uninit();
    unsafe { sys::WebPMemoryWriterInit(writer.as_mut_ptr()) };
    let mut writer = unsafe { writer.assume_init() };

    let result = unsafe {
        let stride = (src.width * 4) as i32;
        if sys::WebPPictureImportRGBA(&mut picture, src.rgba.as_ptr(), stride) == 0 {
            Err("WebPPictureImportRGBA 失敗（記憶體不足？）".to_string())
        } else {
            picture.writer = Some(sys::WebPMemoryWrite);
            picture.custom_ptr = (&mut writer as *mut sys::WebPMemoryWriter).cast();
            if sys::WebPEncode(&config, &mut picture) == 0 {
                Err(format!("WebPEncode 失敗，錯誤碼 {:?}", picture.error_code))
            } else {
                Ok(std::slice::from_raw_parts(writer.mem, writer.size).to_vec())
            }
        }
    };

    unsafe {
        sys::WebPPictureFree(&mut picture);
        sys::WebPMemoryWriterClear(&mut writer);
    }
    result
}

/// 把 WebP 解碼回 RGBA，供算 PSNR。
pub fn decode_rgba(data: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let (mut w, mut h) = (0i32, 0i32);
    unsafe {
        let ptr = sys::WebPDecodeRGBA(data.as_ptr(), data.len(), &mut w, &mut h);
        if ptr.is_null() {
            return Err("WebP 解碼失敗".into());
        }
        let len = (w as usize) * (h as usize) * 4;
        let pixels = std::slice::from_raw_parts(ptr, len).to_vec();
        sys::WebPFree(ptr.cast());
        Ok((w as u32, h as u32, pixels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::{Psnr, psnr_rgba, tier};

    /// 64×48 漸層圖，可選帶半透明區塊。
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

    fn roundtrip(src: &SourceImage, params: WebpParams) -> (usize, Psnr) {
        let data = encode(src, params).expect("編碼應成功");
        assert_eq!(&data[0..4], b"RIFF");
        assert_eq!(&data[8..12], b"WEBP");
        let (w, h, px) = decode_rgba(&data).expect("解碼應成功");
        assert_eq!((w, h), (src.width, src.height));
        (data.len(), psnr_rgba(&src.rgba, &px).unwrap())
    }

    #[test]
    fn lossless_preset_is_pixel_exact() {
        for alpha in [false, true] {
            let (_, psnr) = roundtrip(&gradient(alpha), WebpParams::LosslessPreset { level: 9 });
            assert_eq!(psnr, Psnr::Inf, "alpha={alpha}");
        }
    }

    #[test]
    fn lossless_with_fully_transparent_area_is_inf() {
        // libwebp 未開 exact 時會改寫完全透明像素的 RGB，看起來沒差，不能因此算成有損
        let mut src = gradient(false);
        for px in src.rgba.as_chunks_mut::<4>().0.iter_mut().step_by(3) {
            px[3] = 0;
        }
        src.has_alpha = true;
        let (_, psnr) = roundtrip(&src, WebpParams::LosslessPreset { level: 9 });
        assert_eq!(psnr, Psnr::Inf);
    }

    #[test]
    fn lossy_quality_keeps_reasonable_psnr() {
        let src = gradient(true);
        let (size_80, p80) = roundtrip(&src, WebpParams::Lossy { quality: 80.0 });
        let (size_100, p100) = roundtrip(&src, WebpParams::Lossy { quality: 100.0 });
        assert!(tier(p80) >= 30, "q80 psnr={p80}");
        assert!(tier(p100) >= 35, "q100 psnr={p100}");
        assert!(
            size_80 <= size_100,
            "q80 {size_80} 應不大於 q100 {size_100}"
        );
    }

    #[test]
    fn near_lossless_encodes() {
        let (_, psnr) = roundtrip(&gradient(false), WebpParams::NearLossless { level: 90 });
        assert!(tier(psnr) >= 35, "{psnr}");
    }

    #[test]
    fn icc_profile_is_embedded_without_changing_pixels() {
        let icc = crate::source::tests::fake_icc(b"RGB ");
        for alpha in [false, true] {
            for params in [
                WebpParams::LosslessPreset { level: 9 },
                WebpParams::Lossy { quality: 90.0 },
            ] {
                let plain = gradient(alpha);
                let tagged = SourceImage {
                    icc: Some(icc.clone()),
                    ..gradient(alpha)
                };
                let without = encode(&plain, params).unwrap();
                let with = encode(&tagged, params).unwrap();
                assert_eq!(&with[12..16], b"VP8X", "alpha={alpha} {params:?}");
                let at = with
                    .windows(4)
                    .position(|w| w == b"ICCP")
                    .expect("要有 ICCP chunk");
                assert_eq!(&with[at + 8..at + 8 + icc.len()], &icc[..]);
                assert_eq!(decode_rgba(&with).unwrap(), decode_rgba(&without).unwrap());
                assert!(with.len() > without.len());
            }
        }
    }

    #[test]
    fn invalid_params_are_rejected() {
        assert!(encode(&gradient(false), WebpParams::Lossy { quality: 150.0 }).is_err());
        assert!(encode(&gradient(false), WebpParams::NearLossless { level: 200 }).is_err());
    }

    #[test]
    fn script_trial_order() {
        let names = |png| {
            script_trials(png)
                .into_iter()
                .map(|t| t.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(true),
            [
                "lossless",
                "lossy_90",
                "lossy_95",
                "lossy_100",
                "lossy_85",
                "lossy_80",
                "near_95",
                "near_90"
            ]
        );
        assert_eq!(names(false).len(), 7);
        assert_eq!(names(false)[0], "lossy_90");
    }

    #[test]
    fn search_plan_covers_integer_qualities() {
        let png = search_plan(true, LosslessEffort::Balanced);
        assert_eq!(
            png.lossless.as_ref().map(|t| (t.name.as_str(), t.params)),
            Some(("lossless_z6", WebpParams::LosslessPreset { level: 6 }))
        );
        assert_eq!(
            search_plan(true, LosslessEffort::Smallest)
                .lossless
                .map(|t| t.params),
            Some(WebpParams::LosslessPreset { level: 9 })
        );
        assert_eq!(png.lossy.first(), Some(&50));
        assert_eq!(png.lossy.last(), Some(&100));
        assert_eq!(png.lossy.len(), 51, "每一級整數品質");
        assert!(png.near_always);
        assert_eq!(png.near_steps(), 3);
        assert_eq!(png.max_trials(), 1 + 6 + 3);
        let jpg = search_plan(false, LosslessEffort::Smallest);
        assert!(jpg.lossless.is_none());
        assert!(!jpg.near_always, "JPG 只在沒有達標結果時才試近無損");
        assert_eq!(jpg.max_trials(), 6);
        assert_eq!(lossy_trial(73).name, "lossy_73");
        assert_eq!(near_trial(20).name, "near_20");
    }

    /// 同一級內的等級輸出相同，所以 `NEAR_LOSSLESS_LEVELS` 每級只取一個。
    #[test]
    fn near_lossless_levels_are_distinct_steps() {
        let mut seed = 3u32;
        let mut src = gradient(false);
        for px in src.rgba.as_chunks_mut::<4>().0 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            px[0] = px[0].wrapping_add((seed >> 27) as u8);
        }
        let enc = |level| encode(&src, WebpParams::NearLossless { level }).unwrap();
        assert_eq!(enc(20), enc(39), "20～39 同一級");
        assert_eq!(enc(80), enc(95), "舊的 near_95、near_90 其實同一級");
        let sizes: Vec<_> = NEAR_LOSSLESS_LEVELS.iter().map(|&l| enc(l).len()).collect();
        assert!(sizes.windows(2).all(|w| w[0] <= w[1]), "等級越低越小：{sizes:?}");
        assert_ne!(sizes[0], sizes[4]);
    }
}
