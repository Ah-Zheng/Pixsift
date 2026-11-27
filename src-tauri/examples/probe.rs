//! M0 驗證：對每張圖跑 cpwebp.sh 的試轉清單，並與 cwebp 同參數的結果並排比較。
//! 用法：cargo run --release --example probe -- [--no-cwebp] 圖1.png 圖2.jpg ...

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use cpwebp_desktop_lib::encoders::webp::{decode_rgba, encode, script_trials};
use cpwebp_desktop_lib::metrics::{psnr_rgba, tier};
use cpwebp_desktop_lib::source;

fn main() {
    let mut use_cwebp = true;
    let mut files = Vec::new();
    for a in std::env::args().skip(1) {
        if a == "--no-cwebp" {
            use_cwebp = false
        } else {
            files.push(PathBuf::from(a))
        }
    }
    if files.is_empty() {
        eprintln!("用法：probe [--no-cwebp] <圖檔>...");
        std::process::exit(2);
    }
    let tmp = std::env::temp_dir().join(format!("cpwebp-probe-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();

    for path in &files {
        let orig = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let t0 = Instant::now();
        let src = match source::load(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{e}");
                continue;
            }
        };
        println!(
            "\n== {}  {}×{}  alpha={}  原圖 {} B  解碼 {:?}",
            path.display(),
            src.width,
            src.height,
            src.has_alpha,
            orig,
            t0.elapsed()
        );
        println!(
            "{:<10} {:>10} {:>8} {:>4} {:>9} | {:>10} {:>8} {:>9} | {:>7}",
            "trial", "rust B", "psnr", "tier", "rust ms", "cwebp B", "Total", "cwebp ms", "差 B"
        );
        let is_png = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("png"));
        for trial in script_trials(is_png) {
            let t = Instant::now();
            let data = match encode(&src, trial.params) {
                Ok(d) => d,
                Err(e) => {
                    println!("{:<10} 失敗：{e}", trial.name);
                    continue;
                }
            };
            let ms = t.elapsed().as_millis();
            let (_, _, px) = decode_rgba(&data).unwrap();
            let p = psnr_rgba(&src.rgba, &px).unwrap();
            let (cb, ct, cms) = if use_cwebp {
                cwebp(path, &trial.params.cwebp_args(), &tmp)
            } else {
                (None, String::new(), 0)
            };
            let diff = cb
                .map(|c| format!("{:+}", data.len() as i64 - c as i64))
                .unwrap_or_default();
            println!(
                "{:<10} {:>10} {:>8} {:>4} {:>9} | {:>10} {:>8} {:>9} | {:>7}",
                trial.name,
                data.len(),
                p.to_string(),
                tier(p),
                ms,
                cb.map(|c| c.to_string()).unwrap_or_default(),
                ct,
                cms,
                diff
            );
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 用 cwebp 跑同一組參數，回傳（體積、PSNR Total、耗時 ms）。
fn cwebp(input: &Path, args: &[String], tmp: &Path) -> (Option<u64>, String, u128) {
    let out = tmp.join("out.webp");
    let t = Instant::now();
    let res = Command::new("cwebp")
        .args(args)
        .arg("-print_psnr")
        .arg(input)
        .arg("-o")
        .arg(&out)
        .output();
    let ms = t.elapsed().as_millis();
    let Ok(res) = res else {
        return (None, "無 cwebp".into(), 0);
    };
    let text =
        String::from_utf8_lossy(&res.stderr).to_string() + &String::from_utf8_lossy(&res.stdout);
    let total = text
        .split("Total:")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .unwrap_or("?")
        .to_string();
    let size = std::fs::metadata(&out).ok().map(|m| m.len());
    (size, total, ms)
}
