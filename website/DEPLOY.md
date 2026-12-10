# Deploy the omegaG site

Source of truth: this directory (`website/`). Two pages:

| Page | File | Built from |
|------|------|------------|
| Product page — the omp button map, install, specs | `index.html` | hand-written |
| Mapping guide | `mapping.html` | generated from `docs/MAPPING.md` by `tools/build-mapping.mjs` |

## Surfaces

| Surface | Published by |
|---------|--------------|
| **https://ds4cc.com/omegag/** (the omegaG tab of ds4cc.com) | `website/sync-ds4cc.sh` into [VeigaPunk/ds4cc-marketplace](https://github.com/VeigaPunk/ds4cc-marketplace) `omegag/`, then that repository's own Pages deploy |
| https://veigapunk.github.io/omegag-site/ | `publish-omegag-site.sh` ([VeigaPunk/omegag-site](https://github.com/VeigaPunk/omegag-site)) |
| https://vgpnk-holdings-llc.github.io/omegaG/ | `publish-gh-pages.sh` / CI → branch `gh-pages` |
| Release `website-static` zip | CI, for kimi/SFTP |
| https://ds4cc-proto.kimi.page/ | manual upload; may lag |
| https://veigapunk.github.io/ | **Plazir** (separate) — do not overwrite |

Canonical / OG in the source → `veigapunk.github.io/omegag-site/`. `sync-ds4cc.sh` rewrites them to `ds4cc.com/omegag/` for that copy.

```bash
node website/checks.mjs && bash website/publish-all.sh   # publishes, then runs verify-live.sh
```

## Pre-flight

```bash
node website/tools/build-mapping.mjs   # after any change to docs/MAPPING.md
node website/checks.mjs                # must print: website checks: pass
```

`checks.mjs` fails when `mapping.html` is stale relative to `docs/MAPPING.md`, when the button map on the product page disagrees with the guide, when a page would load anything from another host, or when a page uses a character the shipped font has no glyph for.

### Font

Both pages are set in **JetBrainsMonoNL Nerd Font Mono**, self-hosted: `assets/fonts/*.woff2` are subsets of the official Nerd Fonts build, with its licence beside them in `assets/fonts/OFL.txt`. A visitor who has the font installed uses that copy; everyone else downloads the subsets.

```bash
node website/tools/build-fonts.mjs     # when checks.mjs reports a missing character
```

The subset is a fixed base range plus every character in `index.html`, `mapping.html`, `style.css` and `main.js`. Rebuilding needs the Nerd Fonts TTFs in `/usr/share/fonts/TTF` (Arch: `ttf-jetbrains-mono-nerd`; elsewhere set `NERD_FONT_DIR` and `NERD_FONT_LICENCE`) and fontTools' `pyftsubset` with brotli. The checks themselves need only Node.

The shipped files are listed once, in `website/stage.sh`:

- `index.html`, `mapping.html`
- `style.css`, `main.js`
- `robots.txt`, `sitemap.xml`, `site.webmanifest`
- `assets/*` (images, and `assets/fonts/` with the WOFF2 files and `OFL.txt`)

Every publisher and workflow stages through that script (`Dockerfile` repeats the list; `checks.mjs` keeps it equal). Do **not** upload `website/tools/`, `node_modules`, or repo docs.

### ds4cc.com

```bash
website/sync-ds4cc.sh /path/to/ds4cc-marketplace/omegag
```

Runs the checks, then replaces that directory with the staged site: `<base href="/omegag/">` in both pages, canonical / Open Graph / Twitter URLs on `https://ds4cc.com/omegag/`, the directory's `robots.txt`, `.nojekyll` and `README.md`. Files the site no longer ships are deleted, and `mapping.html` is added to the marketplace's root `sitemap.xml`. Idempotent; it commits and pushes nothing — review the diff and commit in the marketplace repository.

### Local package for kimi / SFTP

```bash
bash website/stage.sh dist/website-static
(cd dist && tar -czf omegaG-website-static.tgz website-static)
# → dist/omegaG-website-static.tgz  (gitignored)
```

### Rolling GitHub Release (CI)

Workflow: `.github/workflows/website-static-release.yml`

- Tag: **`website-static`** (prerelease, replaced each website change)
- Asset: `omegaG-website-static.zip`
- URL pattern: https://github.com/vgpnk-holdings-llc/omegaG/releases/tag/website-static

Download → unzip → upload contents to kimi.page.

### Docker (any host with a container runtime)

```bash
docker build -t omegag-website -f website/Dockerfile website
docker run --rm -p 8080:80 omegag-website
# open http://127.0.0.1:8080/
```

### DigitalOcean App Platform (attempted)

DO API token works, but create-app returns **`GitHub user not authenticated`**. Link GitHub under DO → Apps → Create → GitHub, then a static site from branch `gh-pages` will deploy. Not automated from this workspace.

---

## A. kimi.page (current public URL)

**URL:** https://ds4cc-proto.kimi.page/

**Blocker (2026-08-01):** no Kimi publish credentials or API in this workspace. Redeploy requires a human (or token) in the Kimi project UI:

1. Open the project that owns `ds4cc-proto.kimi.page`.
2. Replace site files with the tree above from git `website/`.
3. Publish / rebuild.
4. Hard-refresh, then run `bash website/verify-live.sh`: the `kimi.page` lines must say `PASS` for both `index.html` and `mapping.html`.

---

## B. GitHub Pages

Workflow: `.github/workflows/pages-website.yml`

| Job | Role |
|-----|------|
| `check` | `node website/checks.mjs` |
| `build` | Stage `_site` + upload artifact `website-static` |
| `deploy-pages` | Official Actions Pages (`continue-on-error`) |
| `deploy-gh-pages-branch` | **Always** publish to branch `gh-pages` |

### Org github.io — one-time enable (no token / no API)

Accurate static files are **already on branch `gh-pages`** (CI `deploy-gh-pages-branch`).

1. Open https://github.com/vgpnk-holdings-llc/omegaG/settings/pages  
2. **Build and deployment → Source → Deploy from a branch**  
3. Branch: **`gh-pages`** · folder: **`/`** (root) · **Save**  
4. Wait ~1–2 min → https://vgpnk-holdings-llc.github.io/omegaG/ should 200  

Do **not** wait for tokens, PAT rotation, or Actions “github-pages” environment bootstrap. Branch deploy is sufficient.

Verify branch content anytime:

```bash
curl -sL https://raw.githubusercontent.com/vgpnk-holdings-llc/omegaG/gh-pages/index.html | head
# Local-first publish (SSH, no PAT):
bash website/publish-gh-pages.sh      # → origin/gh-pages
bash website/publish-omegag-site.sh   # → VeigaPunk/omegag-site (live host)
# or both + verify-live:
bash website/publish-all.sh
```

Primary public URL: https://veigapunk.github.io/omegag-site/  
Do **not** publish to apex https://veigapunk.github.io/ (Plazir).

---

## C. Local preview

```bash
cd website && python3 -m http.server 8765
# open http://127.0.0.1:8765/
```
