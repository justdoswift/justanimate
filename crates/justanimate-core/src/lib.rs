//! 流水线编排。界面和 MCP 服务器共用这一层，避免两处各写一遍。

use std::path::{Path, PathBuf};

use image::RgbaImage;

pub use image;
pub use justanimate_engine::ComfyClient;
pub use justanimate_pixel::{Metrics, score};

/// 生成时的画布边长
pub const GEN_SIZE: u32 = 512;
/// 成品的边长
pub const SPRITE_SIZE: u32 = 64;
/// 默认一次出几个候选
pub const CANDIDATES: u32 = 4;

/// 一张处理好的候选。
pub struct Candidate {
    pub image: RgbaImage,
    pub metrics: Metrics,
    pub score: f32,
}

/// 素材库里的一个 sprite。
pub struct Sprite {
    /// 从文件名还原的显示名，例如 "a rusty water can"
    pub name: String,
    pub path: PathBuf,
}

/// 把一张原图变成成品 sprite。
pub fn sprite(raw: &RgbaImage) -> (RgbaImage, Metrics) {
    let (prepared, metrics) = justanimate_pixel::prepare(raw, 45, 1);
    (justanimate_pixel::to_sprite(&prepared, SPRITE_SIZE), metrics)
}

/// 出 `count` 个候选：调 ComfyUI 出图，再逐张处理打分。
pub fn generate_candidates(
    base_url: &str,
    subject: &str,
    count: u32,
    seed: u64,
) -> Result<Vec<Candidate>, String> {
    let raw = ComfyClient::new(base_url).generate(subject, seed, GEN_SIZE, count)?;
    let mut out = Vec::with_capacity(raw.len());
    for bytes in raw {
        let image = image::load_from_memory(&bytes)
            .map_err(|e| format!("解码生成的图失败：{e}"))?
            .to_rgba8();
        let (sprite, metrics) = sprite(&image);
        out.push(Candidate { image: sprite, metrics, score: justanimate_pixel::score(&metrics) });
    }
    Ok(out)
}

/// 扫描素材目录里的 `<name>_64.png`，按文件名排序。
pub fn list(dir: &Path) -> Vec<Sprite> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with("_64.png")))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| Sprite { name: display_name(&path), path })
        .collect()
}

/// 文件名里去掉尺寸后缀，得到导出用的 slug。
pub fn slug_of(path: &Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("sprite");
    stem.strip_suffix("_64").unwrap_or(stem).to_string()
}

fn display_name(path: &Path) -> String {
    slug_of(path).replace('_', " ")
}

/// 描述 → 文件名 slug。
pub fn slugify(subject: &str) -> String {
    let mut out: String = subject
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    while out.contains("__") {
        out = out.replace("__", "_");
    }
    out.trim_matches('_').chars().take(40).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_keeps_ascii_and_collapses_separators() {
        assert_eq!(slugify("A Rusty Water Can"), "a_rusty_water_can");
        assert_eq!(slugify("  tin can, of beans! "), "tin_can_of_beans");
    }

    #[test]
    fn list_returns_sorted_names_without_size_suffix() {
        let dir = std::env::temp_dir().join(format!("justanimate-core-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["b_thing_64.png", "a_thing_64.png", "ignored_32.png"] {
            image::RgbaImage::new(64, 64).save(dir.join(name)).unwrap();
        }
        let found = list(&dir);
        assert_eq!(found.len(), 2, "只认 *_64.png");
        assert_eq!(found[0].name, "a thing");
        assert_eq!(found[1].name, "b thing");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
