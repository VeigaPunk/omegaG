#!/usr/bin/env bash
# Local-first: publish website/ → VeigaPunk/omegag-site (live accurate host).
# Injects <base href="/omegag-site/"> into every page for project Pages asset paths.
# Does NOT touch veigapunk.github.io apex (Plazir).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
node website/checks.mjs

STAGE="$(mktemp -d)"
WORK="$(mktemp -d)"
trap 'rm -rf "$STAGE" "$WORK"' EXIT

bash website/stage.sh "$STAGE"
{
  git rev-parse HEAD
  date -u +%Y-%m-%dT%H:%M:%SZ
} >"$STAGE/.build-id"

# Project Pages under /omegag-site/ need a base href for relative CSS/JS/assets.
for page in "$STAGE"/*.html; do
  sed -i '0,/<head>/s|<head>|<head>\n  <base href="/omegag-site/">|' "$page"
  grep -q '<base href="/omegag-site/">' "$page" || { echo "could not add <base> to $page" >&2; exit 1; }
done

git clone --depth 1 "git@github.com:VeigaPunk/omegag-site.git" "$WORK/repo"
cd "$WORK/repo"
# Preserve .github/, .git/ and vercel.json (it maps /omegag-site/ to the root on
# Vercel); replace everything else with the staged site.
find . -mindepth 1 -maxdepth 1 ! -name '.git' ! -name '.github' ! -name 'vercel.json' -exec rm -rf {} +
cp -a "$STAGE"/. .
git add -A

if git diff --cached --quiet; then
  echo "omegag-site already up to date"
  exit 0
fi
git -c user.email="deploy@omegag.local" -c user.name="omegaG-deploy" \
  commit -m "deploy(website): $(cd "$ROOT" && git rev-parse --short HEAD)"
git push origin HEAD:main
# Keep gh-pages branch equal to main — some Pages configs deploy from branch, not Actions.
git push origin HEAD:gh-pages --force
echo "pushed https://veigapunk.github.io/omegag-site/ (main + gh-pages)"
