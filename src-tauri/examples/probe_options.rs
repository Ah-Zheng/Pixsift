//! 參數掃描：同一張圖掃 WebP 有損（sns、sharp_yuv、autofilter）、近無損各級、無損，
//! 以及 AVIF 4:2:0／4:4:4 各品質，列出 PSNR ≥ 40 dB 的最小結果，找「不變大又守 40 dB」的參數。
//!
//! 用法：cargo run --release --example probe_options -- [--avif] 圖.jpg

use std::path::PathBuf;

use cpwebp_desktop_lib::encoders::{avif, webp};
use cpwebp_desktop_lib::metrics::{Psnr, psnr_rgba};
use cpwebp_desktop_lib::source::{self, SourceImage};
use libwebp_sys as sys;

fn encode_cfg(src: &SourceImage, f: impl FnOnce(&mut sys::WebPConfig)) -> Vec<u8> {
    let mut config = sys::WebPConfig::new().unwrap();
    f(&mut config);
    assert!(unsafe { sys::WebPValidateConfig(&config) } != 0);
    let mut picture = sys::WebPPicture::new().unwrap();
    picture.use_argb = 1;
    picture.width = src.width as i32;
    picture.height = src.height as i32;
    let mut writer = std::mem::MaybeUninit::<sys::WebPMemoryWriter>::uninit();
    unsafe {
        sys::WebPMemoryWriterInit(writer.as_mut_ptr());
        let mut writer = writer.assume_init();
        assert!(sys::WebPPictureImportRGBA(&mut picture, src.rgba.as_ptr(), (src.width * 4) as i32) != 0);
        picture.writer = Some(sys::WebPMemoryWrite);
        picture.custom_ptr = (&mut writer as *mut sys::WebPMemoryWriter).cast();
        assert!(sys::WebPEncode(&config, &mut picture) != 0);
        let out = std::slice::from_raw_parts(writer.mem, writer.size).to_vec();
        sys::WebPPictureFree(&mut picture);
        sys::WebPMemoryWriterClear(&mut writer);
        out
    }
}

fn webp_psnr(src: &SourceImage, data: &[u8]) -> f64 {
    let (_, _, px) = webp::decode_rgba(data).unwrap();
    val(psnr_rgba(&src.rgba, &px).unwrap())
}

fn val(p: Psnr) -> f64 {
    match p {
        Psnr::Db(v) => v,
        Psnr::Inf => f64::INFINITY,
    }
}

/// 一個系列：(標籤, 參數值, 體積, PSNR)。印出全部，並標出 ≥ 40 dB 的最小者。
fn report(name: &str, orig: usize, rows: Vec<(String, usize, f64)>) {
    println!("\n== {name}");
    let best = rows
        .iter()
        .filter(|r| r.2 >= 40.0)
        .min_by_key(|r| r.1)
        .map(|r| r.0.clone());
    for (label, size, psnr) in &rows {
        let mark = if Some(label) == best.as_ref() { " ◀ 最小達標" } else { "" };
        println!(
            "{label:>10}  {size:>8} B  {:>6.1}%  {psnr:>6.2} dB{mark}",
            *size as f64 * 100.0 / orig as f64
        );
    }
    if best.is_none() {
        println!("  （沒有 ≥ 40 dB）");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let do_avif = args.iter().any(|a| a == "--avif");
    let path = PathBuf::from(args.iter().find(|a| !a.starts_with("--")).expect("給一張圖"));
    let orig = std::fs::metadata(&path).unwrap().len() as usize;
    let src = source::load(&path).unwrap();
    println!("{}：{}×{}，原圖 {orig} B", path.display(), src.width, src.height);

    let qs: Vec<i32> = (50..=100).step_by(5).chain([96, 97, 98, 99]).collect();
    let mut qs = qs;
    qs.sort();
    for (title, sns, sharp, af) in [
        ("WebP 有損（現行：sns 50、sharp_yuv）", 50, 1, 0),
        ("WebP 有損 sns 0、sharp_yuv", 0, 1, 0),
        ("WebP 有損 sns 0、無 sharp_yuv", 0, 0, 0),
        ("WebP 有損 sns 0、sharp_yuv、autofilter", 0, 1, 1),
    ] {
        let rows = qs
            .iter()
            .map(|&q| {
                let d = encode_cfg(&src, |c| {
                    c.quality = q as f32;
                    c.method = 6;
                    c.use_sharp_yuv = sharp;
                    c.sns_strength = sns;
                    c.autofilter = af;
                });
                (format!("q{q}"), d.len(), webp_psnr(&src, &d))
            })
            .collect();
        report(title, orig, rows);
    }

    let rows = [100, 80, 60, 40, 20, 0]
        .iter()
        .map(|&n| {
            let d = encode_cfg(&src, |c| {
                c.lossless = 1;
                c.near_lossless = n;
                c.method = 6;
                c.quality = 100.0;
            });
            (format!("near{n}"), d.len(), webp_psnr(&src, &d))
        })
        .collect();
    report("WebP 近無損（-m 6 -q 100）", orig, rows);

    let rows = [6, 9]
        .iter()
        .map(|&z| {
            let d = webp::encode(&src, webp::WebpParams::LosslessPreset { level: z }).unwrap();
            (format!("z{z}"), d.len(), webp_psnr(&src, &d))
        })
        .collect();
    report("WebP 無損", orig, rows);

    if !do_avif {
        return;
    }
    let jpeg = std::fs::read(&path).ok();
    let auto = avif::resolve_yuv(avif::Yuv::Auto, &src, jpeg.as_deref());
    println!("\nAVIF auto 取樣：{auto:?}");
    for yuv in [avif::Yuv::Yuv420, avif::Yuv::Yuv444] {
        let rows = qs
            .iter()
            .filter(|&&q| q < 100)
            .map(|&q| {
                let p = avif::AvifParams { quality: q, speed: 4, yuv };
                let d = avif::encode(&src, p, yuv, 8).unwrap();
                let (_, _, px) = avif::decode_rgba(&d).unwrap();
                (format!("q{q}"), d.len(), val(psnr_rgba(&src.rgba, &px).unwrap()))
            })
            .collect();
        report(&format!("AVIF {yuv:?} s4"), orig, rows);
    }
    let d = avif::encode_lossless(&src, 4, 8).unwrap();
    println!("\nAVIF 無損 s4：{} B（{:.1}%）", d.len(), d.len() as f64 * 100.0 / orig as f64);
}
