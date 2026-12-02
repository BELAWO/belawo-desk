#!/bin/bash
# Regenerates all BELAWO Desk raster branding assets from the two source SVGs in this folder.
# Requires ImageMagick 7 (`magick`); `iconutil` (macOS only) is optional and only used for AppIcon.icns.
# Run from anywhere: res/belawo/render.sh
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
ICON_SVG="$HERE/belawo-desk-icon.svg"   # square icon, 120x120
LOGO_SVG="$HERE/belawo-logo-badge.svg"  # wordmark, ~3.93:1
BRAND_BLUE="#2B3990"
ICO_SIZES=(16 20 24 32 40 48 64 128 256)
DENSITY=1200

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# render_icon <size> <out.png>: square icon, transparent corners, 32-bit RGBA PNG
render_icon() {
  magick -background none -density "$DENSITY" "$ICON_SVG" -resize "${1}x${1}" -depth 8 "PNG32:$2"
}

# --- Square icon PNGs -------------------------------------------------------
render_icon 1024 "$ROOT/res/icon.png"
render_icon 1024 "$ROOT/res/mac-icon.png"
render_icon 32   "$ROOT/res/32x32.png"
render_icon 64   "$ROOT/res/64x64.png"
render_icon 128  "$ROOT/res/128x128.png"
render_icon 256  "$ROOT/res/128x128@2x.png"
render_icon 512  "$ROOT/fastlane/metadata/android/en-US/images/icon.png"

# --- Flutter shared assets --------------------------------------------------
render_icon 256 "$ROOT/flutter/assets/icon.png"
cp "$ICON_SVG" "$ROOT/flutter/assets/icon.svg"
# Main-window wordmark: UI shows it at max 300x60 logical px, 944x240 = 4x of 236x60 (crisp on HiDPI)
magick -background none -density "$DENSITY" "$LOGO_SVG" -resize 944x240 -depth 8 "PNG32:$ROOT/flutter/assets/logo.png"

# --- Windows ICOs -----------------------------------------------------------
ico_inputs=()
for s in "${ICO_SIZES[@]}"; do
  render_icon "$s" "$TMP/ico-$s.png"
  ico_inputs+=("$TMP/ico-$s.png")
done
magick "${ico_inputs[@]}" "$ROOT/res/icon.ico"
magick "${ico_inputs[@]}" "$ROOT/flutter/windows/runner/resources/app_icon.ico"
# Tray icon: single 32x32 image (src/tray.rs include_bytes!), full colour on Windows
magick "$TMP/ico-32.png" "$ROOT/res/tray-icon.ico"

# --- MSI installer artwork (24-bit BMP, white background) -------------------
MSI_RES="$ROOT/res/msi/Package/Resources"
mkdir -p "$MSI_RES"
render_icon 112 "$TMP/icon-112.png"
render_icon 48  "$TMP/icon-48.png"
magick -background none -density "$DENSITY" "$LOGO_SVG" -resize 144x "PNG32:$TMP/logo-144.png"
# Banner 493x58: white, icon at the right edge (WiX draws the dialog title text on the left)
magick -size 493x58 xc:white "$TMP/icon-48.png" -gravity East -geometry +8+0 -composite \
  -type TrueColor -alpha off "BMP3:$MSI_RES/WixUIBannerBmp.bmp"
# Dialog 493x312: 164px brand-blue panel on the left with icon + wordmark, rest white
magick -size 493x312 xc:white \
  \( -size 164x312 "xc:$BRAND_BLUE" \) -gravity NorthWest -composite \
  "$TMP/icon-112.png" -gravity NorthWest -geometry +26+70 -composite \
  "$TMP/logo-144.png" -gravity NorthWest -geometry +10+196 -composite \
  -type TrueColor -alpha off "BMP3:$MSI_RES/WixUIDialogBmp.bmp"

# --- macOS AppIcon.icns (only where iconutil exists) ------------------------
if command -v iconutil >/dev/null 2>&1; then
  SET="$TMP/AppIcon.iconset"
  mkdir -p "$SET"
  for s in 16 32 128 256 512; do
    render_icon "$s"         "$SET/icon_${s}x${s}.png"
    render_icon "$((s * 2))" "$SET/icon_${s}x${s}@2x.png"
  done
  iconutil -c icns "$SET" -o "$ROOT/flutter/macos/Runner/AppIcon.icns"
else
  echo "iconutil not found, skipping AppIcon.icns"
fi

echo "BELAWO branding assets rendered."
