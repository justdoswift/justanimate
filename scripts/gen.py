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

CKPT = "sd_xl_base_1.0.safetensors"
LORA = "pixel-art-xl.safetensors"

# 单物件、居中、纯色底、少细节 —— 后处理才能切得干净、缩得清楚。
STYLE = (
    "pixel art game sprite, {subject}, one single object, isolated, "
    "full object in frame, simple flat shapes, minimal detail, thick dark outline, "
    "plain solid white background, post-apocalyptic wasteland, muted palette"
)
NEGATIVE = (
    "blurry, smooth gradient, photo, 3d render, antialiasing, low contrast, "
    "multiple objects, grid, sprite sheet, character sheet, collection, set, "
    "text, watermark, scenery, background detail, shadow"
)


def workflow(prompt: str, negative: str, seed: int, size: int = 512, count: int = 1) -> dict:
    return {
        "4": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": CKPT}},
        "10": {
            "class_type": "LoraLoader",
            "inputs": {
                "model": ["4", 0],
                "clip": ["4", 1],
                "lora_name": LORA,
                "strength_model": 1.0,
                "strength_clip": 1.0,
            },
        },
        "6": {"class_type": "CLIPTextEncode", "inputs": {"text": prompt, "clip": ["10", 1]}},
        "7": {"class_type": "CLIPTextEncode", "inputs": {"text": negative, "clip": ["10", 1]}},
        "5": {"class_type": "EmptyLatentImage", "inputs": {"width": size, "height": size, "batch_size": count}},
        "3": {
            "class_type": "KSampler",
            "inputs": {
                "model": ["10", 0],
                "positive": ["6", 0],
                "negative": ["7", 0],
                "latent_image": ["5", 0],
                "seed": seed,
                "steps": 25,
                "cfg": 7.0,
                "sampler_name": "dpmpp_2m",
                "scheduler": "karras",
                "denoise": 1.0,
            },
        },
        "8": {"class_type": "VAEDecode", "inputs": {"samples": ["3", 0], "vae": ["4", 2]}},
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
    resp = post("/prompt", {"prompt": workflow(prompt, NEGATIVE, seed, size, count)})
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
    ap.add_argument("--size", type=int, default=512)
    ap.add_argument("--count", type=int, default=1)
    args = ap.parse_args()

    seed = args.seed if args.seed is not None else int(uuid.uuid4().int % (2**32))
    for path in generate(args.subject, seed, args.size, args.count):
        print(f"saved {path}")


if __name__ == "__main__":
    main()
