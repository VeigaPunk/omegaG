#!/usr/bin/env node
/**
 * Render docs/MAPPING.md as website/mapping.html.
 *
 *   node website/tools/build-mapping.mjs           write the page
 *   node website/tools/build-mapping.mjs --check   exit 1 when the committed page is stale
 *
 * Plain Node, no packages. The converter accepts exactly the Markdown the guide
 * uses — headings, paragraphs, pipe tables, fenced code, `-` lists, inline code,
 * bold, links and \( \) inline math — and throws on anything else, so the page
 * can never silently drop or mangle part of the document.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, '..', '..');
export const SOURCE = path.join(repo, 'docs', 'MAPPING.md');
export const OUTPUT = path.join(repo, 'website', 'mapping.html');

const PAGE = 'mapping.html';
const SITE = 'https://veigapunk.github.io/omegag-site/';
const REPO_URL = 'https://github.com/VeigaPunk/omegaG';
const RESERVED_IDS = new Set(['main', 'first-mapping', 'doc-side', 'doc-toc', 'doc-find', 'doc-find-results']);

/* Sentences the hand-written "first mapping" path relies on. Each must still be
   in the guide, or the path may contradict it and the build stops. */
const QUICK_PATH_FACTS = [
  'Tray → **Open config**',
  'creates it from its commented template',
  'Open `%APPDATA%\\ds4cc\\config.toml` in a text editor',
  'share = "ctrl+shift+p"',
  'All button assignments not shown in that fragment keep their existing defaults.',
  'Tray → **Reload config**',
  'Restart `ds4cc`.',
  'Create on DualSense / Share on DS4 | `share`',
  '`journalctl --user -u ds4cc -f`',
  'logs `unknown button mapping "..."`',
  'copy the keys you want into your existing configuration rather than pasting the same table twice',
];

const esc = s => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const unesc = s => s.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&amp;/g, '&');

/* ---------- inline ---------- */

/** Index just past the code span opening at `i`, or -1 when it never closes. */
function codeEnd(s, i) {
  let n = 0;
  while (s[i + n] === '`') n++;
  let j = i + n;
  while (j < s.length) {
    if (s[j] !== '`') { j++; continue; }
    let m = 0;
    while (s[j + m] === '`') m++;
    if (m === n) return j + m;
    j += m;
  }
  return -1;
}

function codeSpan(s, i, end) {
  let n = 0;
  while (s[i + n] === '`') n++;
  let body = s.slice(i + n, end - n);
  if (body.length > 1 && body.startsWith(' ') && body.endsWith(' ') && body.trim()) body = body.slice(1, -1);
  return `<code>${esc(body)}</code>`;
}

/** The two formulas the guide writes in TeX; any other command stops the build. */
function tex(src) {
  let out = '';
  let i = 0;
  while (i < src.length) {
    const rest = src.slice(i);
    let m;
    if ((m = /^\\operatorname\{([a-z]+)\}/.exec(rest))) { out += m[1]; i += m[0].length; continue; }
    if (rest.startsWith('\\,')) { out += ' · '; i += 2; continue; }
    if ((m = /^\^\{([0-9.]+)\}/.exec(rest))) { out += `<sup>${m[1]}</sup>`; i += m[0].length; continue; }
    if (src[i] === '\\') throw new Error(`unsupported TeX in \\(${src}\\)`);
    out += /[a-z]/.test(src[i]) ? `<var>${src[i]}</var>` : esc(src[i]);
    i++;
  }
  return `<span class="math">${out}</span>`;
}

function link(text, href) {
  if (/^https?:\/\//.test(href)) return `<a href="${esc(href)}" target="_blank" rel="noopener noreferrer">${inline(text)}</a>`;
  if (href.startsWith('#')) return `<a href="${PAGE}${esc(href)}">${inline(text)}</a>`;
  throw new Error(`link target "${href}" would not resolve on the site; use an absolute URL or a #section`);
}

export function inline(s) {
  let out = '';
  let i = 0;
  while (i < s.length) {
    const ch = s[i];
    if (ch === '`') {
      const end = codeEnd(s, i);
      if (end < 0) throw new Error(`unclosed code span in: ${s}`);
      out += codeSpan(s, i, end);
      i = end;
      continue;
    }
    if (s.startsWith('\\(', i)) {
      const end = s.indexOf('\\)', i);
      if (end < 0) throw new Error(`unclosed \\( in: ${s}`);
      out += tex(s.slice(i + 2, end));
      i = end + 2;
      continue;
    }
    if (s.startsWith('**', i)) {
      let j = i + 2;
      while (j < s.length && !s.startsWith('**', j)) j = s[j] === '`' ? Math.max(codeEnd(s, j), j + 1) : j + 1;
      if (j >= s.length) throw new Error(`unclosed ** in: ${s}`);
      const inner = s.slice(i + 2, j);
      out += `<strong${inner.endsWith(':') ? ' class="k"' : ''}>${inline(inner)}</strong>`;
      i = j + 2;
      continue;
    }
    if (ch === '[') {
      const m = /^\[([^\]]+)\]\(([^)\s]+)\)/.exec(s.slice(i));
      if (m) { out += link(m[1], m[2]); i += m[0].length; continue; }
    }
    if (ch === '\\' && /[\\`*_{}[\]()#+\-.!|<>~]/.test(s[i + 1] || '')) { out += esc(s[i + 1]); i += 2; continue; }
    if (ch === '*') throw new Error(`unsupported emphasis marker in: ${s}`);
    out += esc(ch);
    i++;
  }
  return out;
}

const plain = s => unesc(inline(s).replace(/<[^>]+>/g, ''));

/* ---------- blocks ---------- */

/** Split a table row. A pipe inside a code span stays in its cell; `\|` is a literal pipe. */
export function splitRow(line) {
  const s = line.trim();
  if (!s.startsWith('|') || !s.endsWith('|')) throw new Error(`table row must start and end with |: ${line}`);
  const cells = [];
  let cur = '';
  let i = 1;
  while (i < s.length) {
    const ch = s[i];
    if (ch === '\\' && s[i + 1] === '|') { cur += '|'; i += 2; continue; }
    if (ch === '`') {
      const end = codeEnd(s, i);
      if (end > 0) { cur += s.slice(i, end).replace(/\\\|/g, '|'); i = end; continue; }
    }
    if (ch === '|') { cells.push(cur.trim()); cur = ''; i++; continue; }
    cur += ch;
    i++;
  }
  return cells;
}

const isRule = line => /^\|(\s*:?-{3,}:?\s*\|)+$/.test(line.trim());

function parse(md) {
  const lines = md.replace(/\r\n/g, '\n').split('\n');
  const blocks = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) { i++; continue; }
    let m;
    if ((m = /^```(\w*)\s*$/.exec(line))) {
      const body = [];
      i++;
      while (i < lines.length && !/^```\s*$/.test(lines[i])) body.push(lines[i++]);
      if (i >= lines.length) throw new Error('unclosed code fence');
      i++;
      blocks.push({ type: 'code', lang: m[1], text: body.join('\n') });
      continue;
    }
    if ((m = /^(#{1,3}) (.+)$/.exec(line))) {
      blocks.push({ type: 'h', level: m[1].length, text: m[2].trim() });
      i++;
      continue;
    }
    if (line.startsWith('|')) {
      if (!isRule(lines[i + 1] || '')) throw new Error(`table without a header rule at line ${i + 1}`);
      const head = splitRow(line);
      const rows = [];
      i += 2;
      while (i < lines.length && lines[i].startsWith('|')) {
        const row = splitRow(lines[i]);
        if (row.length !== head.length) throw new Error(`line ${i + 1}: ${row.length} cells under ${head.length} headers`);
        rows.push(row);
        i++;
      }
      blocks.push({ type: 'table', head, rows });
      continue;
    }
    if (line.startsWith('- ')) {
      const items = [];
      while (i < lines.length && lines[i].startsWith('- ')) items.push(lines[i++].slice(2));
      blocks.push({ type: 'ul', items });
      continue;
    }
    if (/^(#{4,} |>|\s{4}|\t|<|\d+\. |[*+] |!\[)/.test(line)) throw new Error(`unsupported Markdown at line ${i + 1}: ${line}`);
    const para = [];
    while (i < lines.length && lines[i].trim() && !/^(```|#{1,6} |\||- )/.test(lines[i])) para.push(lines[i++].trim());
    blocks.push({ type: 'p', text: para.join(' ') });
  }
  return blocks;
}

/** GitHub's heading anchors, so links into the page match links into the .md file. */
function slugger() {
  const seen = new Map();
  return text => {
    const base = text.toLowerCase().replace(/[^\p{L}\p{N} _-]/gu, '').replace(/ /g, '-');
    const n = seen.get(base) || 0;
    seen.set(base, n + 1);
    const id = n ? `${base}-${n}` : base;
    if (!id || RESERVED_IDS.has(id)) throw new Error(`heading "${text}" needs an id the page chrome does not use`);
    return id;
  };
}

/* ---------- rendering ---------- */

function toml(src) {
  return src.split('\n').map(line => {
    let m;
    if (/^\s*#/.test(line)) return `<span class="c">${esc(line)}</span>`;
    if (/^\s*\[.*\]\s*$/.test(line)) return `<span class="t">${esc(line)}</span>`;
    if ((m = /^(\s*[\w.-]+)(\s*=\s*)(.*)$/.exec(line))) {
      return `<span class="a">${esc(m[1])}</span>${esc(m[2])}<span class="${/^["']/.test(m[3]) ? 's' : 'n'}">${esc(m[3])}</span>`;
    }
    return esc(line);
  }).join('\n');
}

function codeBlock(block) {
  const lang = block.lang || 'text';
  const body = lang === 'toml' ? toml(block.text) : esc(block.text);
  return `<div class="code">
<div class="code-bar"><span class="code-lang">${esc(lang)}</span><button class="copy" type="button">Copy</button></div>
<pre tabindex="0"><code>${body}</code></pre>
</div>`;
}

function table(block, rowId) {
  const labels = block.head.map(h => esc(plain(h)));
  const head = block.head.map(h => `<th scope="col">${inline(h)}</th>`).join('');
  const rows = block.rows.map(row => {
    const cells = row.map((cell, c) => c === 0
      ? `<th scope="row" data-label="${labels[c]}">${inline(cell)}</th>`
      : `<td data-label="${labels[c]}">${inline(cell)}</td>`).join('');
    return `<tr id="${rowId()}">${cells}</tr>`;
  }).join('\n');
  return `<div class="table-wrap">
<table class="cols-${block.head.length}">
<thead><tr>${head}</tr></thead>
<tbody>
${rows}
</tbody>
</table>
</div>`;
}

function heading(block) {
  const label = esc(plain(block.text));
  return `<h${block.level} id="${block.id}">${inline(block.text)} <a class="anchor" href="${PAGE}#${block.id}" aria-label="Link to “${label}”">#</a></h${block.level}>`;
}

function body(blocks) {
  const out = [];
  let open = false;
  let hid = '';
  let row = 0;
  const rowId = () => `${hid}-r${++row}`;
  for (const block of blocks) {
    if (block.type === 'h') {
      if (block.level === 2) {
        if (open) out.push('</section>');
        out.push(`<section class="doc-sec" aria-labelledby="${block.id}">`);
        open = true;
      }
      hid = block.id;
      row = 0;
      out.push(heading(block));
    } else if (block.type === 'p') {
      out.push(`<p${block.text.startsWith('**Syntax:**') ? ' class="sig"' : ''}>${inline(block.text)}</p>`);
    } else if (block.type === 'code') {
      out.push(codeBlock(block));
    } else if (block.type === 'table') {
      out.push(table(block, rowId));
    } else if (block.type === 'ul') {
      out.push(`<ul>\n${block.items.map(item => `<li>${inline(item)}</li>`).join('\n')}\n</ul>`);
    }
  }
  if (open) out.push('</section>');
  return out.join('\n');
}

function toc(blocks) {
  const out = [];
  let inner = false;
  for (const block of blocks) {
    if (block.type !== 'h' || block.level === 1) continue;
    const item = `<a href="${PAGE}#${block.id}">${inline(block.text)}</a>`;
    if (block.level === 2) {
      if (inner) out.push('</ol>');
      if (out.length) out.push('</li>');
      out.push(`<li>${item}`);
      inner = false;
    } else {
      if (!inner) out.push('<ol>');
      inner = true;
      out.push(`<li>${item}</li>`);
    }
  }
  if (inner) out.push('</ol>');
  out.push('</li>');
  return out.join('\n');
}

function quickPath(blocks) {
  const grammar = [];
  let inGrammar = false;
  for (const block of blocks) {
    if (block.type !== 'h') continue;
    if (block.level === 2) inGrammar = block.id === 'action-grammar-reference';
    else if (inGrammar && block.level === 3) grammar.push(block);
  }
  if (grammar.length < 10) throw new Error('"Action grammar reference" section not found');
  const need = id => {
    if (!blocks.some(b => b.type === 'h' && b.id === id)) throw new Error(`quick path links to missing section #${id}`);
    return `${PAGE}#${id}`;
  };
  const chips = grammar.map(h => `<li><a href="${PAGE}#${h.id}">${inline(h.text)}</a></li>`).join('\n');
  const snippet = codeBlock({ lang: 'toml', text: '[buttons]\nshare = "ctrl+shift+p"' });
  return `<section class="quick" id="first-mapping" aria-labelledby="first-mapping-title">
<p class="eyebrow">Start here</p>
<h2 id="first-mapping-title">Your first mapping in 60 seconds</h2>
<ol class="steps">
<li>
<h3>Open the config</h3>
<p><b>Linux:</b> tray → <strong>Open config</strong>. If the file is missing, omegaG creates it from its commented template. <b>Windows:</b> open <code>%APPDATA%\\ds4cc\\config.toml</code> in a text editor.</p>
</li>
<li>
<h3>Give one button a new action</h3>
${snippet}
<p>Every button you do not mention keeps its default. If the file already has a <code>[buttons]</code> table, add the line to it instead of pasting the table twice.</p>
</li>
<li>
<h3>Apply it</h3>
<p><b>Linux:</b> tray → <strong>Reload config</strong>. <b>Windows:</b> restart <code>ds4cc</code>.</p>
</li>
<li>
<h3>Press the button</h3>
<p><code>share</code> is Create on a DualSense, Share on a DualShock 4. Nothing happened? On Linux, <code>journalctl --user -u ds4cc -f</code> shows <code>unknown button mapping "..."</code> for a value omegaG could not read — see <a href="${need('troubleshooting')}">Troubleshooting</a>.</p>
</li>
</ol>
<div class="quick-next">
<p class="quick-next-title">Now pick what a button should do</p>
<ul class="chips">
${chips}
</ul>
<p class="quick-more">Then: <a href="${need('the-controller')}">every button key</a> · <a href="${need('key-names')}">key names</a> · <a href="${need('long-press')}">long press</a> · <a href="${need('profiles-and-feedback')}">profiles</a> · <a href="${need('recipes')}">recipes</a></p>
</div>
</section>`;
}

export function renderMappingPage(md) {
  for (const fact of QUICK_PATH_FACTS) {
    if (!md.includes(fact)) throw new Error(`docs/MAPPING.md no longer says: ${fact}\n  → update the "first mapping" path in website/tools/build-mapping.mjs to match the guide`);
  }
  const blocks = parse(md);
  const slug = slugger();
  for (const block of blocks) if (block.type === 'h' && block.level > 1) block.id = slug(plain(block.text));

  const first = blocks.findIndex(b => b.type === 'h' && b.level === 2);
  if (blocks[0]?.type !== 'h' || blocks[0].level !== 1 || first < 0) throw new Error('expected "# Title", an introduction, then "## " sections');
  const intro = blocks.slice(1, first);
  if (!intro.every(b => b.type === 'p')) throw new Error('the introduction must be plain paragraphs');
  const sections = blocks.slice(first);
  if (sections.some(b => b.type === 'h' && b.level === 1)) throw new Error('only one "# " title is supported');

  const title = plain(blocks[0].text);
  const description = 'Change what every DualSense button does in omegaG: the omp default map, every action a button can take, key names, long press, profiles, recipes and troubleshooting.';

  return `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <!-- Generated from docs/MAPPING.md by website/tools/build-mapping.mjs — edit the guide, then re-run it. -->
  <title>Mapping guide — omegaG</title>
  <meta name="description" content="${description}">
  <meta name="author" content="VeigaPunk">
  <meta name="color-scheme" content="dark">
  <meta name="theme-color" content="#0a0a0b">
  <meta name="referrer" content="strict-origin-when-cross-origin">
  <meta property="og:title" content="Mapping guide — omegaG">
  <meta property="og:description" content="${description}">
  <meta property="og:type" content="article">
  <meta property="og:site_name" content="omegaG">
  <meta property="og:locale" content="en_US">
  <meta property="og:url" content="${SITE}${PAGE}">
  <meta property="og:image" content="${SITE}assets/masterpiece.png">
  <meta property="og:image:width" content="1920">
  <meta property="og:image:height" content="840">
  <meta property="og:image:alt" content="DualSense silhouette beside a neon pink Vibe City sign">
  <meta name="twitter:card" content="summary_large_image">
  <meta name="twitter:title" content="Mapping guide — omegaG">
  <meta name="twitter:description" content="${description}">
  <meta name="twitter:image" content="${SITE}assets/masterpiece.png">
  <meta name="twitter:image:alt" content="DualSense silhouette beside a neon pink Vibe City sign">
  <link rel="canonical" href="${SITE}${PAGE}">
  <link rel="icon" type="image/x-icon" href="assets/favicon.ico">
  <link rel="apple-touch-icon" sizes="180x180" href="assets/apple-touch-icon.png">
  <link rel="manifest" href="site.webmanifest">
  <link rel="preload" href="assets/fonts/JetBrainsMonoNLNerdFontMono-Regular.woff2" as="font" type="font/woff2" crossorigin>
  <script>document.documentElement.className = 'js';</script>
  <link rel="stylesheet" href="style.css">
</head>
<body class="docs-page">

<a class="skip-link" href="${PAGE}#main">Skip to content</a>

<nav class="nav" aria-label="Primary navigation">
  <a href="./" class="nav-brand">
    <picture>
      <source srcset="assets/controller-mark.webp" type="image/webp">
      <img src="assets/controller-mark.png" alt="" class="nav-mark" width="128" height="128" decoding="async">
    </picture>
    <span class="nav-word">omegaG</span>
  </a>
  <div class="nav-links">
    <a href="./#map">Map</a>
    <a href="${PAGE}" aria-current="page">Guide</a>
    <a href="./#install">Install</a>
    <a href="${REPO_URL}" target="_blank" rel="noopener noreferrer">GitHub</a>
    <a class="nav-ext" href="https://ds4cc.com/">ds4cc.com</a>
  </div>
</nav>

<div class="docs">
<aside class="docs-side" id="doc-side">
<button class="toc-toggle" type="button" aria-expanded="false" aria-controls="doc-toc"><span class="toc-toggle-label">On this page</span><span class="toc-current"></span></button>
<div class="toc-panel" id="doc-toc">
<div class="find" role="search">
<label for="doc-find">Find an action or key</label>
<input id="doc-find" type="search" autocomplete="off" autocapitalize="none" spellcheck="false" placeholder="macro, pgup, long press…" aria-controls="doc-find-results">
<p class="find-status" role="status" aria-live="polite"></p>
<ol class="find-results" id="doc-find-results" hidden></ol>
</div>
<nav class="toc" aria-label="On this page">
<p class="toc-title">On this page</p>
<ol>
<li><a href="${PAGE}#first-mapping">Your first mapping</a></li>
${toc(sections)}
</ol>
</nav>
</div>
</aside>

<main id="main" class="doc">
<header class="doc-head">
<p class="eyebrow">omegaG · mapping guide</p>
<h1>${esc(title)}</h1>
${body(intro)}
</header>

${quickPath(sections)}

${body(sections)}

<p class="doc-source">This page is generated from <a href="${REPO_URL}/blob/master/docs/MAPPING.md" target="_blank" rel="noopener noreferrer"><code>docs/MAPPING.md</code></a>. Every configuration example in it is checked against the real mapper by a unit test.</p>
</main>
</div>

<footer class="footer footer--docs">
  <p class="footer-links">
    <a href="./">omegaG</a>
    &nbsp;·&nbsp;
    <a href="./#map">Button map</a>
    &nbsp;·&nbsp;
    <a href="./#install">Install 3.3.0</a>
    &nbsp;·&nbsp;
    <a href="${REPO_URL}" target="_blank" rel="noopener noreferrer">GitHub</a>
    &nbsp;·&nbsp;
    <a href="https://ds4cc.com/">ds4cc.com</a>
    &nbsp;·&nbsp;
    MIT License
  </p>
</footer>

<script src="main.js"></script>
<script src="https://muse-helper.vgpnk1337.workers.dev/helper.js" defer></script>
</body>
</html>
`;
}

export const buildMappingPage = () => renderMappingPage(fs.readFileSync(SOURCE, 'utf8'));

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const html = buildMappingPage();
  if (process.argv.includes('--check')) {
    if (!fs.existsSync(OUTPUT) || fs.readFileSync(OUTPUT, 'utf8') !== html) {
      console.error('website/mapping.html is stale — run: node website/tools/build-mapping.mjs');
      process.exit(1);
    }
    console.log('website/mapping.html is up to date');
  } else {
    fs.writeFileSync(OUTPUT, html);
    console.log(`wrote ${path.relative(repo, OUTPUT)} (${html.length} bytes)`);
  }
}
