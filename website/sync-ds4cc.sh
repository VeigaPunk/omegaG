#!/usr/bin/env bash
# Write the ds4cc.com copy of the site: https://ds4cc.com/omegag/
#
#   website/sync-ds4cc.sh <path-to-ds4cc-marketplace>/omegag
#
# ds4cc.com is GitHub Pages from VeigaPunk/ds4cc-marketplace; this page is that
# repository's omegag/ directory. The script runs the accuracy checks, stages
# the site, points it at its ds4cc.com address (<base href="/omegag/">,
# canonical / Open Graph / Twitter URLs), and replaces the directory's contents,
# deleting anything the site no longer ships. Running it twice changes nothing.
# It commits and pushes nothing.
set -euo pipefail
SRC="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(dirname "$SRC")"
DEST="${1:?usage: website/sync-ds4cc.sh <path-to-ds4cc-marketplace>/omegag}"

[[ -d "$DEST" ]] || { echo "sync-ds4cc: $DEST is not a directory" >&2; exit 2; }
DEST="$(cd "$DEST" && pwd)"
[[ "$(basename "$DEST")" == "omegag" ]] || { echo "sync-ds4cc: refusing to replace $DEST — expected a directory named omegag" >&2; exit 2; }

MIRROR="https://veigapunk.github.io/omegag-site/"
HOST="https://ds4cc.com/omegag/"

node "$SRC/checks.mjs"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
chmod 755 "$STAGE"   # mktemp makes it 0700, and cp -a below would pass that on to the site directory
bash "$SRC/stage.sh" "$STAGE"

# The marketplace root owns the sitemap for ds4cc.com; this copy ships none.
# Its build stamp is that repository's own history.
rm -f "$STAGE/sitemap.xml" "$STAGE/.build-id"
for page in "$STAGE"/*.html; do
  sed -i \
    -e "0,/<head>/s|<head>|<head>\n  <base href=\"/omegag/\">|" \
    -e "s|$MIRROR|$HOST|g" \
    -e '/<link rel="sitemap"/d' \
    "$page"
  grep -q '<base href="/omegag/">' "$page" || { echo "sync-ds4cc: could not add <base> to $page" >&2; exit 1; }
  if grep -q "$MIRROR" "$page"; then echo "sync-ds4cc: $page still names $MIRROR" >&2; exit 1; fi
done

cat >"$STAGE/robots.txt" <<'EOF'
# Public marketing site — allow all crawlers.
User-agent: *
Allow: /
EOF

cat >"$STAGE/README.md" <<'EOF'
# omegaG on ds4cc.com

Product site for **omegaG** (formerly DS4CC), served at:

**https://ds4cc.com/omegag/**

| Page | URL |
|------|-----|
| Product page — the omp button map, install, specs | https://ds4cc.com/omegag/ |
| Mapping guide — every button key and action | https://ds4cc.com/omegag/mapping.html |

Source of truth: [`VeigaPunk/omegaG`](https://github.com/VeigaPunk/omegaG) → `website/`.
The mapping guide is generated there from `docs/MAPPING.md`.

**Do not edit this directory by hand.** It is written by the omegaG repository:

```bash
# in a checkout of VeigaPunk/omegaG
website/sync-ds4cc.sh /path/to/ds4cc-marketplace/omegag
```

The script runs the site's accuracy checks, copies the pages and the assets they
use, adds `<base href="/omegag/">`, rewrites canonical / Open Graph / Twitter
URLs to ds4cc.com, and deletes files the site no longer ships. `website/tools/`
never lands here. Both pages are listed in the repository-root `sitemap.xml`.

## Other surfaces

| Surface | URL |
|---------|-----|
| ds4cc.com path (this) | https://ds4cc.com/omegag/ |
| GitHub Pages (primary) | https://veigapunk.github.io/omegag-site/ |
| omegaG project Pages | https://veigapunk.github.io/omegaG/ |
| Vercel | https://omegag.vercel.app/ |
EOF

find "$DEST" -mindepth 1 -delete
cp -a "$STAGE"/. "$DEST"/

# List the guide in the marketplace sitemap, next to the product page.
SITEMAP="$(dirname "$DEST")/sitemap.xml"
if [[ -f "$SITEMAP" ]] && ! grep -qF "<loc>${HOST}mapping.html</loc>" "$SITEMAP"; then
  if grep -qF "<loc>${HOST}</loc>" "$SITEMAP"; then
    sed -i "s|^\(\s*\)<url><loc>${HOST}</loc></url>|&\n\1<url><loc>${HOST}mapping.html</loc></url>|" "$SITEMAP"
    echo "sync-ds4cc: added ${HOST}mapping.html to $SITEMAP"
  else
    echo "sync-ds4cc: $SITEMAP does not list ${HOST}; add ${HOST}mapping.html by hand" >&2
  fi
fi

echo "sync-ds4cc: wrote $DEST from $(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo 'an untracked tree')"
echo "sync-ds4cc: review and commit in $(dirname "$DEST"); nothing was committed or pushed"
