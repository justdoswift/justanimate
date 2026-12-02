# scripts

本地像素素材流水线的原型脚本。三步，每步都能单独跑。

> 正式实现在 `crates/justanimate-pixel`（Rust，CLI 名 `ja-pixel`）。这里的 Python 版
> 是实现对照和算法试验田：两边跑同样的输入，输出像素差异 0.39%，且全在边缘。

## 环境

```bash
uv sync                      # 建 .venv（pillow / numpy / pyobjc-framework-Vision）
open -a "Comfy Desktop"      # ComfyUI 跑在 127.0.0.1:8188
curl -s http://127.0.0.1:8188/system_stats | head -c 80
```

## 一条命令出素材

```bash
.venv/bin/python scripts/sprite.py "a rusty water can" --count 4 --sizes 32,64
```

产物在 `output/sprites/`：

| 文件 | 内容 |
|---|---|
| `<slug>_32.png` / `_64.png` | 最终 sprite，透明底，已量化到 Endesga 32 |
| `<slug>_candidates.png` | 候选对照图，标了分数，红框是选中的 |
| `<slug>_raw.json` | 本次候选的源图清单 |

常用参数：

- `--count N`：一次出几个候选（一个 batch 出，4 张约 70 秒）
- `--pick N`：跳过自动打分，人工指定第 N 个候选
- `--reuse`：不重新生图，只重跑后处理（调抠图/量化参数时用）
- `--seed`：固定随机种子，结果可复现

## 单独使用

```bash
.venv/bin/python scripts/gen.py "a battered gas mask" --seed 11 --count 4
.venv/bin/python scripts/pixelate.py output/11_justanimate_00025_.png --sizes 32,64
```

## 处理链路

```
AI 出图(1024², Z-Image-Turbo) → 裁掉模型画的画框 → Vision 前景分割 → 只留最大物件
             → 包围盒裁成正方形 → 面积平均缩到目标尺寸 → 中值滤波 → 量化
```

几个关键决定：

- **抠图用 macOS Vision**（`VNGenerateForegroundInstanceMaskRequest`），不用按颜色抠。模型会画阴影、渐变、纯色底板，颜色法去不干净，Vision 一次到位；失败时回退到颜色抠图。
- **不能用 NEAREST 缩小**。LoRA 出的"像素"在源图里每格约 6–8px，NEAREST 从 380px 硬缩到 64px 等于随机抽样，出来全是噪点。要用 BOX 面积平均。
- **打分**：`purity`（最大连通块占比）× 画布占比修正。整张网格图的包围盒会铺满画布，直接判低分。
- **Vision 的实例数**是判断"网格图"的硬信号：单物件是 1，网格图是 4–6。

## 动画帧（Blender）

```bash
blender -b --factory-startup --python scripts/blender/retarget_walk.py -- \
    character_rig.glb walk_source.glb /tmp/walk --view side --frames 8
```

把动作源（Mixamo 系，带 `walk` 动作）重定向到 RigAnything 产出的骨架上，无头渲染 8 帧 512² 透明底。
对齐交给 Rust 的 `ja-frames` 做跨帧对齐（脚底锚点 + 并集画布），Python 这边不做重复实现。

## 已知限制

- 32×32 对细节多的物件偏小，图形会糊成一团；64×64 更稳。
- 自动打分只排除明显不合格的（网格、多物件），最终好不好还得人看候选图挑。
- 只处理单物件静图，不做动画、不做 atlas、没接 Godot 导入。
