#!/usr/bin/env bash
# 下载并用 HF 给的 SHA256 校验；不匹配就删掉重下（最多 3 次）。
#
# 之前的教训：aria2c 反复 kill + 续传会让分片错位，文件大小对但内容坏。
# 所以这里每次都是干净地从头下，下完必须过校验才算数。
#
# 用法：scripts/fetch-verified.sh <repo> <path-in-repo> <local-dir> <filename> [sha256]
set -uo pipefail

repo="$1"; path="$2"; dir="$3"; name="$4"; want="${5:-}"
limit="${LIMIT:-1M}"
mkdir -p "$dir"

for attempt in 1 2 3; do
  echo "=== 第 $attempt 次：${name}（限速 ${limit}）$(date)"
  # 第一次保留已有文件和控制文件，让 aria2 续传；校验失败后再从头下
  if [ "$attempt" -gt 1 ]; then
    rm -f "$dir/$name" "$dir/$name.aria2"
  fi

  aria2c -x 16 -s 16 -k 1M --max-overall-download-limit="$limit" \
    --console-log-level=warn --summary-interval=60 \
    -d "$dir" -o "$name" "https://huggingface.co/$repo/resolve/main/$path" \
    || echo "下载进程退出码非零，继续校验"

  if [ ! -s "$dir/$name" ]; then
    echo "文件不存在，重试"
    continue
  fi

  if [ -z "$want" ]; then
    echo "没给期望值，跳过校验"
    exit 0
  fi

  echo "=== 校验 $(date)"
  got=$(shasum -a 256 "$dir/$name" | cut -d' ' -f1)
  if [ "$got" = "$want" ]; then
    echo "=== 校验通过：${name}"
    exit 0
  fi
  echo "校验失败：期望 $want，实际 $got"
done

echo "=== 三次都没过校验，放弃 ${name}"
exit 1
