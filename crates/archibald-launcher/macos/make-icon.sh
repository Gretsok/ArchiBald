#!/usr/bin/env bash
# Refait ArchiBald.icns depuis ArchiBald.svg, après une retouche du dessin. Sur un Mac, avec librsvg
# (`brew install librsvg`). Le résultat est enregistré dans le dépôt : la publication n'en a pas besoin.
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
set="$work/ArchiBald.iconset"
mkdir "$set"
for size in 16 32 128 256 512; do
  rsvg-convert -w $size -h $size ArchiBald.svg -o "$set/icon_${size}x$size.png"
  rsvg-convert -w $((size * 2)) -h $((size * 2)) ArchiBald.svg -o "$set/icon_${size}x$size@2x.png"
done
iconutil -c icns "$set" -o ArchiBald.icns
