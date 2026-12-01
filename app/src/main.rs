#![forbid(unsafe_code)]

//! 素材库：读 `output/sprites/*.png`，左边列表 + 右边预览。
//! 输入物件描述点「生成」出候选；一行一个点「批量生成」直接取最优存库。

mod view;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use justanimate_core as core;
use rune::{AppSpec, Latest, Pixels, TextEdit, Tx, Waker};
use rune_kit::shell::PaneState;

pub const COMFY_URL: &str = "http://127.0.0.1:8188";

pub struct Asset {
    /// 从文件名还原的显示名，例如 "a rusty water can"
    pub name: String,
    pub path: PathBuf,
    /// 全部帧：静态素材只有一张，带动效的是循环帧，横条图是切开的每一格
    pub frames: Vec<Pixels>,
    /// sprite 边长（像素）
    pub size: u32,
    /// 动效配置，来自旁边的 `.anim`
    pub animation: Option<core::Animation>,
}

impl Asset {
    /// 第 `index` 帧；越界就取最后一帧。
    pub fn frame(&self, index: usize) -> &Pixels {
        &self.frames[index.min(self.frames.len().saturating_sub(1))]
    }
}

/// 一张刚生成的候选：原始 sprite（存盘用）+ 显示句柄 + 打分。
pub struct Candidate {
    pub image: image::RgbaImage,
    pub pixels: Pixels,
    pub score: f32,
}

/// 画布的缩放档位。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    /// 按画布大小取整数倍
    Fit,
    /// 1:1
    Actual,
    /// 400%
    Four,
}

impl Zoom {
    pub fn label(&self) -> &'static str {
        match self {
            Zoom::Fit => "适应",
            Zoom::Actual => "100%",
            Zoom::Four => "400%",
        }
    }

    pub fn key(&self) -> &'static str {
        match self {
            Zoom::Fit => "fit",
            Zoom::Actual => "100",
            Zoom::Four => "400",
        }
    }
}

/// 侧边栏的筛选条件。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Animated,
    Size(u32),
}

impl Filter {
    pub fn label(&self) -> String {
        match self {
            Filter::All => "全部素材".to_string(),
            Filter::Animated => "带动效".to_string(),
            Filter::Size(size) => format!("{size} px"),
        }
    }

    pub fn matches(&self, asset: &Asset) -> bool {
        match self {
            Filter::All => true,
            Filter::Animated => asset.animation.is_some(),
            Filter::Size(size) => asset.size == *size,
        }
    }

    /// 界面上的元素 key，供脚本和测试定位。
    pub fn key(&self) -> String {
        match self {
            Filter::All => "all".to_string(),
            Filter::Animated => "animated".to_string(),
            Filter::Size(size) => size.to_string(),
        }
    }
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

/// 批量进度，工作线程写、界面读。
#[derive(Default)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub current: String,
}

/// 后台任务的产出。
enum Job {
    Candidates(Result<Vec<(image::RgbaImage, f32)>, String>),
    Batch(Vec<core::BatchOutcome>),
}

pub struct State {
    pub dir: PathBuf,
    pub assets: Vec<Asset>,
    pub selected: usize,
    /// 侧边栏选中的筛选条件
    pub filter: Filter,
    /// 工具栏搜索框
    pub search: TextEdit,
    /// 侧边栏的宽度与开合
    pub sidebar: PaneState,
    /// 画布缩放
    pub zoom: Zoom,
    /// 标签表：slug → 标签
    pub tags: BTreeMap<String, Vec<String>>,
    /// 当前按哪个标签筛选
    pub tag: Option<String>,
    /// 分类下拉是否展开
    pub category_open: bool,
    /// 检查器里的标签输入框
    pub tag_input: TextEdit,
    /// 多行输入：一行一个物件描述
    pub subject: TextEdit,
    /// 当前成品尺寸
    pub size: u32,
    pub status: Status,
    pub candidates: Vec<Candidate>,
    pub picked: usize,
    pub progress: Arc<Mutex<Progress>>,
    /// 预览正在显示第几帧
    pub preview_frame: usize,
    /// 预览下一帧该换的时刻（窗口时钟，秒）
    preview_due: f64,
    seq: u64,
    waker: Option<Waker>,
    latest: Latest<(u64, Job)>,
}

impl Default for State {
    fn default() -> Self {
        State::load(&sprites_dir())
    }
}

impl State {
    pub fn load(dir: &Path) -> State {
        let mut state = State {
            dir: dir.to_path_buf(),
            assets: load_assets(dir),
            selected: 0,
            filter: Filter::All,
            search: TextEdit::new(""),
            sidebar: PaneState::default(),
            zoom: Zoom::Fit,
            tags: core::load_tags(dir),
            tag: None,
            category_open: false,
            tag_input: TextEdit::new(""),
            subject: TextEdit::new(""),
            size: core::SPRITE_SIZE,
            status: Status::Idle,
            candidates: Vec::new(),
            picked: 0,
            progress: Arc::new(Mutex::new(Progress::default())),
            preview_frame: 0,
            preview_due: 0.0,
            seq: 0,
            waker: None,
            latest: Latest::default(),
        };
        state.sync_tag_input();
        state
    }

    /// 选中第 `index` 个素材，预览从第 0 帧重来。
    pub fn select(&mut self, index: usize) {
        self.selected = index;
        self.preview_frame = 0;
        self.preview_due = 0.0;
        self.sync_tag_input();
    }

    /// 把选中素材的标签填进检查器的输入框。
    pub fn sync_tag_input(&mut self) {
        let slug = self.assets.get(self.selected).map(|a| core::slug_of(&a.path));
        let text = slug
            .as_ref()
            .and_then(|s| self.tags.get(s))
            .map(|t| t.join(","))
            .unwrap_or_default();
        self.tag_input = TextEdit::new(text);
    }

    /// 预览播放：选中带动效的素材时按导出的帧率走帧，返回这一拍有没有换帧。
    ///
    /// 用 `wake_at` 排下一拍，而不是每帧都重画——静态素材不排，窗口就真的闲着。
    fn advance_preview(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let frames = self.assets.get(self.selected).map_or(0, |a| a.frames.len());
        if frames < 2 {
            self.preview_frame = 0;
            self.preview_due = 0.0;
            return false;
        }
        let step = 1.0 / f64::from(justanimate_export::ANIM_SPEED);
        let mut advanced = false;
        // due 为 0 表示还没排过：先停一拍再走，别一选中就跳到第 1 帧
        if self.preview_due <= 0.0 {
            self.preview_due = clock + step;
        } else if clock >= self.preview_due {
            self.preview_frame = (self.preview_frame + 1) % frames;
            self.preview_due = clock + step;
            advanced = true;
        }
        tx.wake_at(self.preview_due);
        advanced
    }

    /// 当前筛选 + 搜索之后还能看到的素材下标。
    pub fn visible(&self) -> Vec<usize> {
        let query = self.search.text.trim().to_lowercase();
        self.assets
            .iter()
            .enumerate()
            .filter(|(_, asset)| self.filter.matches(asset))
            .filter(|(_, asset)| match &self.tag {
                Some(tag) => self
                    .tags
                    .get(&core::slug_of(&asset.path))
                    .is_some_and(|list| list.contains(tag)),
                None => true,
            })
            .filter(|(_, asset)| query.is_empty() || asset.name.to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect()
    }

    /// 选中的素材被筛掉了就退到第一个可见的，保证界面和操作指向同一个。
    pub fn normalize_selection(&mut self) {
        let visible = self.visible();
        if !visible.contains(&self.selected) {
            if let Some(first) = visible.first().copied() {
                self.select(first);
            }
        }
    }

    /// 输入框里的非空行。
    fn subjects(&self) -> Vec<String> {
        self.subject
            .text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect()
    }
}

fn load_assets(dir: &Path) -> Vec<Asset> {
    core::list(dir)
        .into_iter()
        .filter_map(|sprite| {
            let img = image::open(&sprite.path).ok()?.to_rgba8();
            let animation = core::read_animation(&sprite.path);
            let frames = core::frames_of(&img, animation)
                .into_iter()
                .map(|frame| {
                    let pixels = Pixels::new();
                    let (w, h) = frame.dimensions();
                    pixels.set(w, h, frame.into_raw());
                    pixels
                })
                .collect();
            Some(Asset { name: sprite.name, path: sprite.path, frames, size: sprite.size, animation })
        })
        .collect()
}

fn fresh_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64 % (1 << 32))
        .unwrap_or(42)
}

/// 单张：出 4 个候选等用户挑。
pub fn generate(s: &mut State) {
    if s.status.is_running() {
        return;
    }
    let Some(subject) = s.subjects().into_iter().next() else {
        s.status = Status::Error("先写一个物件描述".to_string());
        return;
    };
    s.seq += 1;
    let id = s.seq;
    s.status = Status::Running;
    s.candidates.clear();
    *s.progress.lock().unwrap() = Progress::default();

    let comfy = COMFY_URL.to_string();
    let size = s.size;
    s.latest.request(subject, move |subject| {
        let result = core::generate_candidates(&comfy, &subject, core::CANDIDATES, fresh_seed(), size)
            .map(|list| list.into_iter().map(|c| (c.image, c.score)).collect());
        (id, Job::Candidates(result))
    });
}

/// 批量：每行一个主题，各自取分最高的直接存库。
pub fn generate_batch(s: &mut State) {
    if s.status.is_running() {
        return;
    }
    let subjects = s.subjects();
    if subjects.is_empty() {
        s.status = Status::Error("先写一个物件描述".to_string());
        return;
    }
    s.seq += 1;
    let id = s.seq;
    s.status = Status::Running;
    s.candidates.clear();
    *s.progress.lock().unwrap() = Progress {
        done: 0,
        total: subjects.len(),
        current: subjects[0].clone(),
    };

    let progress = s.progress.clone();
    let waker = s.waker.clone();
    let dir = s.dir.clone();
    let size = s.size;
    let comfy = COMFY_URL.to_string();
    s.latest.request(subjects, move |subjects| {
        let outcomes = core::run_batch(&comfy, &dir, &subjects, core::CANDIDATES, size, |done, total, subject| {
            if let Ok(mut p) = progress.lock() {
                p.done = done;
                p.total = total;
                p.current = subject.to_string();
            }
            if let Some(wake) = &waker {
                wake();
            }
        });
        (id, Job::Batch(outcomes))
    });
}

/// 后台结果落地：建 Pixels 只能在界面线程做，所以这里才创建。
fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    s.normalize_selection();
    let advanced = s.advance_preview(t, tx);
    let Some((id, job)) = s.latest.take() else { return advanced };
    if id != s.seq {
        return advanced;
    }
    match job {
        Job::Candidates(Ok(list)) => {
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
        Job::Candidates(Err(err)) => s.status = Status::Error(err),
        Job::Batch(outcomes) => {
            let failed = outcomes.iter().filter(|o| o.saved.is_none()).count();
            let ok = outcomes.len() - failed;
            s.assets = load_assets(&s.dir);
            s.status = if failed == 0 {
                Status::Done(format!("批量完成：{ok} 张已存进素材库"))
            } else {
                Status::Error(format!("批量完成：{ok} 张已存，{failed} 张没存（分数太低或出错）"))
            };
        }
    }
    *s.progress.lock().unwrap() = Progress::default();
    true
}

/// 保存检查器里改过的标签。
pub fn save_tags(s: &mut State) {
    let Some(asset) = s.assets.get(s.selected) else { return };
    let slug = core::slug_of(&asset.path);
    let tags: Vec<String> = s
        .tag_input
        .text
        .split([',', '，'])
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if tags.is_empty() {
        s.tags.remove(&slug);
    } else {
        s.tags.insert(slug, tags);
    }
    s.status = match core::save_tags(&s.dir, &s.tags) {
        Ok(()) => Status::Done("分类已保存".to_string()),
        Err(err) => Status::Error(err),
    };
}

/// 把选中的素材移到废纸篓，连带它的动效和标签。
pub fn delete_selected(s: &mut State) {
    let Some(asset) = s.assets.get(s.selected) else { return };
    let path = asset.path.clone();
    let slug = core::slug_of(&path);
    match core::trash(&path) {
        Ok(to) => {
            let _ = std::fs::remove_file(core::anim_sidecar(&path));
            if s.tags.remove(&slug).is_some() {
                let _ = core::save_tags(&s.dir, &s.tags);
            }
            s.assets = load_assets(&s.dir);
            s.selected = s.selected.min(s.assets.len().saturating_sub(1));
            s.sync_tag_input();
            s.status = Status::Done(format!("已移到废纸篓：{}", to.display()));
        }
        Err(err) => s.status = Status::Error(err),
    }
}

pub fn save_picked(s: &mut State) {
    let Some(candidate) = s.candidates.get(s.picked) else { return };
    let slug = core::slugify(&s.subject.text);
    if slug.is_empty() {
        s.status = Status::Error("先写一个物件描述".to_string());
        return;
    }
    let size = candidate.image.width();
    match core::save(&s.dir, &slug, size, &candidate.image) {
        Ok(path) => {
            s.assets = load_assets(&s.dir);
            let index = s.assets.iter().position(|a| a.path == path).unwrap_or(0);
            s.select(index);
            s.candidates.clear();
            s.status = Status::Done(format!("已保存 {}", path.file_name().unwrap_or_default().to_string_lossy()));
        }
        Err(err) => s.status = Status::Error(err),
    }
}

/// 导出目标：Godot 工程根目录。默认放在素材目录隔壁的 `godot/`。
fn godot_dir(dir: &Path) -> PathBuf {
    if let Ok(target) = std::env::var("JUSTANIMATE_GODOT") {
        return PathBuf::from(target);
    }
    dir.parent().unwrap_or(Path::new(".")).join("godot")
}

/// 给选中的素材设置动效（None 表示恢复静态）。
pub fn set_animation(s: &mut State, motion: Option<core::Motion>) {
    let Some(asset) = s.assets.get(s.selected) else { return };
    let path = asset.path.clone();
    let animation = motion.map(|motion| core::Animation::motion(motion, core::DEFAULT_FRAMES));
    match core::write_animation(&path, animation) {
        Ok(()) => {
            s.assets = load_assets(&s.dir);
            let index = s.assets.iter().position(|a| a.path == path).unwrap_or(0);
            s.select(index);
            s.status = Status::Done(match animation {
                Some(animation) => format!("已设置动效：{}", animation.label()),
                None => "已恢复静态".to_string(),
            });
        }
        Err(err) => s.status = Status::Error(err),
    }
}

/// 给选中的素材设置逐帧：帧数按「宽 / 高」推出来，所以素材得是横条图（ja-frames 的输出）。
pub fn set_strip_animation(s: &mut State) {
    let Some(asset) = s.assets.get(s.selected) else { return };
    let path = asset.path.clone();
    let frames = match image::open(&path) {
        Ok(img) => {
            let (w, h) = (img.width(), img.height());
            if h == 0 || w <= h || w % h != 0 {
                s.status = Status::Error(format!(
                    "{}×{} 不是横条图：宽要是高的整数倍（先用 ja-frames 拼帧）",
                    w, h
                ));
                return;
            }
            w / h
        }
        Err(err) => {
            s.status = Status::Error(format!("读 {} 失败：{err}", path.display()));
            return;
        }
    };
    match core::write_animation(&path, Some(core::Animation::strip(frames))) {
        Ok(()) => {
            s.assets = load_assets(&s.dir);
            let index = s.assets.iter().position(|a| a.path == path).unwrap_or(0);
            s.select(index);
            s.status = Status::Done(format!("已设置动效：逐帧 {frames} 帧"));
        }
        Err(err) => s.status = Status::Error(err),
    }
}

/// 把素材库整个导出成 atlas + .import + 每张一个资源。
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
            let name = format!("{}_{}", core::slug_of(&asset.path), asset.size);
            let frames = core::frames_of(&image, asset.animation);
            Some(justanimate_export::Item { name, frames })
        })
        .collect();

    match justanimate_export::write_project(&godot_dir(&s.dir), &items) {
        Ok(out) => {
            s.status = Status::Done(format!(
                "已导出 {} 个素材（{} 个带动效）到 {}（{}×{}）",
                out.resources.len(),
                out.animated,
                out.dir.display(),
                out.width,
                out.height
            ));
        }
        Err(err) => s.status = Status::Error(err),
    }
}

/// 素材目录。开发时从仓库根或 `app/` 启动都能找到；装成 `.app` 从 Finder 启动时没有工作目录，
/// 就用用户目录下的素材库（安装时把那里指到仓库的 `output/sprites`）。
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
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join("Library/Application Support/justanimate/sprites")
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
            pixels: asset.frame(0).clone(),
            score: scores[i],
        })
        .collect();
    s.picked = 0;
}

/// 快照场景：批量跑到一半的样子（`--scene batch`）。
fn with_batch(s: &mut State) {
    s.subject = TextEdit::new("a rusty water can\na wooden supply crate\na broken handheld radio\na dented tin can");
    s.status = Status::Running;
    *s.progress.lock().unwrap() = Progress {
        done: 2,
        total: 4,
        current: "a broken handheld radio".to_string(),
    };
}

fn main() {
    let mut spec = AppSpec::<State> {
        scenes: &[
            ("candidates", with_candidates as fn(&mut State)),
            ("batch", with_batch as fn(&mut State)),
        ],
        ..AppSpec::new("justanimate", (1040.0, 720.0), State::default, view::view)
    };
    spec.setup = Some(|s: &mut State, waker: Waker| {
        s.latest.set_waker(waker.clone());
        s.waker = Some(waker);
    });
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

    fn write_sprite(dir: &Path, name: &str, size: u32, color: [u8; 4]) {
        let mut img = image::RgbaImage::from_pixel(size, size, image::Rgba([0, 0, 0, 0]));
        img.put_pixel(0, 0, image::Rgba(color));
        img.save(dir.join(name)).unwrap();
    }

    /// 横条图：每帧在左上角点一个不同颜色，用来确认切帧没串位
    fn write_strip(dir: &Path, name: &str, frames: u32, size: u32) {
        let mut sheet = image::RgbaImage::from_pixel(size * frames, size, image::Rgba([0, 0, 0, 0]));
        for i in 0..frames {
            sheet.put_pixel(i * size, 0, image::Rgba([i as u8 * 20, 0, 0, 255]));
        }
        sheet.save(dir.join(name)).unwrap();
    }

    #[test]
    fn list_shows_one_row_per_sprite_and_click_selects() {
        let dir = temp_dir("list");
        write_sprite(&dir, "a_rusty_water_can_64.png", 64, [200, 100, 50, 255]);
        write_sprite(&dir, "a_wooden_supply_crate_64.png", 64, [120, 80, 40, 255]);

        let state = State::load(&dir);
        assert_eq!(state.assets.len(), 2);
        assert_eq!(state.assets[0].name, "a rusty water can");
        assert_eq!(state.assets[0].size, 64);
        assert_eq!(state.assets[0].animation, None, "默认没有动效");

        let mut rt = Runtime::new(state, view::view, (900.0, 660.0), Env { system_dark: true, scale: 2.0 });
        rt.frame(0.0);
        assert!(rt.find("card-0").is_some());
        assert!(rt.find("card-1").is_some());

        let (x, y) = rt.find("card-1").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..6 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.state.selected, 1, "点第二行应该选中它");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn size_chip_changes_the_target_size() {
        let dir = temp_dir("size");
        write_sprite(&dir, "a_rusty_water_can_64.png", 64, [1, 2, 3, 255]);
        let mut rt = Runtime::new(State::load(&dir), view::view, (900.0, 660.0), Env { system_dark: true, scale: 2.0 });
        rt.frame(0.0);
        assert_eq!(rt.state.size, 64);

        let (x, y) = rt.find("size-32").expect("尺寸按钮要在布局里");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..6 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.state.size, 32);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn animation_chip_writes_the_sidecar() {
        let dir = temp_dir("anim");
        write_sprite(&dir, "a_lantern_64.png", 64, [9, 9, 9, 255]);

        let mut rt = Runtime::new(State::load(&dir), view::view, (900.0, 660.0), Env { system_dark: true, scale: 2.0 });
        rt.frame(0.0);
        assert_eq!(rt.state.assets[0].animation, None);

        let (x, y) = rt.find("anim-bob").expect("动效按钮要在布局里");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..6 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(
            rt.state.assets[0].animation,
            Some(core::Animation::Motion(core::Motion::Bob, core::DEFAULT_FRAMES))
        );
        assert!(dir.join("a_lantern_64.anim").exists(), "要写出边车文件");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strip_chip_reads_the_frame_count_from_the_sheet() {
        let dir = temp_dir("strip");
        write_strip(&dir, "walk_16.png", 8, 16);

        let mut rt = Runtime::new(State::load(&dir), view::view, (900.0, 660.0), Env { system_dark: true, scale: 2.0 });
        rt.frame(0.0);
        assert_eq!(rt.state.assets[0].animation, None);

        let (x, y) = rt.find("anim-strip").expect("逐帧按钮要在布局里");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..6 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.state.assets[0].animation, Some(core::Animation::Strip(8)));
        assert_eq!(
            std::fs::read_to_string(dir.join("walk_16.anim")).unwrap(),
            "strip 8\n"
        );
        // 预览从第 0 帧开始，整张横条不会被压扁
        assert_eq!(rt.state.assets[0].frames.len(), 8, "横条要切成 8 帧");
        assert_eq!(rt.state.assets[0].frame(0).size(), (16, 16));

        // 五个 chip 都在检查器里、不越出窗口（检查器窄，分两行排）
        for key in ["anim-none", "anim-bob", "anim-pulse", "anim-flicker", "anim-strip"] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} 不在布局里"));
            assert!(x > 0.0 && x < 900.0 && y > 0.0 && y < 660.0, "{key} 跑到窗口外了：{x},{y}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_plays_the_frames_at_the_export_frame_rate() {
        let dir = temp_dir("play");
        write_strip(&dir, "walk_16.png", 8, 16);
        std::fs::write(dir.join("walk_16.anim"), "strip 8\n").unwrap();

        let mut rt = Runtime::new(State::load(&dir), view::view, (900.0, 660.0), Env { system_dark: true, scale: 2.0 });
        rt.poll = Some(poll);
        rt.frame(0.0);
        assert_eq!(rt.state.preview_frame, 0);

        // 导出是 8 fps，所以 1/8 秒换一帧
        let step = 1.0 / f64::from(justanimate_export::ANIM_SPEED);
        rt.frame(step);
        assert_eq!(rt.state.preview_frame, 1, "一拍之后该到第 1 帧");
        rt.frame(step);
        assert_eq!(rt.state.preview_frame, 2);
        // 不到一拍不换帧
        rt.frame(step * 0.4);
        assert_eq!(rt.state.preview_frame, 2);
        // 转满一圈回到第 0 帧
        for _ in 0..6 {
            rt.frame(step);
        }
        assert_eq!(rt.state.preview_frame, 0, "8 帧循环");

        // 静态素材不该要求重画
        let still = temp_dir("still");
        write_sprite(&still, "a_lantern_16.png", 16, [9, 9, 9, 255]);
        let mut rt = Runtime::new(State::load(&still), view::view, (900.0, 660.0), Env { system_dark: true, scale: 2.0 });
        rt.poll = Some(poll);
        rt.frame(0.0);
        rt.frame(1.0);
        assert_eq!(rt.state.preview_frame, 0);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&still);
    }

    #[test]
    fn tags_round_trip_to_the_library_folder() {
        let dir = temp_dir("tags");
        write_sprite(&dir, "a_lantern_64.png", 64, [9, 9, 9, 255]);
        let mut state = State::load(&dir);
        state.select(0);
        state.tag_input = TextEdit::new("道具, 照明");
        save_tags(&mut state);

        let saved = core::load_tags(&dir);
        assert_eq!(
            saved.get("a_lantern").cloned().unwrap_or_default(),
            vec!["道具".to_string(), "照明".to_string()],
            "标签要按 slug 落盘"
        );

        // 重新打开还能读回来，选中时填进输入框
        let mut again = State::load(&dir);
        assert_eq!(again.tags.get("a_lantern").map(Vec::len), Some(2));
        again.select(0);
        assert_eq!(again.tag_input.text, "道具,照明");

        // 清空就删掉这一条
        again.tag_input = TextEdit::new("  ");
        save_tags(&mut again);
        assert!(core::load_tags(&dir).get("a_lantern").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_moves_the_sprite_out_of_the_library() {
        let dir = temp_dir("delete");
        write_sprite(&dir, "zz_temp_lantern_64.png", 64, [9, 9, 9, 255]);
        write_sprite(&dir, "zz_temp_crate_64.png", 64, [8, 8, 8, 255]);
        let mut state = State::load(&dir);
        assert_eq!(state.assets.len(), 2);

        // 列表按文件名排序，记住第 0 个到底是哪个
        let doomed = state.assets[0].path.clone();
        let survivor = state.assets[1].path.clone();
        state.select(0);
        delete_selected(&mut state);

        assert_eq!(state.assets.len(), 1, "删完列表要刷新");
        assert!(!doomed.exists(), "选中的文件要移走：{}", doomed.display());
        assert!(survivor.exists(), "别的素材不能动");
        assert_eq!(state.assets[0].path, survivor);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_a_candidate_writes_the_file_and_refreshes_the_list() {
        let dir = temp_dir("save");
        let mut state = State::load(&dir);
        state.subject = TextEdit::new("A Rusty Water Can!");
        state.candidates.push(Candidate {
            image: image::RgbaImage::from_pixel(32, 32, image::Rgba([10, 20, 30, 255])),
            pixels: Pixels::new(),
            score: 1.0,
        });

        save_picked(&mut state);

        let saved = dir.join("a_rusty_water_can_32.png");
        assert!(saved.exists(), "尺寸从图本身来：{}", saved.display());
        assert_eq!(state.assets.len(), 1);
        assert_eq!(state.assets[0].size, 32);
        assert!(state.candidates.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_writes_an_atlas_and_one_resource_per_sprite() {
        let root = temp_dir("export");
        let sprites = root.join("sprites");
        std::fs::create_dir_all(&sprites).unwrap();
        write_sprite(&sprites, "a_rusty_water_can_64.png", 64, [200, 100, 50, 255]);
        write_sprite(&sprites, "a_wooden_supply_crate_32.png", 32, [120, 80, 40, 255]);
        // 8 帧 32px 走路横条：256×32
        write_strip(&sprites, "a_walker_32.png", 8, 32);
        std::fs::write(sprites.join("a_walker_32.anim"), "strip 8\n").unwrap();

        let mut state = State::load(&sprites);
        export_to_godot(&mut state);

        let out = root.join("godot/justanimate");
        assert!(out.join("atlas.png").exists());
        assert!(out.join("atlas.png.import").exists());
        let tres = std::fs::read_to_string(out.join("items/a_rusty_water_can_64.tres")).unwrap();
        assert!(tres.contains("region = Rect2(0, 0, 64, 64)"), "{tres}");
        // 横条图要切成 8 个独立帧的 SpriteFrames，不是一张压扁的 AtlasTexture。
        // 文件名排序把 walker 排在 crate 前面，所以它占 64..320，crate 被挤到 320。
        let walker = std::fs::read_to_string(out.join("items/a_walker_32.tres")).unwrap();
        assert!(walker.contains("type=\"SpriteFrames\""), "{walker}");
        assert_eq!(walker.matches("id=\"AtlasTexture_").count(), 8, "8 帧");
        assert!(walker.contains("region = Rect2(64, 0, 32, 32)"), "第 0 帧：{walker}");
        assert!(walker.contains("region = Rect2(288, 0, 32, 32)"), "第 7 帧：{walker}");

        let small = std::fs::read_to_string(out.join("items/a_wooden_supply_crate_32.tres")).unwrap();
        assert!(small.contains("region = Rect2(320, 0, 32, 32)"), "{small}");
        assert!(matches!(state.status, Status::Done(_)));

        let _ = std::fs::remove_dir_all(&root);
    }
}

