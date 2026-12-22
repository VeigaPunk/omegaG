#!/usr/bin/env bash
# Local-first: publish website/ → VeigaPunk/omegag-site (live accurate host).
# Injects <base href="/omegag-site/"> into every page for project Pages asset paths.
# Does NOT touch veigapunk.github.io apex (Plazir).
#
#   website/publish-omegag-site.sh             show what would change; push nothing
#   website/publish-omegag-site.sh --execute   commit and push
set -euo pipefail
case "$#:${1:-}" in
  0:) execute=0 ;;
  1:--execute) execute=1 ;;
  *) echo "usage: website/publish-omegag-site.sh [--execute]" >&2; exit 2 ;;
esac
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
node website/checks.mjs

STAGE="$(mktemp -d)"
WORK="$(mktemp -d)"
trap 'rm -rf "$STAGE" "$WORK"' EXIT

bash website/stage.sh "$STAGE"
if [[ "$execute" == 1 ]] && grep -q -- '-dirty$' "$STAGE/.build-id"; then
  echo "publish-omegag-site: commit the site sources first" >&2
  exit 1
fi

# Project Pages under /omegag-site/ need a base href for relative CSS/JS/assets.
for page in "$STAGE"/*.html; do
  sed -i '0,/<head>/s|<head>|<head>\n  <base href="/omegag-site/">|' "$page"
  grep -q '<base href="/omegag-site/">' "$page" || { echo "could not add <base> to $page" >&2; exit 1; }
done

git clone --depth 1 --no-single-branch "git@github.com:VeigaPunk/omegag-site.git" "$WORK/repo"
cd "$WORK/repo"
# Preserve .github/, .git/ and vercel.json (it maps /omegag-site/ to the root on
# Vercel); replace everything else with the staged site.
find . -mindepth 1 -maxdepth 1 ! -name '.git' ! -name '.github' ! -name 'vercel.json' -exec rm -rf {} +
cp -a "$STAGE"/. .
git add -A

changed=0
git diff --cached --quiet || changed=1
# The Pages source of that repository is the branch gh-pages, so it is kept equal
# to main — also when a pull request changed main without this script.
if [[ "$changed" == 0 ]] && git diff --quiet HEAD origin/gh-pages 2>/dev/null; then
  echo "omegag-site already up to date"
  exit 0
fi
if [[ "$execute" == 0 ]]; then
  echo "main:"
  git diff --cached --stat
  echo "gh-pages:"
  git diff --cached --stat origin/gh-pages 2>/dev/null || echo " (no such branch yet)"
  echo "publish-omegag-site: dry run, nothing pushed; add --execute to publish"
  exit 0
fi
if [[ "$changed" == 1 ]]; then
  git -c user.email="deploy@omegag.local" -c user.name="omegaG-deploy" \
    commit -m "deploy(website): $(git -C "$ROOT" rev-parse --short HEAD)"
  git push origin HEAD:main
fi
git push origin HEAD:gh-pages --force
echo "pushed https://veigapunk.github.io/omegag-site/ (main + gh-pages)"
