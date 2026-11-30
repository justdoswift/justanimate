//! 导出到 Godot：一张 atlas.png、它的 `.import`、以及每张 sprite 的资源。
//!
//! 静态素材写一个 `AtlasTexture`；带动效的写 `SpriteFrames`（AnimatedSprite2D 直接用）。
//! `.import` 只写我们关心的导入参数，Godot 首次扫描时会补上 remap/deps/uid
//! （已用 Godot 4.7 实测）。
//!
//! 打包用逐行排列（shelf packing），每帧的 region 就是它自己的尺寸，
//! 所以 32/64/128 混在一起也能塞进同一张图。

use std::path::{Path, PathBuf};

use image::{Rgba, RgbaImage};

/// 导出目录名。放在 Godot 工程根下，避免污染工程根目录。
pub const FOLDER: &str = "justanimate";
pub const ATLAS: &str = "atlas.png";
/// 动效播放帧率
pub const ANIM_SPEED: f32 = 8.0;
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
    /// 一帧就是静态素材，多帧就是循环动画
    pub frames: Vec<RgbaImage>,
}

pub struct ExportSummary {
    pub dir: PathBuf,
    pub atlas: PathBuf,
    pub width: u32,
    pub height: u32,
    pub resources: Vec<PathBuf>,
    /// 其中带动效的资源数
    pub animated: usize,
}

/// 把 sprite 打包成一张 atlas，连同 `.import` 和资源写进 `target/justanimate/`。
///
/// `target` 是 Godot 工程根目录：`.tres` 里的资源路径按 `res://justanimate/...` 写。
pub fn write_project(target: &Path, items: &[Item]) -> Result<ExportSummary, String> {
    if items.is_empty() {
        return Err("没有可导出的素材".to_string());
    }
    if items.iter().any(|item| item.frames.is_empty()) {
        return Err("有素材一帧都没有".to_string());
    }

    // 逐行排列：放不下就换行，行高取该行最高的那帧
    let mut places: Vec<Vec<(u32, u32, u32, u32)>> = Vec::with_capacity(items.len());
    let (mut x, mut y, mut row_h, mut used_w) = (0u32, 0u32, 0u32, 0u32);
    for item in items {
        let mut rects = Vec::with_capacity(item.frames.len());
        for frame in &item.frames {
            let (w, h) = frame.dimensions();
            if x > 0 && x + w > ATLAS_WIDTH {
                used_w = used_w.max(x);
                x = 0;
                y += row_h;
                row_h = 0;
            }
            rects.push((x, y, w, h));
            x += w;
            row_h = row_h.max(h);
        }
        places.push(rects);
    }
    used_w = used_w.max(x);
    let width = used_w.max(1);
    let height = (y + row_h).max(1);

    let mut atlas = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
    let dir = target.join(FOLDER);
    let items_dir = dir.join("items");
    std::fs::create_dir_all(&items_dir).map_err(|e| format!("建目录 {} 失败：{e}", items_dir.display()))?;

    let mut resources = Vec::with_capacity(items.len());
    let mut animated = 0;
    for (item, rects) in items.iter().zip(&places) {
        for (frame, (px, py, _, _)) in item.frames.iter().zip(rects) {
            for (ix, iy, pixel) in frame.enumerate_pixels() {
                atlas.put_pixel(px + ix, py + iy, *pixel);
            }
        }

        let text = if rects.len() == 1 {
            let (x, y, w, h) = rects[0];
            atlas_texture(x, y, w, h)
        } else {
            animated += 1;
            sprite_frames(rects)
        };
        let tres = items_dir.join(format!("{}.tres", item.name));
        std::fs::write(&tres, text).map_err(|e| format!("写 {} 失败：{e}", tres.display()))?;
        resources.push(tres);
    }

    let atlas_path = dir.join(ATLAS);
    atlas.save(&atlas_path).map_err(|e| format!("写 {} 失败：{e}", atlas_path.display()))?;
    std::fs::write(dir.join(format!("{ATLAS}.import")), IMPORT_PARAMS)
        .map_err(|e| format!("写 .import 失败：{e}"))?;

    Ok(ExportSummary { dir, atlas: atlas_path, width, height, resources, animated })
}

/// `AtlasTexture` 资源。region 是该帧在 atlas 里的像素矩形。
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

/// `SpriteFrames` 资源：一条名为 `idle` 的循环动画，每帧一个 AtlasTexture。
fn sprite_frames(rects: &[(u32, u32, u32, u32)]) -> String {
    let mut out = format!(
        "[gd_resource type=\"SpriteFrames\" load_steps={} format=3]\n\
         \n\
         [ext_resource type=\"Texture2D\" path=\"res://{FOLDER}/{ATLAS}\" id=\"1_atlas\"]\n",
        rects.len() + 2
    );
    for (i, (x, y, w, h)) in rects.iter().enumerate() {
        out.push_str(&format!(
            "\n[sub_resource type=\"AtlasTexture\" id=\"AtlasTexture_{i}\"]\n\
             atlas = ExtResource(\"1_atlas\")\n\
             region = Rect2({x}, {y}, {w}, {h})\n"
        ));
    }
    out.push_str("\n[resource]\nanimations = [{\n\"frames\": [");
    for i in 0..rects.len() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!("{{\n\"duration\": 1.0,\n\"texture\": SubResource(\"AtlasTexture_{i}\")\n}}"));
    }
    out.push_str(&format!(
        "],\n\"loop\": 1,\n\"name\": &\"idle\",\n\"speed\": {ANIM_SPEED}\n}}]\n"
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(size: u32, color: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(size, size, Rgba(color))
    }

    fn static_item(name: &str, size: u32, color: [u8; 4]) -> Item {
        Item { name: name.to_string(), frames: vec![sprite(size, color)] }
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
            .map(|i| static_item(&format!("item_{i}"), 64, [i as u8 * 10, 0, 0, 255]))
            .collect();

        let out = write_project(&dir, &items).unwrap();
        assert_eq!((out.width, out.height), (320, 64));
        assert_eq!(out.resources.len(), 5);
        assert_eq!(out.animated, 0);
        assert!(out.atlas.exists());
        assert!(dir.join("justanimate/atlas.png.import").exists());

        let tres = std::fs::read_to_string(&out.resources[3]).unwrap();
        assert!(tres.contains("type=\"AtlasTexture\""));
        assert!(tres.contains("region = Rect2(192, 0, 64, 64)"), "{tres}");

        let atlas = image::open(&out.atlas).unwrap().to_rgba8();
        assert_eq!(atlas.get_pixel(192, 0)[0], 30);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn animated_item_becomes_sprite_frames_with_every_frame() {
        let dir = temp_dir("anim");
        let items = vec![Item {
            name: "a_lantern_64".into(),
            frames: vec![
                sprite(64, [10, 0, 0, 255]),
                sprite(64, [20, 0, 0, 255]),
                sprite(64, [30, 0, 0, 255]),
            ],
        }];
        let out = write_project(&dir, &items).unwrap();
        assert_eq!(out.animated, 1);
        assert_eq!((out.width, out.height), (192, 64), "三帧横排");

        let tres = std::fs::read_to_string(&out.resources[0]).unwrap();
        assert!(tres.contains("type=\"SpriteFrames\""), "{tres}");
        assert!(tres.contains("region = Rect2(64, 0, 64, 64)"), "{tres}");
        assert!(tres.contains("region = Rect2(128, 0, 64, 64)"), "{tres}");
        assert_eq!(tres.matches("id=\"AtlasTexture_").count(), 3, "三帧三个子资源");
        assert_eq!(tres.matches("SubResource(\"AtlasTexture_").count(), 3, "三帧三个引用");
        assert!(tres.contains("\"name\": &\"idle\""));
        assert!(tres.contains("\"loop\": 1"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mixed_sizes_wrap_and_keep_exact_regions() {
        let dir = temp_dir("mixed");
        let items = vec![
            static_item("big_128", 128, [1, 0, 0, 255]),
            static_item("small_32", 32, [2, 0, 0, 255]),
            static_item("mid_64", 64, [3, 0, 0, 255]),
        ];
        let out = write_project(&dir, &items).unwrap();
        assert_eq!(out.height, 128, "行高取最高的 128");
        assert_eq!(out.width, 224);

        let small = std::fs::read_to_string(&out.resources[1]).unwrap();
        assert!(small.contains("region = Rect2(128, 0, 32, 32)"), "{small}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wraps_when_the_row_is_full() {
        let dir = temp_dir("wrap");
        let items: Vec<Item> = (0..9).map(|i| static_item(&format!("s{i}"), 64, [9, 0, 0, 255])).collect();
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
