//! ja-pixel：把 AI 出的单物件图变成可用 sprite。
//!
//! 用法:
//!   ja-pixel output/x.png --sizes 32,64
//!   ja-pixel output/x.png --tolerance 40 --margin 2

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use justanimate_pixel as pixel;

fn main() -> ExitCode {
    let mut src: Option<PathBuf> = None;
    let mut sizes = vec![64u32];
    let mut tolerance = 45u8;
    let mut margin = 1u32;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--sizes" => {
                let v = args.next().unwrap_or_default();
                sizes = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
            }
            "--tolerance" => tolerance = args.next().and_then(|v| v.parse().ok()).unwrap_or(tolerance),
            "--margin" => margin = args.next().and_then(|v| v.parse().ok()).unwrap_or(margin),
            "-h" | "--help" => {
                println!("usage: ja-pixel <src.png> [--sizes 32,64] [--tolerance 45] [--margin 1]");
                return ExitCode::SUCCESS;
            }
            other => src = Some(PathBuf::from(other)),
        }
    }

    let Some(src) = src else {
        eprintln!("usage: ja-pixel <src.png> [--sizes 32,64] [--tolerance 45] [--margin 1]");
        return ExitCode::FAILURE;
    };

    let img = match image::open(&src) {
        Ok(i) => i.to_rgba8(),
        Err(e) => {
            eprintln!("读不了 {}: {e}", src.display());
            return ExitCode::FAILURE;
        }
    };

    let (prepared, m) = pixel::prepare(&img, tolerance, margin);
    println!(
        "purity {:.2}  cov {:.2}  inst {}  dropped {}  score {:.2}",
        m.purity,
        m.bbox_cov,
        m.instances,
        m.dropped,
        pixel::score(&m)
    );

    for size in sizes {
        let sprite = pixel::to_sprite(&prepared, size);
        let dst = output_path(&src, size);
        if let Err(e) = sprite.save(&dst) {
            eprintln!("写不了 {}: {e}", dst.display());
            return ExitCode::FAILURE;
        }
        println!("{}", dst.display());
    }
    ExitCode::SUCCESS
}

fn output_path(src: &Path, size: u32) -> PathBuf {
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    src.with_file_name(format!("{stem}_{size}.png"))
}
