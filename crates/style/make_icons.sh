#!/usr/bin/env bash
# Makes an app's icons: a rounded tile in the colors of every theme, with a white symbol on it.
# Writes OUT/<theme>.ico for Windows and OUT/<theme>-64.rgba for use inside the app.
#
# Usage: make_icons.sh SYMBOL OUT
# SYMBOL is a file with ImageMagick drawing commands for a canvas of 512 x 512.
set -euo pipefail
symbol=$1 out=$2
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Theme, then the colors at the top and at the bottom.
themes=(
  "teal #2DD4BF #0E7490"
  "ocean #4F9DFF #1D4ED8"
  "mint #5EEAD4 #059669"
  "amber #FFB547 #E0671F"
  "coral #FF8A7A #E0405A"
  "purple #8F6BFF #4A2BD1"
  "graphite #5A5A66 #1E1E24"
)

convert -size 512x512 xc:black -fill white -draw "roundrectangle 16,16 495,495 112,112" "$work/mask.png"
convert -size 512x512 xc:none -draw "$(cat "$symbol")" "$work/symbol.png"
for theme in "${themes[@]}"; do
  read -r name top bottom <<<"$theme"
  convert -size 512x512 gradient:"$top"-"$bottom" "$work/mask.png" \
    -alpha off -compose CopyOpacity -composite "$work/tile.png"
  convert "$work/tile.png" "$work/symbol.png" -compose Over -composite "$work/icon.png"
  convert "$work/icon.png" -define icon:auto-resize=256,64,48,32,24,16 "$out/$name.ico"
  convert "$work/icon.png" -resize 64x64 -depth 8 "rgba:$out/$name-64.rgba"
done
