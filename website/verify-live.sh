#!/usr/bin/env bash
# Compare live hosts against accuracy fingerprints from website/.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

# index.html: the 3.3.0 release, the omp map, the way into the guide.
need_index=(
  'v3.3.0 — the Linux rebuild'
  'ds4cc-3.3.0-linux-x86_64.tar.gz'
  'https://github.com/VeigaPunk/omegaG/releases/tag/v3.3.0'
  'Linux default map · profile 1'
  'Classic map — Linux P2 and Windows'
  'href="mapping.html"'
  'Windows installer (upstream)'
  'Upstream DS4CC releases'
  'Package and binary name remain'
)
# mapping.html: the generated guide.
need_guide=(
  'Your first mapping in 60 seconds'
  'id="linux-p1-omp"'
  'id="action-grammar-reference"'
  'id="key-names"'
  'id="troubleshooting"'
  'id="windows-vs-linux"'
)

check_url() {
  local name="$1" url="$2"
  shift 2
  local body
  body="$(curl -fsSL --max-time 20 "$url" 2>/dev/null || true)"
  if [[ -z "$body" ]]; then
    echo "FAIL  $name  (fetch empty/error)  $url"
    return 1
  fi
  local miss=0 s
  for s in "$@"; do
    if ! grep -Fq -- "$s" <<<"$body"; then
      echo "  miss: $s"
      miss=1
    fi
  done
  if [[ "$miss" -eq 0 ]]; then
    echo "PASS  $name  $url"
    return 0
  fi
  echo "FAIL  $name  $url"
  return 1
}

check_site() {
  local name="$1" base="$2" ok=0   # optional $3: index file name, for hosts without directory indexes
  check_url "$name" "${base}${3:-}" "${need_index[@]}" || ok=1
  check_url "$name mapping.html" "${base}mapping.html" "${need_guide[@]}" || ok=1
  return "$ok"
}

check_http() {
  local name="$1" url="$2"
  local code
  code="$(curl -s -o /dev/null -w "%{http_code}" --max-time 20 "$url" || echo 000)"
  if [[ "$code" == "200" ]]; then
    echo "PASS  $name  HTTP $code  $url"
    return 0
  fi
  echo "FAIL  $name  HTTP $code  $url"
  return 1
}

# Which source commit a host serves (line 1 of .build-id). Information only:
# a host may lag, and a commit that changes no shipped file needs no deploy.
show_stamp() {
  local name="$1" url="$2" stamp
  stamp="$(curl -fsS --max-time 20 "$url" 2>/dev/null | head -n 1 || true)"
  [[ "$stamp" =~ ^[0-9a-f]{40}(-dirty)?$ ]] || stamp="none"
  echo "INFO  $name  built from $stamp (this checkout: $(git -C "$ROOT" rev-parse HEAD 2>/dev/null || echo unknown))"
}

echo "Fingerprints from $ROOT/website/ must appear on live hosts."
ec=0

# Primary public accurate host (VeigaPunk mirror)
check_site "veigapunk.github.io" "https://veigapunk.github.io/omegag-site/" || ec=1
check_http "veigapunk robots.txt" "https://veigapunk.github.io/omegag-site/robots.txt" || ec=1
show_stamp "veigapunk.github.io" "https://veigapunk.github.io/omegag-site/.build-id"
check_site "omegaG gh-pages raw" "https://raw.githubusercontent.com/VeigaPunk/omegaG/gh-pages/" index.html || ec=1
check_site "omegaG project Pages" "https://veigapunk.github.io/omegaG/" || ec=1
check_http "omegaG robots.txt" "https://veigapunk.github.io/omegaG/robots.txt" || ec=1
show_stamp "omegaG project Pages" "https://veigapunk.github.io/omegaG/.build-id"
# Soft-fail: Vercel deploys VeigaPunk/omegag-site on its own; vercel.json there maps /omegag-site/ to the root.
check_site "vercel (separate deploy)" "https://omegag.vercel.app/" || true
check_http "vercel /omegag-site/" "https://omegag.vercel.app/omegag-site/" || true
# Soft-fail: ds4cc.com deploys from VeigaPunk/ds4cc-marketplace (website/sync-ds4cc.sh), on its own schedule.
check_site "ds4cc.com (separate deploy)" "https://ds4cc.com/omegag/" || true
# Soft-fail lagging proto host
check_site "kimi.page (may lag)" "https://ds4cc-proto.kimi.page/" || true
exit "$ec"
