#!/bin/zsh
# Builds "fiπ.app" in ./dist
set -e
cd "$(dirname "$0")"
# Strip local paths (home folder, project folder) from the compiled binary.
SEP=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME/.cargo/registry/src=/cargo${SEP}--remap-path-prefix=$HOME/.cargo/git=/cargo-git${SEP}--remap-path-prefix=$HOME/.rustup=/rustup${SEP}--remap-path-prefix=$PWD=/build${SEP}--remap-path-prefix=$HOME=/home"

# Universal binary (Apple Silicon + Intel) when the Intel target is installed.
cargo build --release --bin fip_player --target aarch64-apple-darwin
cargo build --release --bin make_icon
BIN=target/aarch64-apple-darwin/release/fip_player
if rustup target list --installed 2>/dev/null | grep -q x86_64-apple-darwin; then
  cargo build --release --bin fip_player --target x86_64-apple-darwin
  lipo -create -output target/fip_player-universal "$BIN" target/x86_64-apple-darwin/release/fip_player
  BIN=target/fip_player-universal
fi
APP="dist/fiπ.app"
rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/fip"

# icon
TMP=$(mktemp -d); ./target/release/make_icon "$TMP/icon.png"
mkdir "$TMP/AppIcon.iconset"
for s in 16 32 128 256 512; do
  sips -z $s $s "$TMP/icon.png" --out "$TMP/AppIcon.iconset/icon_${s}x${s}.png" >/dev/null
  sips -z $((s*2)) $((s*2)) "$TMP/icon.png" --out "$TMP/AppIcon.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$TMP/AppIcon.iconset" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$TMP"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>fiπ</string>
  <key>CFBundleDisplayName</key><string>fiπ</string>
  <key>CFBundleExecutable</key><string>fip</string>
  <key>CFBundleIdentifier</key><string>local.fipplayer</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
</dict></plist>
PLIST
xattr -cr "$APP"
codesign --force --deep -s - "$APP" 2>/dev/null || true
# Release disk image: dark background with an arrow, app + Applications shortcut.
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
DMG="release/fipi-$VERSION-macos-universal.dmg"
mkdir -p release
rm -f "$DMG"
cargo build --release --bin make_dmg_bg
BGDIR=$(mktemp -d)
./target/release/make_dmg_bg "$BGDIR/bg.png" 1
./target/release/make_dmg_bg "$BGDIR/bg@2x.png" 2
tiffutil -cathidpicheck "$BGDIR/bg.png" "$BGDIR/bg@2x.png" -out "$BGDIR/background.tiff" >/dev/null
if [ ! -x target/dmgbuild-venv/bin/dmgbuild ]; then
  python3 -m venv target/dmgbuild-venv
  target/dmgbuild-venv/bin/pip install -q dmgbuild
fi
target/dmgbuild-venv/bin/dmgbuild -s tools/dmg_settings.py \
  -D app="$APP" -D background="$BGDIR/background.tiff" "fiπ" "$DMG" >/dev/null
rm -rf "$BGDIR"
codesign --force -s - "$DMG" 2>/dev/null || true
echo "Built $DMG"
echo "Built $APP"
