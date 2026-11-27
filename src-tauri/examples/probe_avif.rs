//! M1.5 驗證：每張圖用 convert_to_webp.sh 的固定參數編 AVIF，與 avifenc 並排比較。
//! 用法：cargo run --release --example probe_avif -- 圖1.png 圖2.jpg ...
//!
//! 兩邊的 PSNR 都用本程式的 AVIF 解碼器解回 RGBA、與同一份原圖像素比對，分數才可比。
//! avifenc 跑兩次：照腳本原樣（會帶 ICC／EXIF／XMP），以及忽略中繼資料（與桌面版條件相同）。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use cpwebp_desktop_lib::encoders::avif::{decode_rgba, encode, resolve_yuv, script_params};
use cpwebp_desktop_lib::metrics::{Psnr, psnr_rgba, tier};
use cpwebp_desktop_lib::source::{self, SourceImage};

fn main() {
    let files: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    if files.is_empty() {
        eprintln!("用法：probe_avif <圖檔>...");
        std::process::exit(2);
    }
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let tmp = std::env::temp_dir().join(format!("cpwebp-probe-avif-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    println!("執行緒：{threads}（avifenc 用 -j all）");
    println!(
        "{:<28} {:>9} | {:>9} {:>7} {:>4} {:>7} | {:>9} {:>7} {:>7} {:>8} | {:>9} {:>7}",
        "圖",
        "原圖 B",
        "rust B",
        "psnr",
        "tier",
        "ms",
        "avifenc B",
        "psnr",
        "ms",
        "差 B",
        "無中繼 B",
        "差 B"
    );

    for path in &files {
        let orig = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let src = match source::load(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{e}");
                continue;
            }
        };
        let is_png = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("png"));
        let params = script_params(is_png);
        let raw = std::fs::read(path).unwrap();
        let yuv = resolve_yuv(params.yuv, &src, (!is_png).then_some(raw.as_slice()));

        let t = Instant::now();
        let data = match encode(&src, params, yuv, threads) {
            Ok(d) => d,
            Err(e) => {
                println!("{} 失敗：{e}", path.display());
                continue;
            }
        };
        let ms = t.elapsed().as_millis();
        let p = score(&src, &data).unwrap();

        let args = params.avifenc_args();
        let (full, full_ms) = avifenc(path, &args, &[], &tmp);
        let (bare, _) = avifenc(
            path,
            &args,
            &["--ignore-icc", "--ignore-exif", "--ignore-xmp"],
            &tmp,
        );
        let full_p = full
            .as_ref()
            .and_then(|d| score(&src, d).ok())
            .map(|p| p.to_string())
            .unwrap_or_default();
        let diff = |o: &Option<Vec<u8>>| {
            o.as_ref()
                .map(|d| format!("{:+}", data.len() as i64 - d.len() as i64))
                .unwrap_or_default()
        };
        let name = path.file_name().unwrap().to_string_lossy();
        println!(
            "{:<28} {:>9} | {:>9} {:>7} {:>4} {:>7} | {:>9} {:>7} {:>7} {:>8} | {:>9} {:>7}",
            format!("{name} ({}×{} {})", src.width, src.height, params.name(yuv)),
            orig,
            data.len(),
            p.to_string(),
            tier(p),
            ms,
            full.as_ref()
                .map(|d| d.len().to_string())
                .unwrap_or("—".into()),
            full_p,
            full_ms,
            diff(&full),
            bare.as_ref()
                .map(|d| d.len().to_string())
                .unwrap_or("—".into()),
            diff(&bare),
        );
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

fn score(src: &SourceImage, data: &[u8]) -> Result<Psnr, String> {
    let (_, _, px) = decode_rgba(data)?;
    psnr_rgba(&src.rgba, &px)
}

/// 跑 avifenc，回傳（輸出位元組、耗時 ms）。
fn avifenc(input: &Path, args: &[String], extra: &[&str], tmp: &Path) -> (Option<Vec<u8>>, u128) {
    let out = tmp.join("out.avif");
    let _ = std::fs::remove_file(&out);
    let t = Instant::now();
    let res = Command::new("avifenc")
        .args(["-j", "all"])
        .args(args)
        .args(extra)
        .arg(input)
        .arg(&out)
        .output();
    let ms = t.elapsed().as_millis();
    match res {
        Ok(r) if r.status.success() => (std::fs::read(&out).ok(), ms),
        Ok(r) => {
            eprintln!(
                "avifenc 失敗：{}",
                String::from_utf8_lossy(&r.stderr).trim()
            );
            (None, ms)
        }
        Err(_) => (None, 0),
    }
}
