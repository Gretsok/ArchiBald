#!/usr/bin/env bash
# Prépare un ArchiBald.app sans ses programmes : prepare-app.sh <…/ArchiBald.app> <version>
# Reste à copier les exécutables dans Contents/MacOS, puis à signer le tout.
set -euo pipefail
app=$1
version=$2
source=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$source/Info.plist" "$app/Contents/Info.plist"
cp "$source/ArchiBald.icns" "$app/Contents/Resources/ArchiBald.icns"
for key in CFBundleShortVersionString CFBundleVersion; do
  plutil -replace "$key" -string "$version" "$app/Contents/Info.plist"
done
plutil -lint "$app/Contents/Info.plist"
