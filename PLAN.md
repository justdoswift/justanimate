# justanimate

本地、免费、agent 可驱动的像素游戏素材生产线。
输入一批主题描述，输出可直接放进 Godot 的 png / atlas / 导入配置。

## 不做什么

- 不做扩散模型推理。Mac 上用 Rust 跑 SD 没有前途，引擎交给 Draw Things / ComfyUI。
- 不做像素手绘编辑器。修图交给 Aseprite。
- 不做 LoRA 训练（Draw Things 已内置）。

软件的价值在最后 200 米：把 AI 生成的图变成 Godot 里能直接用的素材。

## 架构

沿用 Rune 的分层：一个面向应用的 crate，其余每个 crate 只管一件事。

```
crates/
  justanimate         app 入口：runtime、窗口、路由
  justanimate-core    领域模型：Project / AssetSpec / Palette / Job
  justanimate-engine  生图后端 trait + 适配器（ComfyUI / Draw Things）
  justanimate-pixel   后处理纯函数：nearest 缩放、色板量化、描边、抠底
  justanimate-export  Godot 产物：png、.import、atlas、命名规范
  justanimate-ui      视图层，基于 rune / rune-kit
examples/             每个核心能力一个 headless 可跑的例子
assets/palettes/      色板 json（Endesga 32 等）
```

核心 crate 全部是纯函数或无状态逻辑，可以脱离 UI headless 跑，便于 agent 自测。

## 数据模型

```
Project {
  name
  canvas:    内部分辨率
  grid:      格子尺寸
  palette:   色板
  anchor:    风格锚图
  engine:    引擎配置
}

AssetSpec {
  id, prompt, negative, seed
  gen_size, final_size
  steps: [Scale, Quantize, Outline, Trim]
  outputs
}
```

`anchor` 是一等公民：生成时始终作为参考图喂给引擎，一致性靠它锁住。

## 流程

1. 建项目（色板 + 格子 + 引擎）
2. 出 / 选风格锚图
3. 批量录入 prompt（表格或 CSV）
4. 队列跑：引擎出图 → pixel 处理 → 落盘
5. 预览对比，单条重跑
6. 导出到 Godot 项目目录

## 引擎接入

```
trait Engine { fn generate(&self, spec: &AssetSpec) -> Result<Image>; }
```

- ComfyUIEngine：HTTP `/prompt` + `/history`，首选，生态稳定
- DrawThingsEngine：本机 HTTP API，需先验证可用性
- 以后可加 MLX 本地进程

## MVP

只跑通一条：一条 prompt 进，一张符合 Godot 导入规范的 32×32 png 出。
不做动画、不做编辑器、不做多引擎。

## 现状（2026-11-30）

- `crates/justanimate-pixel`：像素后处理的 Rust 实现——裁画框、macOS Vision 抠图（失败回退颜色抠图）、只留最大物件、包围盒裁切、Pillow 语义的面积平均缩放、中值滤波、Endesga 32 量化。带 `ja-pixel` CLI 和 9 个行为测试。
- `scripts/` 的 Python 版保留作对照：20 张候选图跑下来，两边输出像素差异 0.39%，全部落在边缘（±1 舍入引起的色板选择差异）。
- 已产出 5 个素材（水罐、防毒面具、木箱、豆罐头、手持电台），在 `output/sprites/`。
- `crates/justanimate-engine`：ComfyUI 适配器（`/prompt` → 轮询 `/history` → 拉 `/view`），节点图与 `scripts/gen.py` 一致。
- `app/` 是 Rune 界面：左边素材列表、右边预览；输入物件描述点「生成」出 4 个候选，点选保存；
  一行一个描述点「批量生成」，每个主题取最优直接存库。成品尺寸可选 32/64/128。
- `crates/justanimate-export`：把素材库打成 `atlas.png` + `.import` + 每张一个 `AtlasTexture`（`.tres`），界面右上「导出到 Godot」一键写盘。`.import` 只写像素画需要的参数，其余由 Godot 首次导入补全（已用 Godot 4.7 实测：导入无警告、纹理像素与源文件完全一致）。
- `crates/justanimate-core`：流水线编排（出候选、素材库扫描、slug），界面和 MCP 共用。
- `crates/justanimate-mcp`：MCP 服务器（stdio），五个工具 `generate_sprite` / `generate_batch` / `save_sprite` / `list_sprites` / `export_godot`，AI 不用开界面就能用。
- 动效：`bob` / `pulse` / `flicker` 三种确定性形变，配置写在素材旁的 `.anim`，导出成 Godot `SpriteFrames`。
- 尚未开始：真正的逐帧动画（走路/攻击）、tileset、UI 九宫格、候选的参数面板。
- 根 `Cargo.toml` 是 workspace，`exclude = ["app"]`——`app/` 保持 `rune new` 的独立包，`rune` 工具链照旧可用。

## 风险

- Rune 是 0.0.0-dev，API 在变，开发成本高
- 像素画布要用 shape / instanced quad 自己搭
- 引擎依赖外部 app，接口未经验证
