#!/usr/bin/env bash
# Run accuracy checks, then publish to omegaG gh-pages + the live omegag-site mirror.
# Without --execute both publishers only show what would change.
set -euo pipefail
case "$#:${1:-}" in
  0: | 1:--execute) ;;
  *) echo "usage: website/publish-all.sh [--execute]" >&2; exit 2 ;;
esac
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
bash website/publish-gh-pages.sh "$@"
bash website/publish-omegag-site.sh "$@"
[[ $# == 1 ]] || exit 0
# github.io edge can lag ~15–30s after push; retry verify-live
for i in 1 2 3 4 5 6; do
  if bash website/verify-live.sh; then
    echo "publish-all: done (HEAD=$(git rev-parse --short HEAD))"
    exit 0
  fi
  echo "verify-live retry $i after edge settle..."
  sleep 10
done
echo "publish-all: verify-live failed after retries" >&2
exit 1
