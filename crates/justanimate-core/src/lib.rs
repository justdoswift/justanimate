//! 流水线编排。界面和 MCP 服务器共用这一层，避免两处各写一遍。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use image::RgbaImage;

pub use image;
pub use justanimate_engine::ComfyClient;
pub use justanimate_pixel::{
    DEFAULT_FRAMES, Metrics, Motion, animate, score, split_strip,
};

/// 生成时的画布边长。Z-Image 在 1024² 上训练，出图比 512² 干净得多。
pub const GEN_SIZE: u32 = 1024;
/// 默认成品边长
pub const SPRITE_SIZE: u32 = 64;
/// 可选的成品边长
pub const SIZES: [u32; 3] = [32, 64, 128];
/// 默认一次出几个候选
pub const CANDIDATES: u32 = 4;
/// 批量里最高分低于这个值就不存：说明这批候选全废，存进去只会污染素材库。
pub const MIN_BATCH_SCORE: f32 = 0.6;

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
    /// 成品边长，来自文件名后缀
    pub size: u32,
}

/// 批量里一条的结果。
pub struct BatchOutcome {
    pub subject: String,
    pub saved: Option<PathBuf>,
    pub score: f32,
    pub error: Option<String>,
}

/// 素材的动效配置存在旁边的 `<sprite>.anim` 里。
pub fn anim_sidecar(sprite: &Path) -> PathBuf {
    sprite.with_extension("anim")
}

/// 动效配置。写进 `<sprite>.anim`，导出时变成 Godot 的 SpriteFrames。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Animation {
    /// 同一张 sprite 做确定性形变，例如 `bob 4`
    Motion(Motion, u32),
    /// 横条图逐帧播放（宽 = 边长 × 帧数），例如 `strip 8`
    Strip(u32),
}

impl Animation {
    /// 程序化形变，帧数收在 2–16。
    pub fn motion(motion: Motion, count: u32) -> Animation {
        Animation::Motion(motion, count.clamp(2, 16))
    }

    /// 横条图逐帧，帧数收在 2–64。
    pub fn strip(count: u32) -> Animation {
        Animation::Strip(count.clamp(2, 64))
    }

    /// 解析 `.anim` 的一行内容。
    pub fn parse(text: &str) -> Option<Animation> {
        let mut parts = text.split_whitespace();
        let kind = parts.next()?;
        let count = parts.next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(DEFAULT_FRAMES);
        if kind.eq_ignore_ascii_case("strip") {
            return Some(Animation::strip(count));
        }
        Motion::parse(kind).map(|motion| Animation::motion(motion, count))
    }

    /// 写回 `.anim` 的内容。
    pub fn sidecar(self) -> String {
        match self {
            Animation::Motion(motion, count) => format!("{} {count}\n", motion.as_str()),
            Animation::Strip(count) => format!("strip {count}\n"),
        }
    }

    /// 状态栏用的一句话。
    pub fn label(self) -> String {
        match self {
            Animation::Motion(motion, count) => format!("{} {count} 帧", motion.as_str()),
            Animation::Strip(count) => format!("逐帧 {count} 帧"),
        }
    }
}

/// 读 `<sprite>.anim`。没有或读不懂就是静态素材。
pub fn read_animation(sprite: &Path) -> Option<Animation> {
    Animation::parse(&std::fs::read_to_string(anim_sidecar(sprite)).ok()?)
}

/// 写（或删除）动效配置。`None` 表示恢复静态。
pub fn write_animation(sprite: &Path, animation: Option<Animation>) -> Result<(), String> {
    let path = anim_sidecar(sprite);
    match animation {
        Some(animation) => std::fs::write(&path, animation.sidecar())
            .map_err(|e| format!("写 {} 失败：{e}", path.display())),
        None => match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("删 {} 失败：{e}", path.display())),
        },
    }
}

/// 按配置生成循环帧；静态素材只有一帧。
pub fn frames_of(sprite: &RgbaImage, animation: Option<Animation>) -> Vec<RgbaImage> {
    match animation {
        Some(Animation::Motion(motion, count)) => animate(sprite, motion, count),
        Some(Animation::Strip(count)) => split_strip(sprite, count),
        None => vec![sprite.clone()],
    }
}

/// 把一张原图变成指定边长的成品 sprite。
pub fn sprite_at(raw: &RgbaImage, size: u32) -> (RgbaImage, Metrics) {
    let (prepared, metrics) = justanimate_pixel::prepare(raw, 45, 1);
    (justanimate_pixel::to_sprite(&prepared, size), metrics)
}

/// 出 `count` 个候选：调 ComfyUI 出图，再逐张处理打分。
pub fn generate_candidates(
    base_url: &str,
    subject: &str,
    count: u32,
    seed: u64,
    size: u32,
) -> Result<Vec<Candidate>, String> {
    let raw = ComfyClient::new(base_url).generate(subject, seed, GEN_SIZE, count)?;
    let mut out = Vec::with_capacity(raw.len());
    for bytes in raw {
        let image = image::load_from_memory(&bytes)
            .map_err(|e| format!("解码生成的图失败：{e}"))?
            .to_rgba8();
        let (sprite, metrics) = sprite_at(&image, size);
        out.push(Candidate { image: sprite, metrics, score: justanimate_pixel::score(&metrics) });
    }
    Ok(out)
}

/// 批量：每个主题出 `count` 个候选，取分最高的存进素材库。
///
/// `on_item(done, total, subject)` 每开始一个主题前调用一次，用来推进度。
pub fn run_batch(
    base_url: &str,
    dir: &Path,
    subjects: &[String],
    count: u32,
    size: u32,
    mut on_item: impl FnMut(usize, usize, &str),
) -> Vec<BatchOutcome> {
    let total = subjects.len();
    let mut out = Vec::with_capacity(total);

    for (i, subject) in subjects.iter().enumerate() {
        on_item(i, total, subject);
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64 % (1 << 32))
            .unwrap_or(42);

        match generate_candidates(base_url, subject, count, seed, size) {
            Ok(candidates) if !candidates.is_empty() => {
                let best = candidates
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1.score.total_cmp(&b.1.score))
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                let score = candidates[best].score;
                if score < MIN_BATCH_SCORE {
                    out.push(BatchOutcome {
                        subject: subject.clone(),
                        saved: None,
                        score,
                        error: Some(format!(
                            "最高分 {score:.2} 低于 {MIN_BATCH_SCORE:.1}，没有存，建议重跑"
                        )),
                    });
                    continue;
                }
                match save(dir, &slugify(subject), size, &candidates[best].image) {
                    Ok(path) => out.push(BatchOutcome { subject: subject.clone(), saved: Some(path), score, error: None }),
                    Err(err) => out.push(BatchOutcome { subject: subject.clone(), saved: None, score, error: Some(err) }),
                }
            }
            Ok(_) => out.push(BatchOutcome {
                subject: subject.clone(),
                saved: None,
                score: 0.0,
                error: Some("没有返回候选".to_string()),
            }),
            Err(err) => out.push(BatchOutcome {
                subject: subject.clone(),
                saved: None,
                score: 0.0,
                error: Some(err),
            }),
        }
    }
    on_item(total, total, "");
    out
}

/// 存进素材库：`<slug>_<size>.png`。
pub fn save(dir: &Path, slug: &str, size: u32, image: &RgbaImage) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("建目录 {} 失败：{e}", dir.display()))?;
    let path = dir.join(format!("{slug}_{size}.png"));
    image.save(&path).map_err(|e| format!("写 {} 失败：{e}", path.display()))?;
    Ok(path)
}

/// 扫描素材目录里的 `<name>_<size>.png`，按文件名排序。
pub fn list(dir: &Path) -> Vec<Sprite> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| size_of(p).is_some())
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| Sprite { name: display_name(&path), size: size_of(&path).unwrap_or(0), path })
        .collect()
}

/// 标签表存在素材目录的 `tags.txt`：一行一个素材，`slug` 和逗号分隔的标签用空白隔开。
/// 纯文本，手改也方便。
pub fn tags_path(dir: &Path) -> PathBuf {
    dir.join("tags.txt")
}

/// 读标签表；文件不存在就是空表。
pub fn load_tags(dir: &Path) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(tags_path(dir)) else {
        return out;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((slug, rest)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let tags: Vec<String> = rest
            .split(',')
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        if !tags.is_empty() {
            out.insert(slug.trim().to_string(), tags);
        }
    }
    out
}

/// 写标签表，空标签的素材不写。
pub fn save_tags(dir: &Path, tags: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("建不了素材目录：{e}"))?;
    let mut text = String::from("# 每行：slug 标签1,标签2\n");
    for (slug, list) in tags {
        if list.is_empty() {
            continue;
        }
        text.push_str(slug);
        text.push(' ');
        text.push_str(&list.join(","));
        text.push('\n');
    }
    std::fs::write(tags_path(dir), text).map_err(|e| format!("写不了 tags.txt：{e}"))
}

/// 把文件移到废纸篓（同名的加序号），失败时退回直接删除。返回最终去向。
pub fn trash(path: &Path) -> Result<PathBuf, String> {
    let name = path
        .file_name()
        .map(|n| n.to_os_string())
        .ok_or_else(|| "路径没有文件名".to_string())?;
    let trash_dir = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join(".Trash"))
        .filter(|dir| dir.is_dir());

    if let Some(dir) = trash_dir {
        let mut target = dir.join(&name);
        let mut n = 1;
        while target.exists() {
            let stem = Path::new(&name).file_stem().and_then(|s| s.to_str()).unwrap_or("sprite");
            let ext = Path::new(&name).extension().and_then(|s| s.to_str()).unwrap_or("png");
            target = dir.join(format!("{stem} {n}.{ext}"));
            n += 1;
        }
        if std::fs::rename(path, &target).is_ok() {
            return Ok(target);
        }
    }
    std::fs::remove_file(path).map_err(|e| format!("删不掉 {}：{e}", path.display()))?;
    Ok(path.to_path_buf())
}

/// 文件名里的尺寸后缀，`a_water_can_64.png` → 64。
pub fn size_of(path: &Path) -> Option<u32> {
    let stem = path.file_stem()?.to_str()?;
    let (_, size) = stem.rsplit_once('_')?;
    let size: u32 = size.parse().ok()?;
    (8..=512).contains(&size).then_some(size)
}

/// 文件名里去掉尺寸后缀，得到导出用的 slug。
pub fn slug_of(path: &Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("sprite");
    match size_of(path) {
        Some(size) => stem.trim_end_matches(&format!("_{size}")).to_string(),
        None => stem.to_string(),
    }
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
    fn list_reads_size_from_the_filename() {
        let dir = std::env::temp_dir().join(format!("justanimate-core-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["b_thing_64.png", "a_thing_32.png", "a_thing_128.png", "notes.png"] {
            image::RgbaImage::new(64, 64).save(dir.join(name)).unwrap();
        }
        let found = list(&dir);
        assert_eq!(found.len(), 3, "只认 <name>_<size>.png：{found:?}", found = found.len());
        assert_eq!(found[0].name, "a thing");
        assert_eq!(found[0].size, 128, "按文件名排序，128 在 32 前");
        assert_eq!(found[1].size, 32);
        assert_eq!(found[2].name, "b thing");
        assert_eq!(found[2].size, 64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn animation_sidecar_round_trip() {
        let dir = std::env::temp_dir().join(format!("justanimate-core-anim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sprite = save(&dir, "a_lantern", 64, &image::RgbaImage::new(64, 64)).unwrap();

        assert_eq!(read_animation(&sprite), None, "默认是静态");
        write_animation(&sprite, Some(Animation::Motion(Motion::Flicker, 6))).unwrap();
        assert_eq!(read_animation(&sprite), Some(Animation::Motion(Motion::Flicker, 6)));
        assert!(anim_sidecar(&sprite).exists());

        write_animation(&sprite, Some(Animation::Strip(8))).unwrap();
        assert_eq!(read_animation(&sprite), Some(Animation::Strip(8)));
        assert_eq!(
            std::fs::read_to_string(anim_sidecar(&sprite)).unwrap(),
            "strip 8\n",
            "逐帧写的是 strip N"
        );

        write_animation(&sprite, None).unwrap();
        assert_eq!(read_animation(&sprite), None, "删掉边车就回到静态");
        write_animation(&sprite, None).unwrap(); // 重复删除不该报错

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strip_animation_yields_one_frame_per_cell() {
        // 4 帧 16px 横条 → 4 张 16×16
        let cells: Vec<RgbaImage> = (0..4)
            .map(|i| RgbaImage::from_pixel(16, 16, image::Rgba([i as u8 * 50, 0, 0, 255])))
            .collect();
        let sheet = justanimate_pixel::strip(&cells);
        assert_eq!(sheet.dimensions(), (64, 16));

        let frames = frames_of(&sheet, Some(Animation::Strip(4)));
        assert_eq!(frames.len(), 4);
        for (i, (got, want)) in frames.iter().zip(&cells).enumerate() {
            assert_eq!(got.dimensions(), (16, 16), "第 {i} 帧尺寸");
            assert_eq!(got.get_pixel(8, 8), want.get_pixel(8, 8), "第 {i} 帧内容");
        }
        assert_eq!(frames_of(&sheet, None).len(), 1, "没有配置就是静态一张");
    }

    #[test]
    fn animation_parsing_covers_both_kinds() {
        assert_eq!(Animation::parse("strip 8"), Some(Animation::Strip(8)));
        assert_eq!(Animation::parse("Strip 12\n"), Some(Animation::Strip(12)));
        assert_eq!(Animation::parse("strip"), Some(Animation::Strip(DEFAULT_FRAMES)));
        assert_eq!(
            Animation::parse("bob 4"),
            Some(Animation::Motion(Motion::Bob, 4))
        );
        assert_eq!(Animation::parse("nope 4"), None);
        assert_eq!(Animation::parse(""), None);
        assert_eq!(Animation::Strip(8).label(), "逐帧 8 帧");
    }

    #[test]
    fn save_and_slug_round_trip() {
        let dir = std::env::temp_dir().join(format!("justanimate-core-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = save(&dir, "a_rusty_water_can", 32, &image::RgbaImage::new(32, 32)).unwrap();
        assert_eq!(path.file_name().unwrap(), "a_rusty_water_can_32.png");
        assert_eq!(slug_of(&path), "a_rusty_water_can");
        assert_eq!(size_of(&path), Some(32));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
