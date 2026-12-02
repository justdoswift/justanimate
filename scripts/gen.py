#!/usr/bin/env python3
"""调本地 ComfyUI 出一张像素风素材图，存到 output/。

用法:
    python3 scripts/gen.py "a rusty water can"
    python3 scripts/gen.py "a rusty water can" --seed 42 --size 512

风格模板固定写在 STYLE 里，命令行只传物件本身，保证一批素材风格一致。
"""
import argparse
import json
import time
import urllib.parse
import urllib.request
import uuid
from pathlib import Path

API = "http://127.0.0.1:8188"
OUT = Path(__file__).resolve().parent.parent / "output"
OUT.mkdir(exist_ok=True)

UNET = "z_image_turbo_bf16.safetensors"
CLIP = "qwen_3_4b.safetensors"
VAE = "ae.safetensors"
LORA = "pixel_art_style_z_image_turbo.safetensors"

# 单物件、居中、纯色底、少细节 —— 后处理才能切得干净、缩得清楚。
STYLE = (
    "pixel art game sprite, {subject}, one single object, isolated, "
    "full object in frame, simple flat shapes, minimal detail, thick dark outline, "
    "plain solid white background, post-apocalyptic wasteland, muted palette"
)
# Z-Image 的 CFG 是 1，负向分支不参与计算，所以没有负面提示词——
# 压掉网格/多物件只能靠 STYLE 里的正面描述写清楚。


def workflow(prompt: str, seed: int, size: int = 1024, count: int = 1) -> dict:
    return {
        "11": {"class_type": "UNETLoader", "inputs": {"unet_name": UNET, "weight_dtype": "default"}},
        "12": {
            "class_type": "CLIPLoader",
            "inputs": {"clip_name": CLIP, "type": "lumina2", "device": "default"},
        },
        "13": {"class_type": "VAELoader", "inputs": {"vae_name": VAE}},
        "14": {
            "class_type": "ModelSamplingAuraFlow",
            "inputs": {"model": ["11", 0], "shift": 3.0},
        },
        "15": {
            "class_type": "LoraLoaderModelOnly",
            "inputs": {"model": ["14", 0], "lora_name": LORA, "strength_model": 1.0},
        },
        "6": {
            "class_type": "TextEncodeZImageOmni",
            "inputs": {"clip": ["12", 0], "prompt": prompt, "auto_resize_images": True},
        },
        "7": {"class_type": "ConditioningZeroOut", "inputs": {"conditioning": ["6", 0]}},
        "5": {
            "class_type": "EmptySD3LatentImage",
            "inputs": {"width": size, "height": size, "batch_size": count},
        },
        "3": {
            "class_type": "KSampler",
            "inputs": {
                "model": ["15", 0],
                "positive": ["6", 0],
                "negative": ["7", 0],
                "latent_image": ["5", 0],
                "seed": seed,
                "steps": 8,
                "cfg": 1.0,
                "sampler_name": "res_multistep",
                "scheduler": "simple",
                "denoise": 1.0,
            },
        },
        "8": {"class_type": "VAEDecode", "inputs": {"samples": ["3", 0], "vae": ["13", 0]}},
        "9": {
            "class_type": "SaveImage",
            "inputs": {"images": ["8", 0], "filename_prefix": "justanimate"},
        },
    }


def post(path: str, data: dict) -> dict:
    req = urllib.request.Request(
        API + path,
        data=json.dumps(data).encode(),
        headers={"Content-Type": "application/json"},
    )
    return json.loads(urllib.request.urlopen(req, timeout=30).read())


def get(path: str) -> dict:
    return json.loads(urllib.request.urlopen(API + path, timeout=30).read())


def generate(subject: str, seed: int, size: int = 512, count: int = 1) -> list[Path]:
    """出一批图，返回落盘路径。"""
    prompt = STYLE.format(subject=subject)
    resp = post("/prompt", {"prompt": workflow(prompt, seed, size, count)})
    pid = resp["prompt_id"]
    print(f"prompt_id={pid} seed={seed} count={count}")

    for _ in range(600):
        time.sleep(1)
        history = get(f"/history/{pid}")
        if pid not in history:
            continue
        saved: list[Path] = []
        for node in history[pid]["outputs"].values():
            for img in node.get("images", []):
                query = urllib.parse.urlencode(
                    {"filename": img["filename"], "subfolder": img.get("subfolder", ""), "type": img["type"]}
                )
                data = urllib.request.urlopen(f"{API}/view?{query}", timeout=30).read()
                dst = OUT / f"{seed}_{img['filename']}"
                dst.write_bytes(data)
                saved.append(dst)
        return sorted(saved)
    raise SystemExit("timeout waiting for ComfyUI")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("subject", help="物件描述，例如 'a rusty water can'")
    ap.add_argument("--seed", type=int, default=None)
    ap.add_argument("--size", type=int, default=1024)
    ap.add_argument("--count", type=int, default=1)
    args = ap.parse_args()

    seed = args.seed if args.seed is not None else int(uuid.uuid4().int % (2**32))
    for path in generate(args.subject, seed, args.size, args.count):
        print(f"saved {path}")


if __name__ == "__main__":
    main()
