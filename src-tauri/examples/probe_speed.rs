//! 轉檔速度實測：同一批圖比較 WebP 現行流程與幾種加速做法的耗時、體積、PSNR（畫質下限 40 dB 皆開啟）。
//! - cur：與 job.rs 相同（PNG 先無損 -z 9；有損 q50～100 以 -m 6 二分；近無損 95、90）。
//! - fastN：二分搜尋改用 -m N（保留 sharp_yuv），找到的品質再用 -m 6 編一次並驗證，未達 40 dB 就往上一級。
//! - fastN_nj：同 fastN，但 JPG 不試近無損。
//! - fastN_nj_z6：再把 PNG 無損改成 -z 6。
//!
//! 另外量 AVIF 固定參數（預設關閉）：速度 3/4（現行）與 6。
//!
//! 用法：cargo run --release --example probe_speed -- [--avif] 圖1.png 圖2.jpg ...

use std::path::PathBuf;
use std::time::Instant;

use cpwebp_desktop_lib::encoders::{avif, webp};
use cpwebp_desktop_lib::metrics::psnr_rgba;
use cpwebp_desktop_lib::select::{Candidate, Picker, Selection, bisect_into};
use cpwebp_desktop_lib::source::{self, SourceImage};
use libwebp_sys as sys;

/// 有損編碼，可指定 method（不嵌 ICC，只供搜尋）。
fn lossy_with_method(src: &SourceImage, quality: f32, method: i32) -> Result<Vec<u8>, String> {
    let mut config = sys::WebPConfig::new().map_err(|_| "config")?;
    config.quality = quality;
    config.method = method;
    config.use_sharp_yuv = 1;
    let mut picture = sys::WebPPicture::new().map_err(|_| "picture")?;
    picture.use_argb = 1;
    picture.width = src.width as i32;
    picture.height = src.height as i32;
    let mut writer = std::mem::MaybeUninit::<sys::WebPMemoryWriter>::uninit();
    unsafe { sys::WebPMemoryWriterInit(writer.as_mut_ptr()) };
    let mut writer = unsafe { writer.assume_init() };
    let r = unsafe {
        if sys::WebPPictureImportRGBA(&mut picture, src.rgba.as_ptr(), (src.width * 4) as i32) == 0
        {
            Err("import".to_string())
        } else {
            picture.writer = Some(sys::WebPMemoryWrite);
            picture.custom_ptr = (&mut writer as *mut sys::WebPMemoryWriter).cast();
            if sys::WebPEncode(&config, &mut picture) == 0 {
                Err("encode".to_string())
            } else {
                Ok(std::slice::from_raw_parts(writer.mem, writer.size).to_vec())
            }
        }
    };
    unsafe {
        sys::WebPPictureFree(&mut picture);
        sys::WebPMemoryWriterClear(&mut writer);
    }
    r
}

fn cand(src: &SourceImage, name: String, data: Vec<u8>) -> Result<Candidate, String> {
    let (_, _, px) = webp::decode_rgba(&data)?;
    Ok(Candidate::new(name, data, psnr_rgba(&src.rgba, &px)?))
}

fn run_trial(src: &SourceImage, t: webp::Trial) -> Result<Candidate, String> {
    let data = webp::encode(src, t.params)?;
    cand(src, t.name, data)
}

#[derive(Clone, Copy)]
struct Opt {
    /// None = 現行（-m 6 直接搜尋）；Some(m) = 用 -m m 搜尋再以 -m 6 定稿。
    search_method: Option<i32>,
    near_for_jpg: bool,
    lossless_z: i32,
}

fn webp_flow(src: &SourceImage, orig: u64, is_png: bool, o: Opt, n: &mut usize) -> Selection {
    // 取 PNG 的計畫只為拿到有損級距與近無損清單；是否試近無損、無損等級由 `o` 決定
    let plan = webp::search_plan(true, webp::LosslessEffort::Smallest);
    let mut picker = Picker::new(orig, true);
    if is_png {
        *n += 1;
        let t = webp::Trial {
            name: format!("lossless_z{}", o.lossless_z),
            params: webp::WebpParams::LosslessPreset {
                level: o.lossless_z,
            },
        };
        match run_trial(src, t) {
            Ok(c) if (c.data.len() as u64) < orig && c.tier == 40 => return Selection::Smaller(c),
            r => picker.take(r),
        }
    }
    match o.search_method {
        None => {
            bisect_into(&mut picker, &plan.lossy, |q, _| {
                *n += 1;
                Some(run_trial(src, webp::lossy_trial(q)))
            });
        }
        Some(m) => {
            // 粗搜：結果只用來找品質，不進 picker（定稿一律 -m 6）
            let mut scratch = Picker::new(orig, true);
            let mut best_q: Option<i32> = None;
            bisect_into(&mut scratch, &plan.lossy, |q, _| {
                *n += 1;
                let r =
                    lossy_with_method(src, q as f32, m).and_then(|d| cand(src, format!("s{q}"), d));
                if matches!(&r, Ok(c) if c.tier == 40) {
                    best_q = Some(best_q.map_or(q, |b: i32| b.min(q)));
                }
                Some(r)
            });
            if let Some(mut q) = best_q {
                loop {
                    *n += 1;
                    let r = run_trial(src, webp::lossy_trial(q));
                    let ok = matches!(&r, Ok(c) if c.tier == 40);
                    picker.take(r);
                    if ok || q >= webp::LOSSY_MAX_QUALITY {
                        break;
                    }
                    q += 1;
                }
            }
        }
    }
    // near_for_jpg：JPG 也一律試近無損（舊流程）；否則同 job.rs，只在沒有達標結果時補跑
    if plan.near_always || o.near_for_jpg || !picker.has_smaller() {
        bisect_into(&mut picker, &plan.near, |l, _| {
            *n += 1;
            Some(run_trial(src, webp::near_trial(l)))
        });
    }
    picker.finish()
}

fn show(s: &Selection) -> (String, u64, f64) {
    let v = |c: &Candidate| match c.psnr {
        cpwebp_desktop_lib::metrics::Psnr::Db(v) => v,
        _ => 99.0,
    };
    match s {
        Selection::Smaller(c) | Selection::Larger(c) => {
            (c.trial.clone(), c.data.len() as u64, v(c))
        }
        Selection::BelowFloor(c) => (format!("未達:{}", c.trial), 0, v(c)),
        _ => ("失敗".into(), 0, 0.0),
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let with_avif = args.iter().any(|a| a == "--avif");
    args.retain(|a| a != "--avif");
    let files: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();

    let opts: Vec<(&str, Opt)> = vec![
        (
            "cur",
            Opt {
                search_method: None,
                near_for_jpg: true,
                lossless_z: 9,
            },
        ),
        (
            "fast4",
            Opt {
                search_method: Some(4),
                near_for_jpg: true,
                lossless_z: 9,
            },
        ),
        (
            "fast2",
            Opt {
                search_method: Some(2),
                near_for_jpg: true,
                lossless_z: 9,
            },
        ),
        (
            "fast4_nj",
            Opt {
                search_method: Some(4),
                near_for_jpg: false,
                lossless_z: 9,
            },
        ),
        (
            "fast4_nj_z6",
            Opt {
                search_method: Some(4),
                near_for_jpg: false,
                lossless_z: 6,
            },
        ),
    ];
    // 每種做法：(總 ms, 總 B, 總編碼次數, 最低 PSNR, 未達張數)
    let mut tot = vec![(0u128, 0u64, 0usize, f64::INFINITY, 0usize); opts.len()];
    let mut orig_sum = 0u64;
    println!("圖\t原圖B\t做法\t採用\tB\tPSNR\t次數\tms");
    for f in &files {
        let src = source::load(f).unwrap();
        let orig = std::fs::metadata(f).unwrap().len();
        orig_sum += orig;
        let is_png = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
        let name = f.file_name().unwrap().to_string_lossy();
        for (k, (label, o)) in opts.iter().enumerate() {
            let mut n = 0;
            let t = Instant::now();
            let s = webp_flow(&src, orig, is_png, *o, &mut n);
            let ms = t.elapsed().as_millis();
            let (trial, b, p) = show(&s);
            println!("{name}\t{orig}\t{label}\t{trial}\t{b}\t{p:.2}\t{n}\t{ms}");
            let e = &mut tot[k];
            e.0 += ms;
            e.1 += if b > 0 { b } else { orig };
            e.2 += n;
            e.3 = e.3.min(p);
            e.4 += (b == 0) as usize;
        }
        if with_avif {
            let base = avif::script_params(is_png);
            let jpeg = (!is_png).then(|| std::fs::read(f).unwrap());
            let yuv = avif::resolve_yuv(base.yuv, &src, jpeg.as_deref());
            for speed in [base.speed, 6] {
                let p = avif::AvifParams { speed, ..base };
                let t = Instant::now();
                let data = avif::encode(&src, p, yuv, 1).unwrap();
                let ms = t.elapsed().as_millis();
                let (_, _, px) = avif::decode_rgba(&data).unwrap();
                let psnr = psnr_rgba(&src.rgba, &px).unwrap();
                println!(
                    "{name}\t{orig}\tavif_s{speed}\t-\t{}\t{psnr}\t1\t{ms}",
                    data.len()
                );
            }
        }
    }
    println!(
        "\n== WebP 合計（{} 張，原圖 {orig_sum} B；未達者以原圖體積計） ==",
        files.len()
    );
    println!("做法\t總ms\t相對cur\t總B\t體積差\t編碼次數\t最低PSNR\t未達");
    let (cur_ms, cur_b) = (tot[0].0.max(1), tot[0].1.max(1));
    for ((label, _), e) in opts.iter().zip(&tot) {
        println!(
            "{label}\t{}\t{:.0}%\t{}\t{:+.2}%\t{}\t{:.2}\t{}",
            e.0,
            e.0 as f64 / cur_ms as f64 * 100.0,
            e.1,
            (e.1 as f64 - cur_b as f64) / cur_b as f64 * 100.0,
            e.2,
            e.3,
            e.4
        );
    }
}
