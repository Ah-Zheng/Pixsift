//! 細搜尋實測：同一批圖比較舊、新挑選方式的體積、PSNR、編碼次數與耗時（畫質下限 40 dB 皆開啟）。
//! - WebP：舊 = 腳本固定 q80～q100 加近無損；新 = 整數品質二分搜尋（`search_plan`）。
//! - AVIF（加 `--avif`）：品質搜尋 50 到 95，舊 = 每 5 一級；新 = 每 1 一級。
//!
//! 用法：cargo run --release --example probe_fine_search -- [--avif] 圖1.png 圖2.jpg ...

use std::path::PathBuf;
use std::time::Instant;

use cpwebp_desktop_lib::encoders::{avif, webp};
use cpwebp_desktop_lib::metrics::psnr_rgba;
use cpwebp_desktop_lib::select::{Candidate, Picker, Selection, bisect, bisect_into};
use cpwebp_desktop_lib::source::{self, SourceImage};

fn webp_run(src: &SourceImage, t: webp::Trial) -> Result<Candidate, String> {
    let data = webp::encode(src, t.params)?;
    let (_, _, px) = webp::decode_rgba(&data)?;
    Ok(Candidate::new(t.name, data, psnr_rgba(&src.rgba, &px)?))
}

/// 舊：腳本的固定試轉；PNG 無損比原圖小且到 40 dB 就直接用。
fn webp_old(src: &SourceImage, orig: u64, is_png: bool, n: &mut usize) -> Selection {
    let mut picker = Picker::new(orig, true);
    for t in webp::script_trials(is_png) {
        let lossless = matches!(t.params, webp::WebpParams::LosslessPreset { .. });
        *n += 1;
        match webp_run(src, t) {
            Ok(c) if lossless && (c.data.len() as u64) < orig && c.tier == 40 => {
                return Selection::Smaller(c);
            }
            r => picker.take(r),
        }
    }
    picker.finish()
}

/// 新：與 job.rs 的 WebP 流程相同。
fn webp_new(src: &SourceImage, orig: u64, is_png: bool, n: &mut usize) -> Selection {
    let plan = webp::search_plan(is_png, webp::LosslessEffort::Smallest);
    let mut picker = Picker::new(orig, true);
    if let Some(t) = plan.lossless {
        *n += 1;
        match webp_run(src, t) {
            Ok(c) if (c.data.len() as u64) < orig && c.tier == 40 => return Selection::Smaller(c),
            r => picker.take(r),
        }
    }
    bisect_into(&mut picker, &plan.lossy, |q, _| {
        *n += 1;
        Some(webp_run(src, webp::lossy_trial(q)))
    });
    if plan.near_always || !picker.has_smaller() {
        bisect_into(&mut picker, &plan.near, |l, _| {
            *n += 1;
            Some(webp_run(src, webp::near_trial(l)))
        });
    }
    picker.finish()
}

fn avif_search(
    src: &SourceImage,
    f: &PathBuf,
    orig: u64,
    is_png: bool,
    step: usize,
    n: &mut usize,
) -> Selection {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let params = avif::script_params(is_png);
    let jpeg = (!is_png).then(|| std::fs::read(f).unwrap());
    let yuv = avif::resolve_yuv(params.yuv, src, jpeg.as_deref());
    let mut levels: Vec<i32> = (50..=95).step_by(step).collect();
    if levels.last() != Some(&95) {
        levels.push(95);
    }
    bisect(orig, true, &levels, |quality, _| {
        *n += 1;
        let p = avif::AvifParams { quality, ..params };
        Some((|| {
            let data = avif::encode(src, p, yuv, threads)?;
            let (_, _, px) = avif::decode_rgba(&data)?;
            Ok(Candidate::new(
                p.name(yuv),
                data,
                psnr_rgba(&src.rgba, &px)?,
            ))
        })())
    })
}

type Strategy<'a> = Box<dyn Fn(&mut usize) -> Selection + 'a>;

fn show(s: &Selection) -> (String, u64, String) {
    match s {
        Selection::Smaller(c) | Selection::Larger(c) => {
            (c.trial.clone(), c.data.len() as u64, c.psnr.to_string())
        }
        Selection::BelowFloor(c) => (format!("未達:{}", c.trial), 0, c.psnr.to_string()),
        _ => ("失敗".into(), 0, "-".into()),
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let with_avif = args.iter().any(|a| a == "--avif");
    args.retain(|a| a != "--avif");
    let files: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();
    if files.is_empty() {
        eprintln!("用法：probe_fine_search [--avif] <圖檔>...");
        std::process::exit(2);
    }
    let (mut sum_old, mut sum_new) = (0u64, 0u64);
    println!(
        "格式\t圖\t原圖B\t舊參數\t舊B\t舊psnr\t舊次\t舊ms\t新參數\t新B\t新psnr\t新次\t新ms\t差%"
    );
    for (i, f) in files.iter().enumerate() {
        let src = source::load(f).unwrap();
        let orig = std::fs::metadata(f).unwrap().len();
        let is_png = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
        let label = format!("{}#{}", if is_png { "PNG" } else { "JPG" }, i + 1);
        let mut rows: Vec<(&str, Strategy, Strategy)> = vec![(
            "WebP",
            Box::new(|n: &mut usize| webp_old(&src, orig, is_png, n)),
            Box::new(|n: &mut usize| webp_new(&src, orig, is_png, n)),
        )];
        if with_avif {
            rows.push((
                "AVIF",
                Box::new(|n: &mut usize| avif_search(&src, f, orig, is_png, 5, n)),
                Box::new(|n: &mut usize| avif_search(&src, f, orig, is_png, 1, n)),
            ));
        }
        for (fmt, old, new) in rows {
            let (mut on, mut nn) = (0, 0);
            let t = Instant::now();
            let o = old(&mut on);
            let oms = t.elapsed().as_millis();
            let t = Instant::now();
            let nw = new(&mut nn);
            let nms = t.elapsed().as_millis();
            let (oa, ob, op) = show(&o);
            let (na, nb, np) = show(&nw);
            if fmt == "WebP" {
                sum_old += ob;
                sum_new += nb;
            }
            let diff = if ob > 0 {
                (nb as f64 - ob as f64) / ob as f64 * 100.0
            } else {
                0.0
            };
            println!(
                "{fmt}\t{label}\t{orig}\t{oa}\t{ob}\t{op}\t{on}\t{oms}\t{na}\t{nb}\t{np}\t{nn}\t{nms}\t{diff:.1}"
            );
        }
    }
    println!(
        "WebP 合計\t舊 {sum_old}\t新 {sum_new}\t差 {:.1}%",
        (sum_new as f64 - sum_old as f64) / sum_old.max(1) as f64 * 100.0
    );
}
