//! 导出到 Godot：一张 atlas.png、它的 `.import`、以及每张 sprite 的 AtlasTexture 资源。
//!
//! `.import` 只写我们关心的导入参数，Godot 首次扫描时会补上 remap/deps/uid
//! （已用 Godot 4.7 实测）。
//!
//! 打包用逐行排列（shelf packing），每张 sprite 的 region 就是它自己的尺寸，
//! 所以 32/64/128 混在一起也能塞进同一张图。

use std::path::{Path, PathBuf};

use image::{Rgba, RgbaImage};

/// 导出目录名。放在 Godot 工程根下，避免污染工程根目录。
pub const FOLDER: &str = "justanimate";
pub const ATLAS: &str = "atlas.png";
/// atlas 的目标宽度，超过就换行
const ATLAS_WIDTH: u32 = 512;

/// 像素画要的导入参数：无损、不生成 mipmap、不动 alpha 边缘、不自动转 VRAM 压缩。
const IMPORT_PARAMS: &str = "\
[params]

compress/mode=0
mipmaps/generate=false
process/fix_alpha_border=false
detect_3d/compress_to=0
";

pub struct Item {
    /// 资源文件名（不含扩展名），例如 "a_rusty_water_can_64"
    pub name: String,
    pub image: RgbaImage,
}

pub struct ExportSummary {
    pub dir: PathBuf,
    pub atlas: PathBuf,
    pub width: u32,
    pub height: u32,
    pub resources: Vec<PathBuf>,
}

/// 把 sprite 打包成一张 atlas，连同 `.import` 和 `.tres` 写进 `target/justanimate/`。
///
/// `target` 是 Godot 工程根目录：`.tres` 里的资源路径按 `res://justanimate/...` 写。
pub fn write_project(target: &Path, items: &[Item]) -> Result<ExportSummary, String> {
    if items.is_empty() {
        return Err("没有可导出的素材".to_string());
    }

    // 逐行排列：放不下就换行，行高取该行最高的那张
    let mut places = Vec::with_capacity(items.len());
    let (mut x, mut y, mut row_h, mut used_w) = (0u32, 0u32, 0u32, 0u32);
    for item in items {
        let (w, h) = item.image.dimensions();
        if x > 0 && x + w > ATLAS_WIDTH {
            used_w = used_w.max(x);
            x = 0;
            y += row_h;
            row_h = 0;
        }
        places.push((x, y, w, h));
        x += w;
        row_h = row_h.max(h);
    }
    used_w = used_w.max(x);
    let width = used_w.max(1);
    let height = (y + row_h).max(1);

    let mut atlas = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
    let dir = target.join(FOLDER);
    let items_dir = dir.join("items");
    std::fs::create_dir_all(&items_dir).map_err(|e| format!("建目录 {} 失败：{e}", items_dir.display()))?;

    let mut resources = Vec::with_capacity(items.len());
    for (item, (px, py, w, h)) in items.iter().zip(&places) {
        for (ix, iy, pixel) in item.image.enumerate_pixels() {
            atlas.put_pixel(px + ix, py + iy, *pixel);
        }
        let tres = items_dir.join(format!("{}.tres", item.name));
        std::fs::write(&tres, atlas_texture(*px, *py, *w, *h))
            .map_err(|e| format!("写 {} 失败：{e}", tres.display()))?;
        resources.push(tres);
    }

    let atlas_path = dir.join(ATLAS);
    atlas.save(&atlas_path).map_err(|e| format!("写 {} 失败：{e}", atlas_path.display()))?;
    std::fs::write(dir.join(format!("{ATLAS}.import")), IMPORT_PARAMS)
        .map_err(|e| format!("写 .import 失败：{e}"))?;

    Ok(ExportSummary { dir, atlas: atlas_path, width, height, resources })
}

/// `AtlasTexture` 资源。region 是该 sprite 在 atlas 里的像素矩形。
fn atlas_texture(x: u32, y: u32, w: u32, h: u32) -> String {
    format!(
        "[gd_resource type=\"AtlasTexture\" load_steps=2 format=3]\n\
         \n\
         [ext_resource type=\"Texture2D\" path=\"res://{FOLDER}/{ATLAS}\" id=\"1_atlas\"]\n\
         \n\
         [resource]\n\
         \n\
         atlas = ExtResource(\"1_atlas\")\n\
         region = Rect2({x}, {y}, {w}, {h})\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(size: u32, color: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(size, size, Rgba(color))
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("justanimate-export-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn packs_into_rows_and_writes_resources() {
        let dir = temp_dir("pack");
        let items: Vec<Item> = (0..5)
            .map(|i| Item { name: format!("item_{i}"), image: sprite(64, [i as u8 * 10, 0, 0, 255]) })
            .collect();

        let out = write_project(&dir, &items).unwrap();
        // 512 宽能放 8 个 64，所以 5 个排成一行
        assert_eq!((out.width, out.height), (320, 64));
        assert_eq!(out.resources.len(), 5);
        assert!(out.atlas.exists());
        assert!(dir.join("justanimate/atlas.png.import").exists());

        let tres = std::fs::read_to_string(&out.resources[3]).unwrap();
        assert!(tres.contains("region = Rect2(192, 0, 64, 64)"), "{tres}");
        assert!(tres.contains("res://justanimate/atlas.png"));

        let atlas = image::open(&out.atlas).unwrap().to_rgba8();
        assert_eq!(atlas.get_pixel(192, 0)[0], 30, "第 4 张的颜色要在对应位置");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mixed_sizes_wrap_and_keep_exact_regions() {
        let dir = temp_dir("mixed");
        let items = vec![
            Item { name: "big_128".into(), image: sprite(128, [1, 0, 0, 255]) },
            Item { name: "small_32".into(), image: sprite(32, [2, 0, 0, 255]) },
            Item { name: "mid_64".into(), image: sprite(64, [3, 0, 0, 255]) },
            Item { name: "mid2_64".into(), image: sprite(64, [4, 0, 0, 255]) },
            Item { name: "last_64".into(), image: sprite(64, [5, 0, 0, 255]) },
        ];
        let out = write_project(&dir, &items).unwrap();
        // 128+32+64+64 = 288，再加 64 会到 352 仍 < 512，所以全在一行
        assert_eq!(out.height, 128, "行高取最高的 128");
        assert_eq!(out.width, 352);

        let last = std::fs::read_to_string(&out.resources[4]).unwrap();
        assert!(last.contains("region = Rect2(288, 0, 64, 64)"), "{last}");
        let small = std::fs::read_to_string(&out.resources[1]).unwrap();
        assert!(small.contains("region = Rect2(128, 0, 32, 32)"), "{small}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wraps_when_the_row_is_full() {
        let dir = temp_dir("wrap");
        let items: Vec<Item> = (0..9)
            .map(|i| Item { name: format!("s{i}"), image: sprite(64, [9, 0, 0, 255]) })
            .collect();
        let out = write_project(&dir, &items).unwrap();
        assert_eq!((out.width, out.height), (512, 128), "8 个一行，第 9 个换行");
        let ninth = std::fs::read_to_string(&out.resources[8]).unwrap();
        assert!(ninth.contains("region = Rect2(0, 64, 64, 64)"), "{ninth}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_selection_is_an_error() {
        let dir = temp_dir("empty");
        assert!(write_project(&dir, &[]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
