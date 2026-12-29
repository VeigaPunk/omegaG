// Accuracy gate for the omegaG site. Run by CI and by every publish script:
//   node website/checks.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';
import { SOURCE, buildMappingPage, inline, splitRow } from './tools/build-mapping.mjs';
import { FAMILY, FACES, FONT_DIR, faceFile, readFont, missingFrom, siteCodepoints } from './tools/build-fonts.mjs';

const root = path.dirname(fileURLToPath(import.meta.url));
const repo = path.dirname(root);
const read = rel => fs.readFileSync(path.join(root, rel), 'utf8');
const html = read('index.html');
const guide = read('mapping.html');
const css = read('style.css');
const js = read('main.js');
const md = fs.readFileSync(SOURCE, 'utf8');
const pages = { 'index.html': html, 'mapping.html': guide };

const text = fragment => fragment.replace(/<[^>]+>/g, ' ').replace(/&nbsp;/g, ' ').replace(/&amp;/g, '&')
  .replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/\s+/g, ' ').replace(/ ([,.])/g, '$1').trim();
const ids = page => [...page.matchAll(/\sid="([^"]+)"/g)].map(m => m[1]);

/* ---------- release 3.3.0 ---------- */
assert.match(html, /<p class="hero-eyebrow"[^>]*>v3\.3\.0 — the Linux rebuild<\/p>/);
assert.match(html, /"softwareVersion": "3\.3\.0"/);
assert.match(fs.readFileSync(path.join(repo, 'Cargo.toml'), 'utf8'), /^version = "3\.3\.0"$/m, 'site advertises a version Cargo.toml does not build');
assert.match(html, /href="https:\/\/github\.com\/VeigaPunk\/omegaG\/releases\/tag\/v3\.3\.0"/);
assert.match(html, /<pre tabindex="0"><code>tar -xzf ds4cc-3\.3\.0-linux-x86_64\.tar\.gz\ncd ds4cc-3\.3\.0-linux-x86_64\n\.\/install\.sh\nsystemctl --user start ds4cc<\/code><\/pre>/);
assert.match(html, /Download <code>ds4cc-3\.3\.0-linux-x86_64\.tar\.gz<\/code> from the release page/);
assert.match(html, /built on Ubuntu 22\.04 \(glibc 2\.35\+\)/);
// Windows: no new installer, and no claim that the build was exercised.
assert.match(html, /3\.3\.0 ships no new Windows installer/);
assert.match(html, /was not run on Windows hardware for this release/);
assert.match(html, /href="https:\/\/github\.com\/VeigaPunk\/DS4CC\/releases\/latest"[^>]*>Windows installer \(upstream\)<\/a>/);
assert.match(html, />Upstream DS4CC releases<\/a>/);
assert.doesNotMatch(html, />Releases<\/a>/);

/* ---------- the button map is the Linux default map, P1 "omp" ---------- */
const mapSection = html.slice(html.indexOf('<section class="section" id="map">'), html.indexOf('<section class="section" id="remap">'));
assert.ok(mapSection.length > 1000, 'button map section missing');
assert.ok(html.indexOf('id="map"') < html.indexOf('id="install"') && html.indexOf('id="map"') < html.indexOf('id="lightbar"'), 'the button map must be the first section after the hero');
assert.match(mapSection, /<p class="eyebrow">Linux default map · profile 1 “omp”<\/p>/);
assert.match(mapSection, /built for driving <a href="https:\/\/omp\.sh"[^>]*>omp<\/a>, the coding-agent CLI, from the controller on Omarchy \/ Hyprland/);
assert.match(md, /built for driving \[omp\]\(https:\/\/omp\.sh\), the coding-agent CLI, from the controller on Omarchy \/ Hyprland/, 'the guide no longer states what the omp map is for');

const cards = Object.fromEntries([...mapSection.matchAll(/<li class="key" data-btn="([a-z0-9]+)">([\s\S]*?)<\/li>/g)].map(m => [m[1], text(m[2])]));
const omp = {
  cross: ['Cross Enter'],
  circle: ['Circle Esc'],
  triangle: ['Triangle types /switch, then Enter'],
  square: ['Square types /restart, then Enter'],
  share: ['Create types /export, then Enter'],
  options: ['Super+Alt+Enter tmux terminal', 'then types cd projects and omp, each with Enter'],
  l1: ['L1 Previous workspace 1–5, wrapping around'],
  r1: ['R1 Next workspace 1–5, wrapping around'],
  l2: ['L2 Super+Alt+Space Omarchy menu'],
  r2: ['R2 Super+Space app launcher'],
  l3: ['tap Alt+A', 'hold 750 ms Super+A, then Super+C copy'],
  r3: ['tap Shift+Alt', 'hold 750 ms Super+V paste, then Enter'],
  touchpad: ['swipe Cursor', 'press — tap Left click', 'press — hold 750 ms Context-menu key'],
  ps: ['PS Next profile'],
  mute: ['Mute Unmapped', 'mute = "mic:toggle"'],
  dpad: ['D-pad Arrow keys repeating while held'],
  lstick: ['Left stick Cursor'],
  rstick: ['Right stick Scroll'],
};
assert.deepEqual(Object.keys(cards).sort(), Object.keys(omp).sort(), 'button map rows changed');
for (const [button, facts] of Object.entries(omp)) {
  for (const fact of facts) assert.ok(cards[button].includes(fact), `omp map, ${button}: expected "${fact}" in "${cards[button]}"`);
  assert.match(mapSection, new RegExp(`<g class="hot" data-btn="${button}">`), `${button} is not on the controller drawing`);
}

// The same facts, read out of the guide's own omp configuration block.
const ompToml = /### Linux P1: `omp`[\s\S]*?```toml\n([\s\S]*?)```/.exec(md)[1];
const shipped = Object.fromEntries([...ompToml.matchAll(/^(\w+) = (?:"((?:[^"\\]|\\.)*)"|'([^']*)')$/gm)].map(m => [m[1], m[2] ?? m[3]]));
assert.equal(Object.keys(shipped).length, 24, 'could not read the omp map from docs/MAPPING.md');
for (const [key, value] of Object.entries(shipped)) {
  if (!value || /_long$|^dpad_/.test(key)) continue;
  const card = cards[key];
  assert.ok(card, `omp key ${key} has no row in the button map`);
  if (value.startsWith('macro:')) {
    for (const [, typed] of value.matchAll(/"([^"]+)"/g)) assert.ok(card.includes(typed), `${key} types "${typed}" but the button map does not say so`);
  } else if (/^[a-z+]+$/.test(value)) {
    assert.ok(card.toLowerCase().includes(value), `${key} sends ${value} but the button map does not say so`);
  }
}
assert.equal(shipped.l1, 'workspace:prev:1-5');
assert.equal(shipped.r1, 'workspace:next:1-5');
assert.equal(shipped.ps, 'profile:next');
assert.equal(shipped.touchpad, 'mouse:left');
assert.equal(shipped.mute, '');
assert.match(md, /top-level `long_press_ms` \(default \*\*750\*\*\)/);
assert.match(mapSection, /Super\+Space<\/kbd> app launcher, <kbd>Super\+Alt\+Space<\/kbd> Omarchy menu, <kbd>Super\+Alt\+Enter<\/kbd> tmux terminal, <kbd>Super\+C<\/kbd> \/ <kbd>Super\+V<\/kbd> universal copy \/ paste/);
assert.match(mapSection, /href="mapping\.html#linux-p1-omp"/);

/* ---------- the classic map: collapsed, labelled, and nowhere else ---------- */
const classic = /<details class="classic" id="classic-map">[\s\S]*?<\/details>/.exec(html)?.[0];
assert.ok(classic, 'classic map must be a collapsed <details class="classic" id="classic-map"> (no open attribute)');
assert.ok(mapSection.indexOf('class="pad"') < mapSection.indexOf(classic), 'the classic map must come after the omp map');
assert.match(classic, /<summary><span class="classic-title">Classic map — Linux P2 and Windows<\/span>/);
assert.match(classic, /On Linux it is profile 2: press PS to switch to it\. On Windows it is the default, on all four profiles\./);
for (const value of ['enter', 'escape', 'tab', 'new-window', 'previous-window', 'next-window', 'kill-window', 'hold:ctrl+super',
  'launcher:godspeed', '| godspeed', 'ctrl+u', 'new-window -c ~', 'repeat:up', 'profile:next']) {
  assert.ok(classic.includes(`<code>${value}</code>`), `classic map is missing ${value}`);
}
const classicToml = /### Linux P2: `classic`[\s\S]*?```toml\n([\s\S]*?)```/.exec(md)[1];
for (const [, value] of classic.matchAll(/<td data-label="Value">([\s\S]*?)<\/td>/g)) {
  for (const [, code] of value.matchAll(/<code>([^<]*)<\/code>/g)) {
    assert.ok(classicToml.includes(`= ${code === '""' ? '""' : `"${code}"`}\n`), `classic map value ${code} is not in the guide's classic block`);
  }
}
const withoutClassic = html.replace(classic, '');
assert.doesNotMatch(withoutClassic, /previous-window|next-window|kill-window|new-window|godspeed|hold:ctrl\+super|<code>(enter|escape|tab)<\/code>/,
  'a classic-map default is shown outside the labelled classic section');
// Sentences that described the 3.2.0 defaults as current.
assert.doesNotMatch(html, /unmapped by default|No default button is pre-wired|Default map — (fixed|configurable)|left-click on DualSense and DS4|unmapped when touchpad mode is disabled/);

/* ---------- limits, stated as the sources state them ---------- */
assert.match(html, /The lightbar is one RGB zone: both strips beside the touchpad are a single LED group/);
assert.match(html, /Bluetooth uses the same kernel path but was not tested on hardware for this release/);
assert.match(html, /DualShock 4 is recognised but was not tested/);
assert.match(html, /Microphone support is limited to <code>mic:toggle<\/code>/);
assert.match(html, /Linux ships two \(omp, classic\); Windows ships four \(classic\)/);
assert.match(html, /optional Windows-only Codex runtime enabled/);
assert.match(html, /website illustration[\s\S]*not a live controller or HID connection/);
assert.match(html, /when a voice command is configured, L2 controls push-to-talk/);
assert.match(html, /preserved Windows path[\s\S]*\$XDG_CONFIG_HOME\/ds4cc\/config\.toml[\s\S]*falling back to[\s\S]*~\/\.config\/ds4cc\/config\.toml/);
assert.match(html, /Package and binary name remain <code>ds4cc<\/code>/);
assert.match(html, /Same package and binary \(<code>ds4cc<\/code>\)/);
assert.match(html, /launcher:&lt;name&gt;/);
assert.match(html, /Keyboard optional when configured/);
// Badge branding only — allow "Claude Code" product mentions in body copy
assert.doesNotMatch(html, /Claude DS4\/5|["']CLAUDE["']|\bCLAUDE\b(?!\s*Code)/);

/* ---------- configuration examples on the landing page come from the guide ---------- */
const fenced = new Set([...md.matchAll(/```toml\n([\s\S]*?)```/g)].flatMap(m => m[1].split('\n')));
const remap = html.slice(html.indexOf('id="remap"'), html.indexOf('id="install"'));
const examples = [...remap.matchAll(/<pre tabindex="0"><code>([\s\S]*?)<\/code><\/pre>/g)].map(m => text(m[1].replace(/\n/g, '\u0000')).split('\u0000'));
assert.equal(examples.length, 3);
for (const line of examples.flat().map(l => l.trim()).filter(Boolean)) assert.ok(fenced.has(line), `landing example line is not in docs/MAPPING.md: ${line}`);

/* ---------- the mapping guide ---------- */
assert.equal(guide, buildMappingPage(), 'website/mapping.html is stale — run: node website/tools/build-mapping.mjs');
assert.match(guide, /<h1>Controller mapping<\/h1>/);
assert.match(guide, /<h2 id="first-mapping-title">Your first mapping in 60 seconds<\/h2>/);
const guideIds = ids(guide);
assert.equal(new Set(guideIds).size, guideIds.length, 'duplicate id in mapping.html');
const sections = ['first-mapping', 'how-mapping-works', 'the-controller', 'default-maps', 'linux-p1-omp', 'linux-p2-classic',
  'windows-defaults', 'action-grammar-reference', 'macro', 'key-names', 'long-press', 'profiles-and-feedback',
  'cursor-scroll-and-gyro', 'recipes', 'troubleshooting', 'windows-vs-linux'];
for (const id of sections) assert.ok(guideIds.includes(id), `mapping guide section #${id} missing`);
assert.deepEqual(sections.map(id => guide.indexOf(`id="${id}"`)).slice().sort((a, b) => a - b), sections.map(id => guide.indexOf(`id="${id}"`)), 'mapping guide sections out of order');
assert.equal((guide.match(/<div class="code">/g) || []).length, (md.match(/^```toml$/gm) || []).length + 1, 'a code block was lost between the guide and the page');
assert.equal((guide.match(/<button class="copy" type="button">Copy<\/button>/g) || []).length, (guide.match(/<div class="code">/g) || []).length);
assert.equal((guide.match(/<tr id="/g) || []).length, md.split('\n').filter(l => l.startsWith('|')).length - 2 * (md.match(/^\|---/gm) || []).length, 'a table row was lost between the guide and the page');
assert.match(guide, /<input id="doc-find" type="search"/);
assert.match(guide, /<button class="toc-toggle" type="button" aria-expanded="false" aria-controls="doc-toc">/);
assert.match(guide, /<a href="mapping\.html" aria-current="page">Guide<\/a>/);

// Converter edge cases the guide depends on.
assert.deepEqual(splitRow('| `a | b` | c \\| d |'), ['`a | b`', 'c | d']);
assert.equal(inline('**Syntax:** `x<y>` and [omp](https://omp.sh)'), '<strong class="k">Syntax:</strong> <code>x&lt;y&gt;</code> and <a href="https://omp.sh" target="_blank" rel="noopener noreferrer">omp</a>');
assert.throws(() => inline('a *b* c'), /unsupported emphasis/);
assert.throws(() => inline('[x](../README.md)'), /would not resolve/);

/* ---------- navigation between the two pages ---------- */
assert.match(html, /class="nav-brand"[\s\S]*class="nav-word">omegaG</);
assert.match(html, /<div class="nav-links">\n {6}<a href="#map">Map<\/a>\n {6}<a href="mapping\.html">Guide<\/a>\n {6}<a href="#install">Install<\/a>\n {6}<a href="#specs">Specs<\/a>\n {6}<a href="https:\/\/github\.com\/VeigaPunk\/omegaG"/);
assert.match(html, /class="nav-ext" href="https:\/\/ds4cc\.com\/"/);
assert.match(html, /<a href="mapping\.html" class="btn-secondary">Mapping guide<\/a>/);
assert.match(html, /<a href="mapping\.html" class="btn-primary remap-cta">Open the mapping guide<\/a>/);
const landingIds = ids(html);
assert.equal(new Set(landingIds).size, landingIds.length, 'duplicate id in index.html');
for (const [name, page] of Object.entries(pages)) {
  for (const [, ref] of page.matchAll(/href="([^"]+)"/g)) {
    if (/^[a-z][a-z\d+.-]*:/i.test(ref)) continue;
    const [file, hash] = ref.split('#');
    if (hash === undefined) continue;
    const target = file === 'mapping.html' ? guideIds : file === './' ? landingIds : file === '' && name === 'index.html' ? landingIds : null;
    // A bare "#x" on the guide would resolve against <base href> on path-hosted copies and leave the page.
    assert.ok(target, `${name}: "${ref}" must name its page so it survives <base href>`);
    assert.ok(target.includes(hash), `${name}: "${ref}" points at a missing id`);
  }
}

/* ---------- self-contained: no request leaves the site, except the owner's site helper ---------- */
const HELPER = '<script src="https://muse-helper.vgpnk1337.workers.dev/helper.js" defer>';
for (const [name, page] of Object.entries(pages)) {
  for (const [tag] of page.matchAll(/<[a-z][^>]*>/gi)) {
    if (tag === HELPER) continue;
    if (/\s(?:src|srcset|poster|data|action)="(?:[a-z]+:)?\/\//i.test(tag)) assert.fail(`${name}: external resource in ${tag}`);
    if (/^<link\b/i.test(tag) && /href="(?:[a-z]+:)?\/\//i.test(tag)) assert.match(tag, /rel="canonical"/, `${name}: external <link> ${tag}`);
    if (/\s(?:src|href)="\//.test(tag)) assert.fail(`${name}: root-absolute URL breaks path-hosted copies: ${tag}`);
  }
  assert.doesNotMatch(page, /<base\b/i, `${name}: <base> is added per host by the publish scripts`);
  assert.doesNotMatch(page, /rel="(?:preconnect|dns-prefetch|prefetch|modulepreload)"/, `${name}: resource hints open connections`);
  assert.deepEqual([...page.matchAll(/<link rel="preload"[^>]*>/g)].map(m => m[0]),
    [`<link rel="preload" href="assets/fonts/${faceFile(FACES[0])}" as="font" type="font/woff2" crossorigin>`],
    `${name}: the one preload is the regular weight of the self-hosted font`);
  assert.ok(page.indexOf('<link rel="preload"') < page.indexOf('<link rel="stylesheet"'), `${name}: preload the font before the stylesheet asks for it`);
  assert.doesNotMatch(page, /font-family/, `${name}: fonts are set in style.css only, SVG text included`);
  // Three scripts only: the one-line flag in <head> (before the stylesheet, so JS-only controls never shift the layout), main.js, and the helper.
  assert.deepEqual([...page.matchAll(/<script(?! type="application\/ld\+json")[^>]*>[^<]*<\/script>/g)].map(m => m[0]),
    ["<script>document.documentElement.className = 'js';</script>", '<script src="main.js"></script>', `${HELPER}</script>`], `${name}: unexpected script`);
  assert.ok(page.indexOf("className = 'js'") < page.indexOf('<link rel="stylesheet"'), `${name}: the js flag must precede the stylesheet`);
  assert.doesNotMatch(page, /vgpnk-holdings-llc/, `${name}: link the canonical repository, VeigaPunk/omegaG`);
  for (const [, ref] of page.matchAll(/(?:src|href)="([^"#]+)/g)) {
    if (/^[a-z][a-z\d+.-]*:/i.test(ref)) continue;
    assert.ok(fs.existsSync(path.join(root, ref.split('?', 1)[0])), `${name}: missing local reference ${ref}`);
  }
  for (const [, set] of page.matchAll(/srcset="([^"]+)"/g)) {
    for (const ref of set.split(',').map(s => s.trim().split(/\s+/)[0])) assert.ok(fs.existsSync(path.join(root, ref)), `${name}: missing srcset reference ${ref}`);
  }
}
assert.doesNotMatch(css, /@import/, 'style.css must not load other stylesheets');
assert.deepEqual([...css.matchAll(/url\(([^)]*)\)/g)].map(m => m[1]), FACES.map(face => `"assets/fonts/${faceFile(face)}"`),
  'style.css may load the self-hosted font files, by relative URL, and nothing else');
assert.doesNotMatch(html + guide + css + js, /fonts\.googleapis|fonts\.gstatic|typekit|fonts\.bunny|jsdelivr|unpkg|cdnjs/, 'no font or script CDN');
assert.doesNotMatch(js, /\bfetch\(|XMLHttpRequest|WebSocket|EventSource|sendBeacon|\bimport\(/, 'main.js must not make requests');
const manifest = JSON.parse(read('site.webmanifest'));
for (const icon of manifest.icons) assert.ok(fs.existsSync(path.join(root, icon.src)), `manifest icon missing: ${icon.src}`);
// Every shipped asset is used; publishers copy assets/ whole.
const referenced = html + guide + css + JSON.stringify(manifest);
for (const file of fs.readdirSync(path.join(root, 'assets'))) assert.ok(referenced.includes(`assets/${file}`), `unreferenced asset would ship: assets/${file}`);

/* ---------- the font: JetBrainsMonoNL Nerd Font Mono, self-hosted, for all text ---------- */
assert.equal(FAMILY, 'JetBrainsMonoNL Nerd Font Mono');
assert.deepEqual(fs.readdirSync(FONT_DIR).sort(), [...FACES.map(faceFile), 'OFL.txt'].sort(), 'assets/fonts holds the shipped faces and their licence, nothing else');
const licence = read('assets/fonts/OFL.txt');
assert.match(licence, /SIL OPEN FONT LICENSE Version 1\.1/, 'the OFL text must ship beside the font files');
assert.match(licence, /Copyright 2020 The JetBrains Mono Project Authors/);

const fontFaces = [...css.matchAll(/@font-face\s*\{([^}]*)\}/g)].map(m => m[1]);
const siteFaces = fontFaces.filter(rule => rule.includes(`font-family: "${FAMILY}";`));
assert.equal(siteFaces.length, FACES.length, 'one @font-face per shipped weight');
const usedCharacters = siteCodepoints();
for (const face of FACES) {
  const file = faceFile(face);
  const rule = siteFaces.find(r => r.includes(`font-weight: ${face.weight};`));
  assert.ok(rule, `no @font-face for weight ${face.weight}`);
  assert.match(rule, /font-style: normal;/);
  assert.match(rule, /font-display: swap;/);
  // An installed copy first, then the self-hosted file.
  assert.match(/src:([^;]*);/.exec(rule)[1].replace(/\s+/g, ' '),
    new RegExp(`^ local\\("JetBrainsMonoNL [^"]+"\\)(, local\\("JetBrainsMonoNL[^"]+"\\))+, url\\("assets/fonts/${file.replace(/\./g, '\\.')}"\\) format\\("woff2"\\)$`),
    `${file}: src must be local() names, then the WOFF2`);
  // The shipped binary is that family and weight, and has a glyph for every character the site can show.
  const font = readFont(path.join(FONT_DIR, file));
  assert.equal(font.family, FAMILY, `${file} is not ${FAMILY}`);
  assert.equal(font.weight, face.weight, `${file} is weight ${font.weight}`);
  assert.deepEqual(missingFrom(font.codepoints, usedCharacters), [], `${file} lacks characters the site uses — run: node website/tools/build-fonts.mjs`);
  assert.ok(font.bytes < 40_000, `${file} is ${font.bytes} bytes: ship the subset, not the full font`);
}
assert.match(siteFaces[0], /src:\s*local\("JetBrainsMonoNL Nerd Font Mono"\), local\("JetBrainsMonoNL NFM"\)/);
// Every other @font-face is a metric-matched system stand-in: local only, never a download.
const standIns = fontFaces.filter(rule => !siteFaces.includes(rule));
assert.ok(standIns.length >= 2, 'metric-matched fallback faces missing');
for (const rule of standIns) {
  assert.match(rule, /font-family: "omegaG-fallback-[a-z]+";/);
  assert.match(rule, /ascent-override: [\d.]+%; descent-override: [\d.]+%; line-gap-override: 0%;/);
}
// Both type roles resolve to the font, with a monospace fallback chain; nothing names another family.
assert.match(css, /--font: "JetBrainsMonoNL Nerd Font Mono", ("omegaG-fallback-[a-z]+", )+ui-monospace, monospace;/);
assert.match(css, /--sans: var\(--font\);/);
assert.match(css, /--mono: var\(--font\);/);
assert.match(css, /\nbody \{[^}]*font-family: var\(--sans\);/);
assert.match(css, /\npre, code, kbd, button, input \{ font-family: inherit; \}/, 'form controls and code must not fall back to the browser monospace');
for (const [, value] of css.matchAll(/font-family:\s*([^;}]+)/g)) {
  assert.match(value.trim(), /^(var\(--(sans|mono)\)|inherit|"JetBrainsMonoNL Nerd Font Mono"|"omegaG-fallback-[a-z]+")$/, `style.css names another font: ${value}`);
}
// Only shipped weights and styles are asked for, so the browser never synthesises one.
for (const [, weight] of css.matchAll(/font-weight:\s*([^;}]+)/g)) {
  assert.ok(FACES.some(face => String(face.weight) === weight.trim()), `font-weight ${weight} has no shipped face`);
}
assert.doesNotMatch(css, /font-style:\s*(italic|oblique)/);
assert.match(css, /\nem, i, var \{ font-style: normal; \}/);
assert.doesNotMatch(html + guide, /<(cite|dfn|address)\b/, 'italic-by-default element: no italic face is shipped');

/* ---------- head metadata (publishers rewrite this host per surface) ---------- */
const SITE = 'https://veigapunk.github.io/omegag-site/';
for (const [name, page] of Object.entries(pages)) {
  const url = SITE + (name === 'index.html' ? '' : name);
  assert.ok(page.includes(`<link rel="canonical" href="${url}">`), `${name}: canonical`);
  assert.ok(page.includes(`<meta property="og:url" content="${url}">`), `${name}: og:url`);
  assert.ok(page.includes(`<meta property="og:image" content="${SITE}assets/masterpiece.png">`), `${name}: og:image`);
  assert.ok(page.includes(`<meta name="twitter:image" content="${SITE}assets/masterpiece.png">`), `${name}: twitter:image`);
  assert.match(page, /name="theme-color" content="#0a0a0b"/);
  assert.match(page, /<meta name="viewport" content="width=device-width, initial-scale=1\.0">/);
}
const sitemap = read('sitemap.xml');
assert.ok(sitemap.includes(`<loc>${SITE}</loc>`) && sitemap.includes(`<loc>${SITE}mapping.html</loc>`), 'sitemap.xml must list both pages');

/* ---------- existing page furniture ---------- */
assert.match(html, /class="slot is-sel" data-i="3" aria-current="true"/);
assert.match(html, /role="status" aria-live="polite" aria-atomic="true"/);
assert.match(html, /class="live-state">thinking</);
assert.equal((html.match(/<button class="chip/g) || []).length, 6);
assert.equal((html.match(/<button class="chip[^>]*type="button"/g) || []).length, 6);
assert.match(html, /masterpiece\.png"[^>]*width="1920" height="840"[^>]*fetchpriority="high"/);
assert.match(html, /controller-mark\.png"[^>]*width="128" height="128"/);
assert.match(html, /assets\/hero-journey\.png/);
assert.match(html, /class="device-art device-art--badge"/);
assert.doesNotMatch(html, /class="hero-art"/);
assert.doesNotMatch(css, /\.nav-word\s*\{[^}]*display:\s*none/s);
assert.doesNotMatch(css, /\.nav-links a:last-child/);
assert.doesNotMatch(css, /\.nav-links a:nth-child/);
assert.match(css, /\.nav-links a\.nav-ext\s*\{[^}]*display:\s*none/s);
assert.match(css, /\.device-art\s*\{[^}]*max-width:\s*100%[^}]*height:\s*auto/s);
assert.match(css, /\.lightbar\.pulsing\s*\{[^}]*animation:\s*none/s);
assert.match(css, /\.etch\s*\{[^}]*rgba\(244,\s*244,\s*242,\s*0\.92\)/s);
assert.match(css, /:focus-visible\s*\{[^}]*outline:/s);
assert.match(css, /@media \(prefers-reduced-motion: reduce\)\s*\{\s*\*, \*::before, \*::after\s*\{[^}]*transition-duration/s);
assert.doesNotMatch(js, /mouseenter|addEventListener\('focus'/);
assert.doesNotMatch(js, /classList\.toggle\('is-sel'/);

/* ---------- every publisher ships the same file list ---------- */
// The repository moved to VeigaPunk; GitHub Pages does not redirect the old owner's address.
for (const rel of ['README.md', 'WEBSITE-AUDIT.md', 'website/MISSION', ...fs.readdirSync(root).filter(f => /\.(md|sh)$/.test(f)).map(f => `website/${f}`)]) {
  assert.doesNotMatch(fs.readFileSync(path.join(repo, rel), 'utf8'), /vgpnk-holdings-llc\.github\.io/, `${rel} links the dead Pages address`);
}
const stage = read('stage.sh');
for (const file of ['index.html', 'mapping.html', 'style.css', 'main.js', 'robots.txt', 'sitemap.xml', 'site.webmanifest', 'assets']) {
  assert.ok(stage.includes(file), `stage.sh does not ship ${file}`);
  assert.ok(fs.existsSync(path.join(root, file)), `stage.sh ships a missing ${file}`);
}
for (const rel of ['publish-gh-pages.sh', 'publish-omegag-site.sh', 'sync-ds4cc.sh',
  '../.github/workflows/pages-website.yml', '../.github/workflows/website-static-release.yml']) {
  assert.match(read(rel), /website\/stage\.sh|\$ROOT\/website\/stage\.sh|"\$SRC\/stage\.sh"/, `${rel} must stage through website/stage.sh`);
}
const dockerCopy = /^COPY (.+) \/usr\/share\/nginx\/html\/$/m.exec(read('Dockerfile'))[1].split(' ').sort();
assert.deepEqual(dockerCopy, [...stage.matchAll(/"\$SRC\/([\w.]+\.\w+)"/g)].map(m => m[1]).sort(), 'Dockerfile and stage.sh ship different files');
assert.match(stage, /cp -a "\$SRC\/assets" "\$DEST\/assets"/, 'stage.sh must copy assets/ whole, so the fonts and their licence reach every publisher');
assert.match(read('Dockerfile'), /^COPY assets\/ \/usr\/share\/nginx\/html\/assets\/$/m);
for (const rel of ['DEPLOY.md', 'verify-live.sh']) assert.match(read(rel), /mapping\.html/, `${rel} does not know about mapping.html`);
assert.match(read('DEPLOY.md'), /build-fonts\.mjs/, 'DEPLOY.md must say how to rebuild the font subsets');

/* ---------- main.js: lightbar demo behaviour, and nothing runs on a page without its markup ---------- */
class ClassList {
  constructor(names = []) { this.names = new Set(names); }
  add(name) { this.names.add(name); }
  remove(name) { this.names.delete(name); }
  contains(name) { return this.names.has(name); }
}
class Element {
  constructor(attrs = {}, classes = []) {
    this.attrs = { ...attrs };
    this.classList = new ClassList(classes);
    this.listeners = {};
    this.style = { setProperty: (name, value) => { this.style[name] = value; } };
    this.textContent = '';
  }
  getAttribute(name) { return this.attrs[name] ?? null; }
  setAttribute(name, value) { this.attrs[name] = value; }
  addEventListener(name, listener) { (this.listeners[name] ||= []).push(listener); }
  activate(name) { for (const listener of this.listeners[name] || []) listener(); }
}

const states = [
  ['idle', '#f4f4f2'], ['thinking', '#3b82f6'], ['complete-unread', '#34d399'],
  ['requires-input', '#f5a623'], ['error', '#ef4444'], ['unassigned', '']
];
const chips = states.map(([state, color], i) => new Element(
  { 'data-state': state, 'data-color': color, 'aria-pressed': i === 1 ? 'true' : 'false' },
  i === 1 ? ['chip', 'is-on'] : ['chip']
));
const slots = Array.from({ length: 6 }, (_, i) => new Element(
  { 'data-i': String(i + 1) }, i === 2 ? ['slot', 'is-sel'] : ['slot']
));
const bar = new Element({}, ['lightbar']);
const etch = new Element();
const live = new Element();
const stage_ = new Element();
stage_.querySelector = selector => ({ '.lightbar': bar, '.etch-state': etch, '.live-state': live }[selector]);
stage_.querySelectorAll = selector => selector === '.chip' ? chips : selector === '.slot' ? slots : [];

vm.runInNewContext(js, { document: {
  querySelector: selector => selector === '.lb-stage' ? stage_ : null,
  querySelectorAll: () => [],
} });
assert.deepEqual(Object.keys(chips[0].listeners), ['click'], 'status must change on activation only');
assert.equal(slots.findIndex(slot => slot.classList.contains('is-sel')) + 1, 3);
assert.equal(etch.textContent, 'thinking');
assert.equal(live.textContent, 'thinking');
chips[4].activate('click');
assert.equal(slots.findIndex(slot => slot.classList.contains('is-sel')) + 1, 3, 'status activation changed selected slot');
assert.equal(etch.textContent, 'error');
assert.equal(live.textContent, 'error');
assert.equal(chips.filter(chip => chip.attrs['aria-pressed'] === 'true').length, 1);
assert.equal(chips[4].attrs['aria-pressed'], 'true');

console.log('website checks: pass');
