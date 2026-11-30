//! 导出到 Godot：一张 atlas.png、它的 `.import`、以及每张 sprite 的 AtlasTexture 资源。
//!
//! `.import` 只写我们关心的导入参数，Godot 首次扫描时会补上 remap/deps/uid
//! （已用 Godot 4.7 实测）。

use std::path::{Path, PathBuf};

use image::{Rgba, RgbaImage};

/// 导出目录名。放在 Godot 工程根下，避免污染工程根目录。
pub const FOLDER: &str = "justanimate";
pub const ATLAS: &str = "atlas.png";

/// 像素画要的导入参数：无损、不生成 mipmap、不动 alpha 边缘、不自动转 VRAM 压缩。
const IMPORT_PARAMS: &str = "\
[params]

compress/mode=0
mipmaps/generate=false
process/fix_alpha_border=false
detect_3d/compress_to=0
";

pub struct Item {
    /// 文件名用的 slug，例如 "a_rusty_water_can"
    pub name: String,
    pub image: RgbaImage,
}

pub struct ExportSummary {
    pub dir: PathBuf,
    pub atlas: PathBuf,
    pub width: u32,
    pub height: u32,
    pub cell: u32,
    pub resources: Vec<PathBuf>,
}

/// 把 sprite 打包成一张 atlas，连同 `.import` 和 `.tres` 写进 `target/justanimate/`。
///
/// `target` 是 Godot 工程根目录：`.tres` 里的资源路径按 `res://justanimate/...` 写。
pub fn write_project(target: &Path, items: &[Item], columns: usize) -> Result<ExportSummary, String> {
    if items.is_empty() {
        return Err("没有可导出的素材".to_string());
    }
    let cell = items
        .iter()
        .map(|i| i.image.width().max(i.image.height()))
        .max()
        .unwrap_or(64);
    let columns = if columns == 0 {
        (items.len() as f64).sqrt().ceil() as usize
    } else {
        columns
    };
    let columns = columns.max(1);
    let rows = items.len().div_ceil(columns);

    let mut atlas = RgbaImage::from_pixel(
        (columns as u32) * cell,
        (rows as u32) * cell,
        Rgba([0, 0, 0, 0]),
    );
    let dir = target.join(FOLDER);
    let items_dir = dir.join("items");
    std::fs::create_dir_all(&items_dir).map_err(|e| format!("建目录 {} 失败：{e}", items_dir.display()))?;

    let mut resources = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let (cw, ch) = item.image.dimensions();
        let cx = ((i % columns) as u32) * cell;
        let cy = ((i / columns) as u32) * cell;
        let ox = cx + (cell - cw) / 2;
        let oy = cy + (cell - ch) / 2;
        for (x, y, px) in item.image.enumerate_pixels() {
            atlas.put_pixel(ox + x, oy + y, *px);
        }

        let tres = items_dir.join(format!("{}.tres", item.name));
        std::fs::write(&tres, atlas_texture(ox, oy, cw, ch))
            .map_err(|e| format!("写 {} 失败：{e}", tres.display()))?;
        resources.push(tres);
    }

    let atlas_path = dir.join(ATLAS);
    atlas.save(&atlas_path).map_err(|e| format!("写 {} 失败：{e}", atlas_path.display()))?;
    std::fs::write(dir.join(format!("{ATLAS}.import")), IMPORT_PARAMS)
        .map_err(|e| format!("写 .import 失败：{e}"))?;

    Ok(ExportSummary {
        dir,
        atlas: atlas_path,
        width: atlas.width(),
        height: atlas.height(),
        cell,
        resources,
    })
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

    fn sprite(color: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(64, 64, Rgba(color))
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("justanimate-export-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn packs_into_a_grid_and_writes_resources() {
        let dir = temp_dir("pack");
        let items: Vec<Item> = (0..5)
            .map(|i| Item {
                name: format!("item_{i}"),
                image: sprite([i as u8 * 10, 0, 0, 255]),
            })
            .collect();

        let out = write_project(&dir, &items, 3).unwrap();
        assert_eq!((out.cell, out.width, out.height), (64, 192, 128), "3 列 2 行");
        assert_eq!(out.resources.len(), 5);
        assert!(out.atlas.exists());
        assert!(dir.join("justanimate/atlas.png.import").exists());

        // 第 4 个（下标 3）落在第二行第一列
        let tres = std::fs::read_to_string(&out.resources[3]).unwrap();
        assert!(tres.contains("region = Rect2(0, 64, 64, 64)"), "{tres}");
        assert!(tres.contains("res://justanimate/atlas.png"));

        let atlas = image::open(&out.atlas).unwrap().to_rgba8();
        assert_eq!(atlas.get_pixel(0, 64)[0], 30, "第 4 张的颜色要在第二行");
        assert_eq!(atlas.get_pixel(0, 0)[0], 0, "第 1 张在第一行");
        assert_eq!(atlas.get_pixel(190, 120)[3], 0, "空格子必须透明");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn single_item_is_one_cell_and_columns_default_to_square() {
        let dir = temp_dir("single");
        let out = write_project(&dir, &[Item { name: "only".into(), image: sprite([9, 9, 9, 255]) }], 0).unwrap();
        assert_eq!((out.width, out.height), (64, 64));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_selection_is_an_error() {
        let dir = temp_dir("empty");
        assert!(write_project(&dir, &[], 0).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
