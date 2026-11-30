#![forbid(unsafe_code)]

//! 素材库：读 `output/sprites/*_64.png`，左边列表 + 右边预览。
//! 输入物件描述点「生成」，后台调 ComfyUI 出候选，处理完点选保存。

mod view;

use std::path::{Path, PathBuf};

use justanimate_core as core;
use rune::{AppSpec, Latest, Pixels, TextEdit, Tx, Waker};

pub const COMFY_URL: &str = "http://127.0.0.1:8188";
const CANDIDATES: u32 = 4;

pub struct Asset {
    /// 从文件名还原的显示名，例如 "a rusty water can"
    pub name: String,
    pub path: PathBuf,
    pub pixels: Pixels,
    /// sprite 边长（像素）
    pub size: u32,
}

/// 一张刚生成的候选：原始 sprite（存盘用）+ 显示句柄 + 打分。
pub struct Candidate {
    pub image: image::RgbaImage,
    pub pixels: Pixels,
    pub score: f32,
}

pub enum Status {
    Idle,
    Running,
    Done(String),
    Error(String),
}

impl Status {
    pub fn text(&self) -> String {
        match self {
            Status::Idle => String::new(),
            Status::Running => "正在生成，约 1 分钟…".to_string(),
            Status::Done(msg) | Status::Error(msg) => msg.clone(),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Status::Error(_))
    }

    pub fn is_running(&self) -> bool {
        matches!(self, Status::Running)
    }
}

pub struct State {
    pub dir: PathBuf,
    pub assets: Vec<Asset>,
    pub selected: usize,
    pub subject: TextEdit,
    pub status: Status,
    pub candidates: Vec<Candidate>,
    pub picked: usize,
    seq: u64,
    latest: Latest<(u64, Result<Vec<(image::RgbaImage, f32)>, String>)>,
}

impl Default for State {
    fn default() -> Self {
        State::load(&sprites_dir())
    }
}

impl State {
    /// 扫描目录里的 `<name>_64.png`，按文件名排序。
    pub fn load(dir: &Path) -> State {
        State {
            dir: dir.to_path_buf(),
            assets: load_assets(dir),
            selected: 0,
            subject: TextEdit::new(""),
            status: Status::Idle,
            candidates: Vec::new(),
            picked: 0,
            seq: 0,
            latest: Latest::default(),
        }
    }
}

fn load_assets(dir: &Path) -> Vec<Asset> {
    core::list(dir)
        .into_iter()
        .filter_map(|sprite| {
            let img = image::open(&sprite.path).ok()?.to_rgba8();
            let (w, h) = img.dimensions();
            let pixels = Pixels::new();
            pixels.set(w, h, img.into_raw());
            Some(Asset { name: sprite.name, path: sprite.path, pixels, size: w })
        })
        .collect()
}

/// 交给后台线程跑：出图 → 抠图裁切 → 缩到 64 并量化。
fn run_generation(subject: &str) -> Result<Vec<(image::RgbaImage, f32)>, String> {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64 % (1 << 32))
        .unwrap_or(42);
    Ok(core::generate_candidates(COMFY_URL, subject, CANDIDATES, seed)?
        .into_iter()
        .map(|c| (c.image, c.score))
        .collect())
}

pub fn generate(s: &mut State) {
    if s.status.is_running() {
        return;
    }
    let subject = s.subject.text.trim().to_string();
    if subject.is_empty() {
        s.status = Status::Error("先写一个物件描述".to_string());
        return;
    }
    s.seq += 1;
    let id = s.seq;
    s.status = Status::Running;
    s.candidates.clear();
    s.latest.request(subject, move |subject| (id, run_generation(&subject)));
}

/// 后台结果落地：建 Pixels 只能在界面线程做，所以这里才创建。
fn poll(s: &mut State, _t: f64, _tx: &mut Tx) -> bool {
    let Some((id, result)) = s.latest.take() else { return false };
    if id != s.seq {
        return false;
    }
    match result {
        Ok(list) => {
            s.candidates = list
                .into_iter()
                .map(|(image, score)| {
                    let pixels = Pixels::new();
                    let (w, h) = image.dimensions();
                    pixels.set(w, h, image.clone().into_raw());
                    Candidate { image, pixels, score }
                })
                .collect();
            s.picked = s
                .candidates
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.score.total_cmp(&b.1.score))
                .map(|(i, _)| i)
                .unwrap_or(0);
            s.status = Status::Done(format!("{} 个候选，点选后保存", s.candidates.len()));
        }
        Err(err) => s.status = Status::Error(err),
    }
    true
}

pub fn save_picked(s: &mut State) {
    let Some(candidate) = s.candidates.get(s.picked) else { return };
    let name = core::slugify(&s.subject.text);
    if name.is_empty() {
        s.status = Status::Error("先写一个物件描述".to_string());
        return;
    }
    let path = s.dir.join(format!("{name}_64.png"));
    if let Err(e) = candidate.image.save(&path) {
        s.status = Status::Error(format!("保存失败：{e}"));
        return;
    }
    s.assets = load_assets(&s.dir);
    s.selected = s.assets.iter().position(|a| a.path == path).unwrap_or(0);
    s.candidates.clear();
    s.status = Status::Done(format!("已保存 {name}_64.png"));
}


/// 文件名里去掉尺寸后缀，得到导出用的 slug。


/// 导出目标：Godot 工程根目录。默认放在素材目录隔壁的 `godot/`。
fn godot_dir(dir: &Path) -> PathBuf {
    if let Ok(target) = std::env::var("JUSTANIMATE_GODOT") {
        return PathBuf::from(target);
    }
    dir.parent().unwrap_or(Path::new(".")).join("godot")
}

/// 把素材库整个导出成 atlas + .import + 每张一个 AtlasTexture。
pub fn export_to_godot(s: &mut State) {
    if s.assets.is_empty() {
        s.status = Status::Error("还没有素材可导出".to_string());
        return;
    }
    let items: Vec<justanimate_export::Item> = s
        .assets
        .iter()
        .filter_map(|asset| {
            let image = image::open(&asset.path).ok()?.to_rgba8();
            Some(justanimate_export::Item { name: core::slug_of(&asset.path), image })
        })
        .collect();

    match justanimate_export::write_project(&godot_dir(&s.dir), &items, 0) {
        Ok(out) => {
            s.status = Status::Done(format!(
                "已导出 {} 张到 {}（{}×{}）",
                out.resources.len(),
                out.dir.display(),
                out.width,
                out.height
            ));
        }
        Err(err) => s.status = Status::Error(err),
    }
}

/// 素材目录。开发时从仓库根或 `app/` 启动都能找到。
fn sprites_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("JUSTANIMATE_SPRITES") {
        return PathBuf::from(dir);
    }
    for candidate in ["output/sprites", "../output/sprites"] {
        let path = PathBuf::from(candidate);
        if path.is_dir() {
            return path;
        }
    }
    PathBuf::from("output/sprites")
}

/// 快照场景：没有真生成时也能看到候选区长什么样（`--scene candidates`）。
fn with_candidates(s: &mut State) {
    s.subject = TextEdit::new("a rusty water can");
    s.status = Status::Done("4 个候选，点选后保存".to_string());
    let scores = [1.0, 0.88, 0.66, 0.20];
    s.candidates = s
        .assets
        .iter()
        .take(4)
        .enumerate()
        .map(|(i, asset)| Candidate {
            image: image::RgbaImage::new(64, 64),
            pixels: asset.pixels.clone(),
            score: scores[i],
        })
        .collect();
    s.picked = 0;
}

fn main() {
    let mut spec = AppSpec::<State> {
        scenes: &[("candidates", with_candidates as fn(&mut State))],
        ..AppSpec::new("justanimate", (900.0, 640.0), State::default, view::view)
    };
    spec.setup = Some(|s: &mut State, waker: Waker| s.latest.set_waker(waker));
    spec.poll = Some(poll);
    rune::run(spec);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("justanimate-ui-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_sprite(dir: &Path, name: &str, color: [u8; 4]) {
        let mut img = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
        img.put_pixel(0, 0, image::Rgba(color));
        img.save(dir.join(name)).unwrap();
    }

    #[test]
    fn list_shows_one_row_per_sprite_and_click_selects() {
        let dir = temp_dir("list");
        write_sprite(&dir, "a_rusty_water_can_64.png", [200, 100, 50, 255]);
        write_sprite(&dir, "a_wooden_supply_crate_64.png", [120, 80, 40, 255]);

        let state = State::load(&dir);
        assert_eq!(state.assets.len(), 2, "只认 *_64.png");
        assert_eq!(state.assets[0].name, "a rusty water can");
        assert_eq!(state.assets[0].size, 64);

        let mut rt = Runtime::new(state, view::view, (900.0, 640.0), Env { system_dark: true, scale: 2.0 });
        rt.frame(0.0);
        assert!(rt.find("asset-0").is_some());
        assert!(rt.find("asset-1").is_some());

        let (x, y) = rt.find("asset-1").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..6 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.state.selected, 1, "点第二行应该选中它");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_a_candidate_writes_the_file_and_refreshes_the_list() {
        let dir = temp_dir("save");
        let mut state = State::load(&dir);
        state.subject = TextEdit::new("A Rusty Water Can!");
        state.candidates.push(Candidate {
            image: image::RgbaImage::from_pixel(64, 64, image::Rgba([10, 20, 30, 255])),
            pixels: Pixels::new(),
            score: 1.0,
        });

        save_picked(&mut state);

        let saved = dir.join("a_rusty_water_can_64.png");
        assert!(saved.exists(), "文件名要按 slug 生成：{}", saved.display());
        assert_eq!(state.assets.len(), 1, "保存后列表应该刷新");
        assert_eq!(state.assets[0].path, saved);
        assert_eq!(state.assets[0].name, "a rusty water can");
        assert!(state.candidates.is_empty(), "保存后候选区应该清空");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_writes_an_atlas_and_one_resource_per_sprite() {
        let root = temp_dir("export");
        let sprites = root.join("sprites");
        std::fs::create_dir_all(&sprites).unwrap();
        write_sprite(&sprites, "a_rusty_water_can_64.png", [200, 100, 50, 255]);
        write_sprite(&sprites, "a_wooden_supply_crate_64.png", [120, 80, 40, 255]);

        let mut state = State::load(&sprites);
        export_to_godot(&mut state);

        // 导出目标是素材目录隔壁的 godot/
        let out = root.join("godot/justanimate");
        assert!(out.join("atlas.png").exists(), "atlas 要写出来");
        assert!(out.join("atlas.png.import").exists(), ".import 要写出来");
        let tres = std::fs::read_to_string(out.join("items/a_rusty_water_can.tres")).unwrap();
        assert!(tres.contains("region = Rect2(0, 0, 64, 64)"), "{tres}");
        assert!(tres.contains("res://justanimate/atlas.png"), "{tres}");
        assert!(matches!(state.status, Status::Done(_)), "状态要报告导出结果");

        let _ = std::fs::remove_dir_all(&root);
    }

}
