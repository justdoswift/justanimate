#!/usr/bin/env bash
# 下 Z-Image-Turbo 在 ComfyUI 里要用的四个文件。可重跑，断了会续传。
set -uo pipefail

M="$HOME/ComfyUI-Shared/models"
BASE="https://huggingface.co"
mkdir -p "$M/diffusion_models" "$M/text_encoders" "$M/vae" "$M/loras"

fetch() { # <url> <dir> <name>
  local url="$1" dir="$2" name="$3"
  # aria2 会预分配整个文件，所以光看文件非空会误判成已下完；
  # 控制文件还在就说明没下完，交给 -c 续传。
  if [ -s "$dir/$name" ] && [ ! -e "$dir/$name.aria2" ]; then
    echo "跳过（已存在）：$name"
    return 0
  fi
  echo "开始：$name"
  # 限速：默认 500 KiB/s，别把整条带宽占满。改 LIMIT 环境变量即可。
  aria2c -x 16 -s 16 -k 1M -c --console-log-level=warn --summary-interval=30 \
    --max-overall-download-limit="${LIMIT:-500K}" \
    -d "$dir" -o "$name" "$url" || echo "失败：$name"
}

fetch "$BASE/Comfy-Org/Z-Image-Turbo/resolve/main/split_files/vae/ae.safetensors" \
  "$M/vae" "ae.safetensors"
fetch "$BASE/Comfy-Org/Z-Image-Turbo/resolve/main/split_files/text_encoders/qwen_3_4b.safetensors" \
  "$M/text_encoders" "qwen_3_4b.safetensors"
fetch "$BASE/Comfy-Org/Z-Image-Turbo/resolve/main/split_files/diffusion_models/z_image_turbo_bf16.safetensors" \
  "$M/diffusion_models" "z_image_turbo_bf16.safetensors"
fetch "$BASE/tarn59/pixel_art_style_lora_z_image_turbo/resolve/main/pixel_art_style_z_image_turbo.safetensors" \
  "$M/loras" "pixel_art_style_z_image_turbo.safetensors"

echo "=== 完成"
ls -lh "$M/vae/ae.safetensors" "$M/text_encoders/qwen_3_4b.safetensors" \
       "$M/diffusion_models/z_image_turbo_bf16.safetensors" \
       "$M/loras/pixel_art_style_z_image_turbo.safetensors" 2>&1
