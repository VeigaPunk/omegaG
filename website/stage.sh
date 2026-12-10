#!/usr/bin/env bash
# Copy the deployable site — and nothing else — from website/ into <dest-dir>.
# This is the one list of shipped files: every publisher and workflow stages
# through it, so a new page or asset is added here once.
set -euo pipefail
SRC="$(cd "$(dirname "$0")" && pwd)"
DEST="${1:?usage: website/stage.sh <dest-dir>}"

mkdir -p "$DEST"
cp "$SRC/index.html" "$SRC/mapping.html" "$SRC/style.css" "$SRC/main.js" \
   "$SRC/robots.txt" "$SRC/sitemap.xml" "$SRC/site.webmanifest" "$DEST/"
rm -rf "$DEST/assets"
cp -a "$SRC/assets" "$DEST/assets"
touch "$DEST/.nojekyll"
