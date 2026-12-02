# justanimate

本地、免费、agent 可驱动的像素游戏素材生产线。一条描述进，一张能直接放进 Godot 的 sprite 出。

*Local, free, agent-driven pixel art asset pipeline for game development.*

![界面](docs/screenshot.png)

## 它解决什么

用 ComfyUI 生成像素素材，最后 200 米最烦：背景抠不干净、缩到 32px 糊成一团、色板花掉、
导进引擎还要手摆图集。这个项目把那 200 米自动化：

```
描述 → ComfyUI 出图 → 抠图 → 裁切 → 面积平均缩放 → 色板量化 → 32/64px png
                                                              ↓
                                              Godot: atlas.png + .import + AtlasTexture
```

## 三个入口

| 入口 | 用途 |
|---|---|
| `ja-pixel`（CLI） | 把任意一张图变成 sprite：`ja-pixel output/x.png --sizes 32,64` |
| `app/`（Rune 界面） | 素材列表 + 预览 + 单张生成 + **多行批量** + 导出 Godot |
| `justanimate-mcp`（MCP 服务器） | 让 AI 不打开界面直接生成、挑选、存库、导出 |

MCP 工具：`generate_sprite`（出 N 个候选，返回图片和分数）、`generate_batch`（一批描述各取最优直接存库）、
`save_sprite`、`list_sprites`、`export_godot`。

成品尺寸可选 **32 / 64 / 128**，尺寸写在文件名后缀里（`a_rusty_water_can_64.png`），
素材库可以同时放同一物件的多个尺寸。

![候选](docs/candidates.png)

## 快速开始

前置：macOS（抠图用系统 Vision）、[ComfyUI](https://github.com/comfyanonymous/ComfyUI) 带
[Z-Image-Turbo](https://huggingface.co/Comfy-Org/Z-Image-Turbo) 和
[pixel-art LoRA](https://huggingface.co/tarn59/pixel_art_style_lora_z_image_turbo)、Rust、[uv](https://docs.astral.sh/uv/)。

模型用 `scripts/fetch-verified.sh` 下，它会强制校验 SHA256（HF 的 LFS 大文件下坏过两次，
文件大小对但内容不对，不校验会白白排查半天）。

```sh
# 1. 确认 ComfyUI 在跑
curl -s http://127.0.0.1:8188/system_stats | head -c 60

# 2. 打开界面：输入描述点「生成」出 4 个候选挑一张；
#    一行一个描述点「批量生成」，每个主题自动取最优存库，
#    最高分低于 0.6 说明这批全废，不存，会提示重跑
cargo run --manifest-path app/Cargo.toml

# 3. 已经有图了？直接跑后处理
cargo run -p justanimate-pixel --bin ja-pixel -- output/x.png --sizes 32,64

# 4. 或者让 AI 用（MCP 服务器，见 crates/justanimate-mcp/README.md）
amp mcp add justanimate --env JUSTANIMATE_SPRITES=$PWD/output/sprites -- $PWD/target/debug/justanimate-mcp
```

`scripts/` 里有一份等价的 Python 实现，只作对照和算法试验田（两边跑同样输入，像素差异 0.39%，
全在边缘）。见 [scripts/README.md](scripts/README.md)。

## 三个关键决定

这些是踩过坑才定下来的，写在这里省得后来人重走：

1. **缩放用面积平均（Pillow `BOX` 语义），不能用 NEAREST。** LoRA 出的“像素”在源图里
   每格 6–8px，NEAREST 硬缩到 64px 等于随机抽样，出来全是噪点。
2. **抠图用 macOS Vision 的前景分割（`VNGenerateForegroundInstanceMaskRequest`），不是按颜色抠。**
   模型会画阴影、渐变、纯色底板，颜色法去不干净。非 macOS 会回退到颜色抠图。
3. **一次出 4 个候选再打分。** 模型仍可能无视“单个物件”出整张网格；Vision 返回的
   实例数是判断网格的硬信号，配合包围盒占比把网格和多物件压下去，人（或 AI）再从候选里挑。
4. **模型用 Z-Image-Turbo，不用 SDXL。** 8 步、CFG 1，1024² 单张约 1–5 分钟。实测同样的提示词，
   抠图 purity 1.00 / 单实例 / 评分 0.90，SDXL 那边是 0.66 / 2 个实例 / 0.66。代价是慢一倍。
   **CFG 是 1，负面提示词不起作用**——想排除网格、多物件，只能靠正面描述写清楚。

![SDXL 和 Z-Image 的同一提示词对比](docs/zimage-vs-sdxl.png)

## 动效

选中素材，点「动效」里的 **浮动 / 呼吸 / 闪烁 / 逐帧**，就会在旁边写一个 `.anim` 文件
（例如 `flicker 4`、`strip 8`），导出时自动变成 Godot 的 `SpriteFrames`（AnimatedSprite2D 直接挂）。

![动效](docs/animation.png)

前三种**不是**再让模型生成一遍帧——扩散模型出多帧之间的一致性靠不住，腿会乱、颜色会跳。
做法是拿同一张 sprite 做确定性形变：

| 动效 | 做什么 | 适合 |
|---|---|---|
| `bob` | 上下平移（幅度随尺寸，64px 浮动 2px） | 角色待机 |
| `pulse` | 呼吸缩放 ±8% | 拾取物、可交互提示 |
| `flicker` | 亮度 1.0 → 0.8 → 0.6 → 0.8 循环 | 火光、灯光、能量 |
| `strip 8` | 把横条图切成 8 帧逐帧播放（下面那节） | 走路、特效 |

前三种第 0 帧就是原图，所以循环接得上，静态预览也不会跳。`strip` 的帧数要和横条图对得上：
点「逐帧」时按「宽 / 高」推出来，`set_animation` 会校验，对不上直接报错。

选中带动效的素材，预览就按导出用的帧率（8 fps）循环播放，看到的就是进游戏后的样子。
静态素材不排帧，窗口照旧闲着不重画。

## 逐帧动画（Blender 重定向）

走路这类真动作不走扩散模型，走「骨架 + 重定向」：RigAnything 给角色图打骨架，Mixamo 系动作重定向上去，
Blender 无头渲染成帧，`ja-frames` 做跨帧对齐和像素化。

```sh
# 1. 给角色打骨架（RigAnything 的 Mac 移植见 docs/riganything-mac-port.md）
# 2. 重定向 + 渲染 8 帧：512²、透明底、正交相机
blender -b --factory-startup --python scripts/blender/retarget_walk.py -- \
    character_rig.glb walk_source.glb /tmp/walk --view side --frames 8
# 3. 对齐 + 像素化，出 8 帧横条
cargo run -p justanimate-pixel --bin ja-frames -- output/sprites/walk_64.png /tmp/walk_0[0-7].png --size 64
# 4. 在界面里选中它点「逐帧」，导出时就是 8 帧 SpriteFrames
```

对齐是这一步的关键：每帧各自裁切居中，动画就抖。`ja-frames` 用「所有帧内容的并集 + 脚底中点锚点」，
统一缩放后落到同一张画布上——实测 8 帧脚底基线全部锁在同一行，帧间只剩姿势变化。

![走路 8 帧](docs/walk-strip.png)

三个踩过的坑：

- **位移增量只在骨架空间算**（`delta = pose.matrix @ rest.matrix_local⁻¹`），且只取朝向、位置沿用当前值。
  设完整矩阵会把子骨拽离父骨，网格炸成一根线。
- **采样要覆盖整个循环**（`cycle = f1 - f0 + 1`，末帧与首帧等价），按 `(f1-f0)//n` 步进会只采半个循环，接不上。
- **走路用侧视**。腿是前后摆的，正面机位剪影几乎不变，看着像没动。

## Godot 产物

界面右上点「导出到 Godot」（写进 `output/godot/`），或让 AI 调 MCP 的 `export_godot`。
想直接写进真工程，把目标指到工程根：

```sh
JUSTANIMATE_GODOT=/path/to/godot-project   # 界面和 MCP 都认这个变量
```

```
<project>/justanimate/
  atlas.png            全部素材按网格排好
  atlas.png.import     无损、不生成 mipmap、不动 alpha 边缘
  items/<slug>_<size>.tres   静态是 AtlasTexture，带动效的是 SpriteFrames
```

`.import` 只写像素画需要的参数，`uid` / `path` / `dest_files` 交给 Godot 首次扫描补全
（Godot 4.7 实测：导入无警告，纹理像素与源文件完全一致）。

![atlas](docs/atlas.png)

## 仓库结构

```
crates/
  justanimate-pixel    后处理纯函数 + Vision 抠图 + ja-pixel CLI
  justanimate-engine   ComfyUI 适配器（/prompt → /history → /view）
  justanimate-core     流水线编排、素材库扫描、slug
  justanimate-export   Godot 产物：atlas / .import / AtlasTexture
  justanimate-mcp      MCP 服务器（stdio）
app/                   Rune 桌面界面（独立包，pin 了 rune 的 [patch.crates-io]）
  icons/               图标用的四张素材（流水线真跑出来的 64px 产物）
scripts/               Python 对照实现 + Blender 重定向 + 打包脚本
PLAN.md                设计与取舍
```

## 安装到本机

```sh
scripts/install-app.sh          # 打 release，套 Info.plist，装进 /Applications
```

版本号取 `app/Cargo.toml`。从 Finder 启动时没有工作目录，素材库落在
`~/Library/Application Support/justanimate/sprites`，安装脚本会把那里软链到仓库的 `output/sprites`。

图标用 `scripts/make-icon.py` 生成：默认取 `app/icons/` 里第一张素材铺满画幅，
`--atlas` 则拼成 2×2 图集。改完重新跑安装脚本即可。

## 现状与限制

- 自动打分能压掉“网格 / 多物件”和“整个画框没抠干净”（前景占比 > 0.6），但认不出小面积的底板——
  单张生成时人挑一下；批量是自动取最优，遇到小底板需要回头单独重跑。
  批量的最高分低于 0.6 时不存，直接标出来建议重跑。
- 动效只有程序化形变；真动作目前只有走路一条链路（Blender 重定向 → 8 帧），需要本机装 Blender 和 RigAnything，攻击/跳跃还没有动作源。
- 只做单物件：没有 tileset（无缝拼接）、没有 UI 九宫格、没有场景背景。
- 32×32 对细节多的物件偏小，64×64 更稳。
- ComfyUI 是外部依赖，本项目不启动它。

## License

MIT
