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

# .build-id names the source commit and its date, so staging one commit twice
# gives the same bytes. "-dirty" marks site sources that are not in that commit.
rm -f "$DEST/.build-id"
if commit="$(git -C "$SRC" rev-parse HEAD 2>/dev/null)"; then
  [[ -z "$(git -C "$SRC" status --porcelain -- . ../docs/MAPPING.md)" ]] || commit+="-dirty"
  {
    echo "$commit"
    TZ=UTC git -C "$SRC" show -s --date=format-local:%Y-%m-%dT%H:%M:%SZ --format=%cd HEAD
  } >"$DEST/.build-id"
fi
