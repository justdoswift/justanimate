# app

A Rune desktop application.

## 这是什么

justanimate 的界面：左边列出 `output/sprites/*_64.png`，右边预览选中的 sprite。
输入物件描述点「生成」，后台调本地 ComfyUI 出 4 个候选（抠图 + 缩到 64 + 打分），
点选一张再「保存到素材库」。

生成需要 ComfyUI 在 `127.0.0.1:8188` 跑着：

```sh
open -a "Comfy Desktop"
curl -s http://127.0.0.1:8188/system_stats | head -c 60
```

素材目录按顺序查找：`$JUSTANIMATE_SPRITES`、`./output/sprites`、`../output/sprites`。
所以在仓库根或 `app/` 里启动都能找到素材：

```sh
cargo run --manifest-path app/Cargo.toml      # 从仓库根
rune dev                                       # 从 app/，改 view.rs 会热更新
```

## 导出到 Godot

点右上「导出到 Godot」，写进 `output/godot/`（可用 `$JUSTANIMATE_GODOT` 指向你的工程根）：

```
godot/justanimate/
  atlas.png            全部素材按网格排好
  atlas.png.import     无损、不生成 mipmap、不动 alpha 边缘
  items/<slug>.tres    每张一个 AtlasTexture，region 指到 atlas 里
```

把这层 `justanimate/` 拷进 Godot 工程根即可；`.tres` 里的路径是 `res://justanimate/...`。
`.import` 只写关心的导入参数，Godot 首次扫描会补 remap/deps/uid。

## Develop

```sh
rune dev
```

Edit `src/view.rs` to see live updates. Struct/state or signature changes automatically trigger a rebuild and relaunch.

## Verify

```sh
rune check
cargo test
cargo run -- --snap preview.png --scene on
```

## Rune pin

Pinned to Rune `dev` revision `8705dbea5c4a`. Update `rune` and every `[patch.crates-io]` entry together, then run `rune check --pins-only`.
