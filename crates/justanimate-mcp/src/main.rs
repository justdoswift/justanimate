//! justanimate 的 MCP 服务器：让 AI 不打开界面就能生成素材、导出 Godot 产物。
//!
//! 传输是 stdio（换行分隔的 JSON-RPC）。stdout 只走协议，日志一律 eprintln。

use std::io::Cursor;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use schemars::JsonSchema;
use rmcp::{ErrorData, ServerHandler, ServiceExt, tool, tool_handler, tool_router, transport::stdio};
use serde::Deserialize;

/// 一次生成最多几张，避免把 ComfyUI 排到天荒地老。
const MAX_COUNT: u32 = 8;

#[derive(Clone)]
struct Config {
    sprites: PathBuf,
    candidates: PathBuf,
    godot: PathBuf,
    comfy: String,
}

impl Config {
    fn from_env() -> Self {
        let sprites = std::env::var("JUSTANIMATE_SPRITES")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("output/sprites"));
        let root = sprites.parent().unwrap_or(Path::new(".")).to_path_buf();
        Config {
            candidates: std::env::var("JUSTANIMATE_CANDIDATES")
                .map(PathBuf::from)
                .unwrap_or_else(|_| root.join("candidates")),
            godot: std::env::var("JUSTANIMATE_GODOT")
                .map(PathBuf::from)
                .unwrap_or_else(|_| root.join("godot")),
            comfy: std::env::var("JUSTANIMATE_COMFY")
                .unwrap_or_else(|_| "http://127.0.0.1:8188".to_string()),
            sprites,
        }
    }
}

#[derive(Clone)]
struct Justanimate {
    config: Config,
    tool_router: ToolRouter<Self>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct GenerateArgs {
    /// 物件描述，英文效果最好，例如 "a rusty water can"
    subject: String,
    /// 候选张数，默认 4
    #[serde(default)]
    count: Option<u32>,
    /// 随机种子；固定它可以复现同一批候选
    #[serde(default)]
    seed: Option<u64>,
    /// 成品边长，默认 64（可选 32 / 64 / 128）
    #[serde(default)]
    size: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct BatchArgs {
    /// 物件描述列表，一项一个素材
    subjects: Vec<String>,
    /// 每个主题出几张候选，默认 4
    #[serde(default)]
    count: Option<u32>,
    /// 成品边长，默认 64
    #[serde(default)]
    size: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SaveArgs {
    /// generate_sprite 返回的候选路径
    candidate: String,
    /// 存进素材库用的名字；默认沿用生成时的描述
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct AnimateArgs {
    /// 素材路径，例如 output/sprites/a_lantern_64.png
    sprite: String,
    /// 动效：bob（上下浮动）/ pulse（呼吸缩放）/ flicker（亮度闪烁）/ strip（横条图逐帧）/ none（恢复静态）
    motion: String,
    /// 循环帧数，默认 4；strip 时是横条图里的帧数
    #[serde(default)]
    frames: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ExportArgs {
    /// Godot 工程根目录；默认是素材目录隔壁的 godot/
    #[serde(default)]
    target: Option<String>,
}

fn text(message: impl Into<String>) -> ContentBlock {
    ContentBlock::text(message)
}

fn fail(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![text(message)])
}

fn png_block(image: &image::RgbaImage) -> Result<ContentBlock, ErrorData> {
    let mut buf = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .map_err(|e| ErrorData::internal_error(format!("编码 PNG 失败：{e}"), None))?;
    Ok(ContentBlock::image(
        base64::engine::general_purpose::STANDARD.encode(&buf),
        "image/png",
    ))
}

#[tool_router]
impl Justanimate {
    fn new(config: Config) -> Self {
        Self { config, tool_router: Self::tool_router() }
    }

    #[tool(
        description = "列出素材库里已有的 sprite：名称和文件路径",
        annotations(
            title = "列出素材",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_sprites(&self) -> Result<CallToolResult, ErrorData> {
        let items = justanimate_core::list(&self.config.sprites);
        if items.is_empty() {
            return Ok(CallToolResult::success(vec![text(format!(
                "{} 里还没有素材",
                self.config.sprites.display()
            ))]));
        }
        let mut lines = vec![format!("{} 个素材（{}）", items.len(), self.config.sprites.display())];
        for sprite in &items {
            lines.push(format!("- {}  {}", sprite.name, sprite.path.display()));
        }
        Ok(CallToolResult::success(vec![text(lines.join("\n"))]))
    }

    #[tool(
        description = "用本地 ComfyUI 生成像素素材：出 N 个候选，自动抠图、裁切、缩到 64 并打分，\
返回候选图片和落盘路径。挑好之后用 save_sprite 存进素材库。需要 ComfyUI 在跑。",
        annotations(
            title = "生成候选",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn generate_sprite(
        &self,
        Parameters(args): Parameters<GenerateArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let subject = args.subject.trim().to_string();
        if subject.is_empty() {
            return Ok(fail("subject 不能为空"));
        }
        let count = args.count.unwrap_or(justanimate_core::CANDIDATES).clamp(1, MAX_COUNT);
        let size = args.size.unwrap_or(justanimate_core::SPRITE_SIZE);
        let seed = args.seed.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64 % (1 << 32))
                .unwrap_or(42)
        });

        let comfy = self.config.comfy.clone();
        let work = subject.clone();
        let generated = tokio::task::spawn_blocking(move || {
            justanimate_core::generate_candidates(&comfy, &work, count, seed, size)
        })
        .await
        .map_err(|e| ErrorData::internal_error(format!("生成线程失败：{e}"), None))?;

        let candidates = match generated {
            Ok(list) => list,
            Err(err) => return Ok(fail(format!("生成失败：{err}"))),
        };

        let dir = self.config.candidates.join(format!("{}_{}", justanimate_core::slugify(&subject), seed));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return Ok(fail(format!("建目录 {} 失败：{e}", dir.display())));
        }

        let mut content = vec![text(format!(
            "「{subject}」出了 {} 个候选，seed={seed}。按顺序：分数、路径；随后每张的 64×64 图。",
            candidates.len()
        ))];
        for (i, candidate) in candidates.iter().enumerate() {
            let path = dir.join(format!("{i}_64.png"));
            if let Err(e) = candidate.image.save(&path) {
                return Ok(fail(format!("写 {} 失败：{e}", path.display())));
            }
            content.push(text(format!(
                "#{i}  score {:.2}  purity {:.2}  bbox {:.2}  instances {}  {}",
                candidate.score,
                candidate.metrics.purity,
                candidate.metrics.bbox_cov,
                candidate.metrics.instances,
                path.display()
            )));
            content.push(png_block(&candidate.image)?);
        }
        content.push(text("挑好一张后调用 save_sprite，candidate 传上面的路径。"));
        Ok(CallToolResult::success(content))
    }

    #[tool(
        description = "批量生成：每个描述出 N 个候选，取分最高的存进素材库（<slug>_<size>.png）。\
最高分低于 0.6 说明这批候选全废，不存、在结果里标出来建议重跑。\
适合一次做一批素材；要精挑单个物件用 generate_sprite。",
        annotations(
            title = "批量生成",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn generate_batch(
        &self,
        Parameters(args): Parameters<BatchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let subjects: Vec<String> = args
            .subjects
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if subjects.is_empty() {
            return Ok(fail("subjects 不能为空"));
        }
        let count = args.count.unwrap_or(justanimate_core::CANDIDATES).clamp(1, MAX_COUNT);
        let size = args.size.unwrap_or(justanimate_core::SPRITE_SIZE);

        let comfy = self.config.comfy.clone();
        let dir = self.config.sprites.clone();
        let outcomes = tokio::task::spawn_blocking(move || {
            justanimate_core::run_batch(&comfy, &dir, &subjects, count, size, |_, _, _| {})
        })
        .await
        .map_err(|e| ErrorData::internal_error(format!("批量线程失败：{e}"), None))?;

        let failed = outcomes.iter().filter(|o| o.saved.is_none()).count();
        let mut lines = vec![format!(
            "批量完成：{} 张成功，{} 张没存（每张 {}px）",
            outcomes.len() - failed,
            failed,
            size
        )];
        for outcome in &outcomes {
            match (&outcome.saved, &outcome.error) {
                (Some(path), _) => lines.push(format!("- {}  score {:.2}  {}", outcome.subject, outcome.score, path.display())),
                (None, Some(err)) => lines.push(format!("- {}  {}", outcome.subject, err)),
                (None, None) => lines.push(format!("- {}  FAILED", outcome.subject)),
            }
        }
        Ok(CallToolResult::success(vec![text(lines.join("\n"))]))
    }

    #[tool(
        description = "把 generate_sprite 选中的候选存进素材库（<slug>_<size>.png，尺寸取自图片）",
        annotations(
            title = "存入素材库",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn save_sprite(&self, Parameters(args): Parameters<SaveArgs>) -> Result<CallToolResult, ErrorData> {
        let source = PathBuf::from(args.candidate.trim());
        let image = match image::open(&source) {
            Ok(img) => img.to_rgba8(),
            Err(e) => return Ok(fail(format!("读不了 {}：{e}", source.display()))),
        };
        let slug = match args.name {
            Some(name) if !justanimate_core::slugify(&name).is_empty() => justanimate_core::slugify(&name),
            _ => justanimate_core::slugify(
                &source
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .map(|dir| dir.rsplit_once('_').map(|(head, _)| head.to_string()).unwrap_or_else(|| dir.to_string()))
                    .unwrap_or_else(|| "sprite".to_string()),
            ),
        };
        if slug.is_empty() {
            return Ok(fail("推不出名字，请显式传 name"));
        }
        if let Err(e) = std::fs::create_dir_all(&self.config.sprites) {
            return Ok(fail(format!("建目录 {} 失败：{e}", self.config.sprites.display())));
        }
        let dst = self.config.sprites.join(format!("{slug}_{}.png", image.width()));
        let replaced = dst.exists();
        if let Err(e) = image.save(&dst) {
            return Ok(fail(format!("写 {} 失败：{e}", dst.display())));
        }
        let verb = if replaced { "已覆盖" } else { "已保存" };
        Ok(CallToolResult::success(vec![text(format!("{verb} {}", dst.display()))]))
    }

    #[tool(
        description = "给素材设置动效：bob（上下浮动，角色待机）/ pulse（呼吸缩放，拾取物）/ \
flicker（亮度闪烁，火光灯光）/ strip（横条图逐帧，例如 ja-frames 拼的走路）/ none（恢复静态）。\
配置写进素材旁边的 .anim，导出时生效。",
        annotations(
            title = "设置动效",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn set_animation(
        &self,
        Parameters(args): Parameters<AnimateArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let sprite = PathBuf::from(args.sprite.trim());
        if !sprite.exists() {
            return Ok(fail(format!("找不到 {}", sprite.display())));
        }
        let frames = args.frames.unwrap_or(justanimate_core::DEFAULT_FRAMES);
        let animation = match args.motion.trim().to_ascii_lowercase().as_str() {
            "none" | "" => None,
            "strip" => {
                // 帧数要和横条图对得上，不然切出来的帧会串位
                let (w, h) = match image::open(&sprite) {
                    Ok(img) => (img.width(), img.height()),
                    Err(e) => return Ok(fail(format!("读 {} 失败：{e}", sprite.display()))),
                };
                if frames < 2 || h == 0 || w % h != 0 || w / h != frames {
                    return Ok(fail(format!(
                        "{} 是 {w}×{h}，切不出 {frames} 帧（宽要是 高×帧数，例如 512×64 是 8 帧）",
                        sprite.display()
                    )));
                }
                Some(justanimate_core::Animation::strip(frames))
            }
            other => match justanimate_core::Motion::parse(other) {
                Some(motion) => Some(justanimate_core::Animation::motion(motion, frames)),
                None => {
                    return Ok(fail(format!(
                        "不认识的动效：{other}（可选 bob / pulse / flicker / strip / none）"
                    )));
                }
            },
        };
        match justanimate_core::write_animation(&sprite, animation) {
            Ok(()) => Ok(CallToolResult::success(vec![text(match animation {
                Some(animation) => format!("{} 已设为 {}", sprite.display(), animation.label()),
                None => format!("{} 已恢复静态", sprite.display()),
            })])),
            Err(err) => Ok(fail(err)),
        }
    }

    #[tool(
        description = "把整个素材库导出到 Godot：atlas.png + .import + 每张一个资源\
（静态是 AtlasTexture，带动效的是 SpriteFrames）",
        annotations(
            title = "导出 Godot",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn export_godot(&self, Parameters(args): Parameters<ExportArgs>) -> Result<CallToolResult, ErrorData> {
        let items: Vec<justanimate_export::Item> = justanimate_core::list(&self.config.sprites)
            .into_iter()
            .filter_map(|sprite| {
                let image = image::open(&sprite.path).ok()?.to_rgba8();
                let name = format!("{}_{}", justanimate_core::slug_of(&sprite.path), sprite.size);
                let frames = justanimate_core::frames_of(&image, justanimate_core::read_animation(&sprite.path));
                Some(justanimate_export::Item { name, frames })
            })
            .collect();
        if items.is_empty() {
            return Ok(fail(format!("{} 里还没有素材", self.config.sprites.display())));
        }

        let target = args.target.map(PathBuf::from).unwrap_or_else(|| self.config.godot.clone());
        match justanimate_export::write_project(&target, &items) {
            Ok(out) => {
                let mut lines = vec![format!(
                    "导出 {} 个素材（{} 个带动效）到 {}（atlas {}×{}）",
                    out.resources.len(),
                    out.animated,
                    out.dir.display(),
                    out.width,
                    out.height
                )];
                lines.push(format!("- {}", out.atlas.display()));
                lines.push(format!("- {}.import", out.atlas.display()));
                for resource in &out.resources {
                    lines.push(format!("- {}", resource.display()));
                }
                lines.push("把这层 justanimate/ 拷进 Godot 工程根即可。".to_string());
                Ok(CallToolResult::success(vec![text(lines.join("\n"))]))
            }
            Err(err) => Ok(fail(err)),
        }
    }
}

#[tool_handler(
    router = self.tool_router,
    name = "justanimate",
    instructions = "本地像素素材生产线：generate_sprite 出候选、save_sprite 存进素材库、\
export_godot 导出 atlas 和 AtlasTexture。素材目录和 ComfyUI 地址由环境变量配置。"
)]
impl ServerHandler for Justanimate {}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = Justanimate::new(Config::from_env());
    eprintln!("justanimate-mcp: 素材 {}，ComfyUI {}", server.config.sprites.display(), server.config.comfy);
    let service = server.serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}
