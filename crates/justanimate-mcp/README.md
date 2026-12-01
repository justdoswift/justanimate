# justanimate-mcp

把流水线包成 MCP 服务器（stdio），AI 不用打开界面就能生成素材、导出 Godot 产物。

## 工具

| 工具 | 作用 |
|---|---|
| `generate_sprite` | 调 ComfyUI 出 N 个候选，抠图、裁切、缩到指定尺寸并打分；返回每张的图片、分数和落盘路径 |
| `generate_batch` | 一批描述，每个取分最高的存进素材库；最高分低于 0.6 不存，标出来建议重跑 |
| `save_sprite` | 把选中的候选存进素材库（`<slug>_64.png`） |
| `list_sprites` | 列出素材库 |
| `set_animation` | 给素材设动效：`bob` / `pulse` / `flicker` / `none`，写进旁边的 `.anim` |
| `export_godot` | 导出 `atlas.png` + `.import` + 每张一个资源（静态 AtlasTexture，带动效 SpriteFrames） |

`generate_sprite` 会把候选写到磁盘再返回，AI 可以先看图再决定存哪张；
`save_sprite` 覆盖同名文件时会在返回里说明。尺寸取 32 / 64 / 128，写在文件名后缀里。

## 环境变量

| 变量 | 默认值 |
|---|---|
| `JUSTANIMATE_SPRITES` | `output/sprites` |
| `JUSTANIMATE_CANDIDATES` | `<素材目录>/../candidates` |
| `JUSTANIMATE_GODOT` | `<素材目录>/../godot` |
| `JUSTANIMATE_COMFY` | `http://127.0.0.1:8188` |

客户端启动服务器时的工作目录不确定，所以注册时用绝对路径传 `JUSTANIMATE_SPRITES`。

## 注册到 Amp

```sh
amp mcp add justanimate \
  --env JUSTANIMATE_SPRITES=$PWD/output/sprites \
  -- $PWD/target/debug/justanimate-mcp
```

排查：`amp mcp doctor`、`amp tools list`。

## 自己试

```sh
cargo test -p justanimate-mcp     # 会起真子进程走一遍 initialize / tools/list / tools/call
```
