#!/usr/bin/env bash
# 把 app/ 打成本机的 justanimate.app 装进 /Applications，并把素材库指到仓库的 output/sprites。
#
# 用法：scripts/install-app.sh [版本号]     默认取 app/Cargo.toml 里的 version
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/app/Cargo.toml" | head -1)}"
dest="/Applications/justanimate.app"
support="$HOME/Library/Application Support/justanimate"

cargo build --release --manifest-path "$root/app/Cargo.toml"

rm -rf "$dest"
mkdir -p "$dest/Contents/MacOS" "$dest/Contents/Resources"
cp "$root/app/target/release/app" "$dest/Contents/MacOS/justanimate"
if [ -f "$root/app/icon.icns" ]; then
  cp "$root/app/icon.icns" "$dest/Contents/Resources/AppIcon.icns"
fi

cat > "$dest/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>justanimate</string>
  <key>CFBundleDisplayName</key><string>justanimate</string>
  <key>CFBundleIdentifier</key><string>com.justdoswift.justanimate</string>
  <key>CFBundleExecutable</key><string>justanimate</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
</dict>
</plist>
PLIST

# 本机自用，临时签名就够，省得 Gatekeeper 因为没签名拒绝
codesign --force --sign - "$dest" >/dev/null 2>&1 || true

# 从 Finder 启动时没有工作目录，素材库落在用户目录下，指到仓库里那份
mkdir -p "$support"
if [ ! -e "$support/sprites" ]; then
  ln -s "$root/output/sprites" "$support/sprites"
fi

echo "装好了：${dest}（版本 ${version}）"
echo "素材库：${support}/sprites -> $(readlink "$support/sprites" || echo '(已存在，未改)')"
