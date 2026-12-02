#!/usr/bin/env python3
"""看 Z-Image 模型下载进度的本地网页。

    .venv/bin/python scripts/progress_server.py      # 然后打开 http://127.0.0.1:8765

aria2 会预分配整个文件，所以文件大小不可信——进度从下载日志里读，
完成与否看 aria2 的控制文件还在不在。
"""
import argparse
import json
import re
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

MODELS = Path.home() / "ComfyUI-Shared/models"
LOG = Path("/tmp/zimage-dl.log")

# 名字、子目录、字节数——顺序就是下载顺序
FILES = [
    ("ae.safetensors", "vae", 335_304_388),
    ("qwen_3_4b.safetensors", "text_encoders", 7_948_000_000),
    ("z_image_turbo_bf16.safetensors", "diffusion_models", 12_300_000_000),
    ("pixel_art_style_z_image_turbo.safetensors", "loras", 170_100_000),
]

LINE = re.compile(
    r"([\d.]+)([KMG])iB/([\d.]+)([KMG])iB\((\d+)%\)"
    r"(?:.*?DL:([\d.]+)([KMG])i?B)?"
    r"(?:.*?ETA:([^\]]+))?"
)
UNIT = {"K": 1 << 10, "M": 1 << 20, "G": 1 << 30}


def parse_log() -> dict[str, dict]:
    """每个文件最后一次的进度行。"""
    if not LOG.exists():
        return {}
    seen: dict[str, dict] = {}
    current = None
    for line in LOG.read_text(errors="ignore").splitlines():
        if line.startswith("开始："):
            current = line[3:].strip()
        elif line.startswith("跳过（已存在）："):
            current = line[8:].strip()
        elif current and "DL:" in line:
            m = LINE.search(line)
            if m:
                got, gu, tot, tu, pct, spd, su, eta = m.groups()
                seen[current] = {
                    "pct": int(pct),
                    "got_bytes": int(float(got) * UNIT[gu]),
                    "total_bytes": int(float(tot) * UNIT[tu]),
                    "speed": f"{spd} {su}iB/s" if spd else "",
                    "eta": (eta or "").strip(),
                }
    return seen


def snapshot() -> dict:
    progress = parse_log()
    files = []
    done_bytes = 0
    total_bytes = sum(f[2] for f in FILES)
    active_eta = ""

    for name, sub, size in FILES:
        path = MODELS / sub / name
        ctrl = path.with_suffix(path.suffix + ".aria2")
        info = progress.get(name, {})
        if path.exists() and not ctrl.exists() and path.stat().st_size > 0:
            state, pct = "done", 100
            got = size
        elif path.exists() or info:
            state = "downloading" if info else "waiting"
            pct = info.get("pct", 0)
            got = info.get("got_bytes", 0)
            if state == "downloading" and info.get("eta"):
                active_eta = info["eta"]
        else:
            state, pct, got = "waiting", 0, 0

        done_bytes += got
        files.append(
            {
                "name": name,
                "sub": sub,
                "state": state,
                "pct": pct,
                "size": f"{size / 1e9:.1f} GB",
                "speed": info.get("speed", ""),
                "eta": info.get("eta", ""),
            }
        )

    overall = round(done_bytes / total_bytes * 100, 1) if total_bytes else 0
    return {
        "files": files,
        "overall": overall,
        "overall_eta": active_eta,
        "finished": all(f["state"] == "done" for f in files),
        "updated": time.strftime("%H:%M:%S"),
        "total": f"{total_bytes / 1e9:.1f} GB",
        "done": f"{done_bytes / 1e9:.1f} GB",
    }


PAGE = """<!doctype html>
<html lang="zh">
<meta charset="utf-8">
<title>Z-Image 下载进度</title>
<style>
  :root { color-scheme: dark }
  body {
    margin: 0; padding: 48px 24px; background: #14161c; color: #e8e6e1;
    font: 15px/1.6 -apple-system, "PingFang SC", system-ui, sans-serif;
    display: flex; justify-content: center;
  }
  main { width: min(680px, 100%) }
  h1 { font-size: 19px; font-weight: 600; margin: 0 0 4px }
  .sub { color: #8b8b93; font-size: 13px; margin-bottom: 28px }
  .overall { margin-bottom: 32px }
  .bar { height: 10px; border-radius: 6px; background: #24262e; overflow: hidden }
  .bar > i { display: block; height: 100%; border-radius: 6px;
             background: linear-gradient(90deg, #4a7bd8, #6ea8fe); transition: width .4s }
  .row { display: flex; justify-content: space-between; font-size: 13px;
         color: #9a9aa4; margin-top: 8px; font-variant-numeric: tabular-nums }
  .file { padding: 14px 0; border-top: 1px solid #24262e }
  .file .head { display: flex; justify-content: space-between; gap: 12px;
                font-size: 13.5px; margin-bottom: 8px }
  .name { font-family: ui-monospace, SFMono-Regular, monospace; font-size: 12.5px }
  .meta { color: #8b8b93; white-space: nowrap; font-variant-numeric: tabular-nums }
  .done .name { color: #6fcf97 }
  .done .bar > i { background: #3f8f5f }
  .waiting { opacity: .45 }
  .pill { font-size: 11px; padding: 1px 7px; border-radius: 999px;
          background: #24262e; color: #9a9aa4; margin-left: 8px }
  .done .pill { background: #1e3a29; color: #6fcf97 }
  .downloading .pill { background: #1f2f4d; color: #6ea8fe }
  .fin { margin-top: 24px; padding: 14px 16px; border-radius: 10px;
         background: #1e3a29; color: #a9e5c3; font-size: 14px }
</style>
<main>
  <h1>Z-Image-Turbo</h1>
  <div class="sub" id="sub">正在读取…</div>

  <div class="overall">
    <div class="bar"><i id="obar" style="width:0"></i></div>
    <div class="row"><span id="oleft">—</span><span id="oright"></span></div>
  </div>

  <div id="files"></div>
  <div id="fin"></div>
</main>
<script>
const LABEL = { done: "完成", downloading: "下载中", waiting: "等待" };

async function tick() {
  let d;
  try {
    d = await (await fetch("/api", { cache: "no-store" })).json();
  } catch (e) {
    document.getElementById("sub").textContent = "连不上进度服务";
    return;
  }

  document.getElementById("sub").textContent =
    d.finished ? "全部下载完成" : `更新于 ${d.updated} · 每 2 秒刷新`;

  document.getElementById("obar").style.width = d.overall + "%";
  document.getElementById("oleft").textContent = `总进度 ${d.overall}%`;
  document.getElementById("oright").textContent =
    d.finished ? "" : `${d.done} / ${d.total}${d.overall_eta ? " · 剩余 " + d.overall_eta : ""}`;

  document.getElementById("files").innerHTML = d.files.map(f => `
    <div class="file ${f.state}">
      <div class="head">
        <span class="name">${f.name}<span class="pill">${LABEL[f.state] || f.state}</span></span>
        <span class="meta">${f.state === "done" ? f.size
          : f.state === "downloading" ? `${f.pct}% · ${f.speed}${f.eta ? " · " + f.eta : ""}`
          : f.size}</span>
      </div>
      <div class="bar"><i style="width:${f.state === "done" ? 100 : f.pct}%"></i></div>
    </div>`).join("");

  document.getElementById("fin").innerHTML = d.finished
    ? '<div class="fin">模型齐了，对比脚本会自动开始出图。</div>' : "";
}

tick();
setInterval(tick, 2000);
</script>
</html>
"""


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/api"):
            body = json.dumps(snapshot()).encode()
            ctype = "application/json"
        else:
            body = PAGE.encode()
            ctype = "text/html; charset=utf-8"
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=8765)
    args = ap.parse_args()
    server = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    print(f"http://127.0.0.1:{args.port}")
    server.serve_forever()


if __name__ == "__main__":
    main()
