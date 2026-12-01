//! ja-frames：把一组同尺寸的渲染帧对齐、量化，拼成一张横条图。
//!
//! 用法:
//!   ja-frames walk_strip.png frame0.png frame1.png ... [--size 64] [--margin 2]
//!   ja-frames walk_strip.png frames/ --size 64        # 目录里的 png 按名字排序

use std::path::PathBuf;
use std::process::ExitCode;

use justanimate_pixel as pixel;

fn main() -> ExitCode {
    let mut out: Option<PathBuf> = None;
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut size = 64u32;
    let mut margin = 2u32;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--size" => size = args.next().and_then(|v| v.parse().ok()).unwrap_or(size),
            "--margin" => margin = args.next().and_then(|v| v.parse().ok()).unwrap_or(margin),
            "-h" | "--help" => {
                println!("usage: ja-frames <out.png> <frames...> [--size 64] [--margin 2]");
                return ExitCode::SUCCESS;
            }
            other => {
                let path = PathBuf::from(other);
                if out.is_none() {
                    out = Some(path);
                } else if path.is_dir() {
                    let mut found: Vec<PathBuf> = std::fs::read_dir(&path)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| p.extension().is_some_and(|e| e == "png"))
                        .collect();
                    found.sort();
                    inputs.extend(found);
                } else {
                    inputs.push(path);
                }
            }
        }
    }

    let Some(out) = out else {
        eprintln!("usage: ja-frames <out.png> <frames...> [--size 64] [--margin 2]");
        return ExitCode::FAILURE;
    };
    if inputs.is_empty() {
        eprintln!("没有输入帧");
        return ExitCode::FAILURE;
    }

    let mut frames = Vec::with_capacity(inputs.len());
    for path in &inputs {
        match image::open(path) {
            Ok(img) => frames.push(img.to_rgba8()),
            Err(e) => {
                eprintln!("读不了 {}: {e}", path.display());
                return ExitCode::FAILURE;
            }
        }
    }

    let aligned = pixel::align_frames(&frames, size, margin);
    let sheet = pixel::strip(&aligned);
    if let Err(e) = sheet.save(&out) {
        eprintln!("写不了 {}: {e}", out.display());
        return ExitCode::FAILURE;
    }
    println!(
        "{} 帧 → {}（{}×{}）",
        aligned.len(),
        out.display(),
        sheet.width(),
        sheet.height()
    );
    ExitCode::SUCCESS
}
