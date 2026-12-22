#!/usr/bin/env bash
# Local-first: publish website/ → branch gh-pages of VeigaPunk/omegaG (no PAT).
#
#   website/publish-gh-pages.sh             show what would change; push nothing
#   website/publish-gh-pages.sh --execute   commit and push
set -euo pipefail
case "$#:${1:-}" in
  0:) execute=0 ;;
  1:--execute) execute=1 ;;
  *) echo "usage: website/publish-gh-pages.sh [--execute]" >&2; exit 2 ;;
esac
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
node website/checks.mjs

STAGE="$(mktemp -d)"
WORK="$(mktemp -d)"
trap 'rm -rf "$STAGE" "$WORK"' EXIT
bash website/stage.sh "$STAGE"
if [[ "$execute" == 1 ]] && grep -q -- '-dirty$' "$STAGE/.build-id"; then
  echo "publish-gh-pages: commit the site sources first" >&2
  exit 1
fi

git clone --depth 1 -b gh-pages "git@github.com:VeigaPunk/omegaG.git" "$WORK/repo" \
  || git clone --depth 1 "git@github.com:VeigaPunk/omegaG.git" "$WORK/repo"

cd "$WORK/repo"
git checkout gh-pages 2>/dev/null || git checkout -B gh-pages
find . -mindepth 1 -maxdepth 1 ! -name '.git' -exec rm -rf {} +
cp -a "$STAGE"/. .
git add -A
if git diff --cached --quiet; then
  echo "gh-pages already up to date"
  exit 0
fi
if [[ "$execute" == 0 ]]; then
  git diff --cached --stat
  echo "publish-gh-pages: dry run, nothing pushed; add --execute to publish"
  exit 0
fi
git -c user.email="deploy@omegag.local" -c user.name="omegaG-deploy" \
  commit -m "deploy(website): $(git -C "$ROOT" rev-parse --short HEAD)"
git push origin HEAD:gh-pages
echo "pushed gh-pages → https://veigapunk.github.io/omegaG/"
