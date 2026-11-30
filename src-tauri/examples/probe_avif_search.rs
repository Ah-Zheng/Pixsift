//! AVIF 品質搜尋實測：每張圖跑固定參數與品質搜尋（50 到 95），比較體積、PSNR、編碼次數與耗時。
//! 用法：cargo run --release --example probe_avif_search -- 圖1.png 圖2.jpg ...

use std::path::PathBuf;
use std::time::Instant;

use cpwebp_desktop_lib::encoders::avif::{
    AvifParams, decode_rgba, encode, resolve_yuv, script_params, search_levels,
};
use cpwebp_desktop_lib::metrics::psnr_rgba;
use cpwebp_desktop_lib::select::{Candidate, Selection, bisect, select};
use cpwebp_desktop_lib::source;

fn main() {
    let files: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    if files.is_empty() {
        eprintln!("用法：probe_avif_search <圖檔>...");
        std::process::exit(2);
    }
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let levels = search_levels(50, 95).unwrap();
    println!(
        "{:<24} {:>8} | {:>16} {:>8} {:>6} {:>6} | {:>16} {:>8} {:>6} {:>6} {:>3}",
        "圖", "原圖 B", "固定", "B", "psnr", "ms", "搜尋", "B", "psnr", "ms", "次"
    );
    for f in &files {
        let src = source::load(f).unwrap();
        let orig = std::fs::metadata(f).unwrap().len();
        let is_png = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
        let params = script_params(is_png);
        let jpeg = (!is_png).then(|| std::fs::read(f).unwrap());
        let yuv = resolve_yuv(params.yuv, &src, jpeg.as_deref());
        let run = |p: AvifParams| {
            let data = encode(&src, p, yuv, threads)?;
            let (_, _, px) = decode_rgba(&data)?;
            Ok(Candidate::new(
                p.name(yuv),
                data,
                psnr_rgba(&src.rgba, &px)?,
            ))
        };
        let show = |s: &Selection| match s {
            Selection::Smaller(c) | Selection::Larger(c) => {
                (c.trial.clone(), c.data.len(), c.psnr.to_string())
            }
            _ => ("失敗".into(), 0, "-".into()),
        };

        let t = Instant::now();
        let fixed = select(orig, false, [params], |p| Some(run(p)));
        let fixed_ms = t.elapsed().as_millis();
        let mut count = 0;
        let t = Instant::now();
        let search = bisect(orig, false, &levels, |q, _| {
            count += 1;
            Some(run(AvifParams {
                quality: q,
                ..params
            }))
        });
        let search_ms = t.elapsed().as_millis();
        let (fa, fb, fp) = show(&fixed);
        let (sa, sb, sp) = show(&search);
        let name = f.file_name().unwrap().to_string_lossy();
        println!(
            "{name:<24} {orig:>8} | {fa:>16} {fb:>8} {fp:>6} {fixed_ms:>6} | {sa:>16} {sb:>8} {sp:>6} {search_ms:>6} {count:>3}"
        );
    }
}
