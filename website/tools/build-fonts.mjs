#!/usr/bin/env node
/**
 * Build the site's self-hosted font: subsets of JetBrainsMonoNL Nerd Font Mono.
 *
 *   node website/tools/build-fonts.mjs           rebuild website/assets/fonts/*.woff2
 *   node website/tools/build-fonts.mjs --check   exit 1 when a shipped file lacks a character the site uses
 *
 * The character set is a fixed base (Latin, punctuation, arrows, shapes, key
 * symbols) plus every character that occurs in the shipped text files, so a
 * new glyph in the docs is one re-run away. Rebuilding needs the Nerd Fonts
 * TTFs (Arch: ttf-jetbrains-mono-nerd) and fontTools' pyftsubset with brotli;
 * the check and the readers below are plain Node.
 */
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const site = path.resolve(here, '..');

export const FAMILY = 'JetBrainsMonoNL Nerd Font Mono';
export const FONT_DIR = path.join(site, 'assets', 'fonts');
/** The faces style.css declares. Add a weight here and in an @font-face rule together. */
export const FACES = [
  { weight: 400, style: 'Regular' },
  { weight: 700, style: 'Bold' },
];
export const faceFile = face => `JetBrainsMonoNLNerdFontMono-${face.style}.woff2`;

const SOURCE_DIR = process.env.NERD_FONT_DIR || '/usr/share/fonts/TTF';
const SOURCE_LICENCE = process.env.NERD_FONT_LICENCE || '/usr/share/licenses/ttf-jetbrains-mono-nerd/OFL.txt';
const PYFTSUBSET = process.env.PYFTSUBSET || 'pyftsubset';

/** Every character of these files must be in the font: markup and comments are ASCII, the rest is shown. */
const TEXT_FILES = ['index.html', 'mapping.html', 'style.css', 'main.js'];

/** Always shipped, when the source font has it — room for ordinary edits without a rebuild. */
const BASE = [
  [0x20, 0x7e],     // Basic Latin
  [0xa0, 0xff],     // Latin-1
  [0x2010, 0x2027], // dashes, quotes, bullets, ellipsis
  [0x2030, 0x203a], // per mille, primes, angle quotes
  [0x20ac], [0x2122],
  [0x2190, 0x2199], [0x21b5], [0x21d0, 0x21d4], [0x21e4, 0x21e7], [0x21ea], // arrows, tab, shift, caps
  [0x2212], [0x221e], [0x2248], [0x2260, 0x2261], [0x2264, 0x2265],         // − ∞ ≈ ≠ ≡ ≤ ≥
  [0x2303], [0x2318], [0x2325, 0x2326], [0x232b], [0x238b], [0x23ce], [0x2423], // ⌃ ⌘ ⌥ ⌦ ⌫ ⎋ ⏎ ␣
  [0x25a0, 0x25ff], // geometric shapes: □ △ ○ ▾ …
  [0x2713], [0x2715], [0x2717],
];

const ENTITIES = { amp: 0x26, lt: 0x3c, gt: 0x3e, quot: 0x22, apos: 0x27, nbsp: 0xa0, thinsp: 0x2009, copy: 0xa9, deg: 0xb0, rsquo: 0x2019, lsquo: 0x2018,
  ldquo: 0x201c, rdquo: 0x201d, ndash: 0x2013, mdash: 0x2014, hellip: 0x2026, middot: 0xb7, times: 0xd7, rarr: 0x2192, larr: 0x2190 };

function decodeEntities(text, file) {
  return text.replace(/&(#x[0-9a-f]+|#\d+|[a-z][a-z0-9]*);/gi, (whole, body) => {
    if (body[0] === '#') return String.fromCodePoint(/^#x/i.test(body) ? parseInt(body.slice(2), 16) : parseInt(body.slice(1), 10));
    if (!(body in ENTITIES)) throw new Error(`${file}: ${whole} is not in build-fonts.mjs ENTITIES — add it there or write the character itself`);
    return String.fromCodePoint(ENTITIES[body]);
  });
}

/** Code point → "file:line" of its first use, for every character the site can display. */
export function siteCodepoints() {
  const seen = new Map();
  for (const file of TEXT_FILES) {
    const raw = fs.readFileSync(path.join(site, file), 'utf8');
    const lines = (file.endsWith('.html') ? decodeEntities(raw, file) : raw).split('\n');
    lines.forEach((line, n) => {
      for (const ch of line) {
        const cp = ch.codePointAt(0);
        if (cp >= 0x20 && !seen.has(cp)) seen.set(cp, `${file}:${n + 1}`);
      }
    });
  }
  return seen;
}

/* ---------- font readers: cmap, family name and weight from TTF or WOFF2 ---------- */

const WOFF2_TAGS = ('cmap head hhea hmtx maxp name OS/2 post cvt_ fpgm glyf loca prep CFF_ VORG EBDT EBLC gasp hdmx kern LTSH PCLT VDMX vhea vmtx ' +
  'BASE GDEF GPOS GSUB EBSC JSTF MATH CBDT CBLC COLR CPAL SVG_ sbix acnt avar bdat bloc bsln cvar fdsc feat fmtx fvar gvar hsty just lcar mort morx ' +
  'opbd prop trak Zapf Silf Glat Gloc Feat Sill').split(' ').map(tag => tag.replace('_', ' '));

function sfntTables(buf) {
  const tables = {};
  const count = buf.readUInt16BE(4);
  for (let i = 0; i < count; i++) {
    const at = 12 + i * 16;
    const offset = buf.readUInt32BE(at + 8);
    tables[buf.toString('latin1', at, at + 4)] = buf.subarray(offset, offset + buf.readUInt32BE(at + 12));
  }
  return tables;
}

function woff2Tables(buf) {
  const count = buf.readUInt16BE(12);
  const compressed = buf.readUInt32BE(20);
  let at = 48;
  const base128 = () => {
    let value = 0;
    for (let i = 0; i < 5; i++) {
      const byte = buf[at++];
      value = value * 128 + (byte & 0x7f);
      if (!(byte & 0x80)) return value;
    }
    throw new Error('bad WOFF2 table directory');
  };
  const entries = [];
  for (let i = 0; i < count; i++) {
    const flags = buf[at++];
    let tag = WOFF2_TAGS[flags & 0x3f];
    if ((flags & 0x3f) === 63) { tag = buf.toString('latin1', at, at + 4); at += 4; }
    const transform = flags >> 6;
    const length = base128();
    const transformed = tag === 'glyf' || tag === 'loca' ? transform === 0 : transform !== 0;
    entries.push({ tag, length: transformed ? base128() : length, transformed });
  }
  const data = zlib.brotliDecompressSync(buf.subarray(at, at + compressed));
  const tables = {};
  let offset = 0;
  for (const entry of entries) {
    if (!entry.transformed) tables[entry.tag] = data.subarray(offset, offset + entry.length);
    offset += entry.length;
  }
  return tables;
}

function cmapCodepoints(cmap) {
  const subtables = [];
  for (let i = 0; i < cmap.readUInt16BE(2); i++) {
    const at = 4 + i * 8;
    const sub = cmap.subarray(cmap.readUInt32BE(at + 4));
    subtables.push({ unicode: cmap.readUInt16BE(at) === 0 || cmap.readUInt16BE(at) === 3, format: sub.readUInt16BE(0), sub });
  }
  const pick = subtables.find(t => t.unicode && t.format === 12) || subtables.find(t => t.unicode && t.format === 4);
  if (!pick) throw new Error('no Unicode cmap subtable (format 4 or 12)');
  const { sub, format } = pick;
  const covered = new Set();
  if (format === 12) {
    for (let i = 0; i < sub.readUInt32BE(12); i++) {
      const at = 16 + i * 12;
      for (let cp = sub.readUInt32BE(at); cp <= sub.readUInt32BE(at + 4); cp++) covered.add(cp);
    }
    return covered;
  }
  const segs = sub.readUInt16BE(6) / 2;
  const ends = 14, starts = ends + segs * 2 + 2, deltas = starts + segs * 2, offsets = deltas + segs * 2;
  for (let i = 0; i < segs; i++) {
    const start = sub.readUInt16BE(starts + i * 2);
    const end = sub.readUInt16BE(ends + i * 2);
    const delta = sub.readUInt16BE(deltas + i * 2);
    const rangeOffset = sub.readUInt16BE(offsets + i * 2);
    for (let cp = start; cp <= end && cp !== 0xffff; cp++) {
      let glyph = cp;
      if (rangeOffset) {
        glyph = sub.readUInt16BE(offsets + i * 2 + rangeOffset + (cp - start) * 2);
        if (glyph === 0) continue;
      }
      if ((glyph + delta) & 0xffff) covered.add(cp);
    }
  }
  return covered;
}

function familyName(name) {
  const strings = name.readUInt16BE(4);
  const found = {};
  for (let i = 0; i < name.readUInt16BE(2); i++) {
    const at = 6 + i * 12;
    if (name.readUInt16BE(at) !== 3) continue; // Windows platform: UTF-16BE
    const start = strings + name.readUInt16BE(at + 10);
    const utf16 = Buffer.from(name.subarray(start, start + name.readUInt16BE(at + 8))).swap16().toString('utf16le');
    found[name.readUInt16BE(at + 6)] ??= utf16;
  }
  return found[16] || found[1];
}

/** { family, weight, codepoints, bytes } of a .ttf or .woff2 file. */
export function readFont(file) {
  const buf = fs.readFileSync(file);
  const tables = buf.toString('latin1', 0, 4) === 'wOF2' ? woff2Tables(buf) : sfntTables(buf);
  return {
    family: familyName(tables.name),
    weight: tables['OS/2'].readUInt16BE(4),
    codepoints: cmapCodepoints(tables.cmap),
    bytes: buf.length,
  };
}

const hex = cp => `U+${cp.toString(16).toUpperCase().padStart(4, '0')}`;

/** Characters the site uses that `codepoints` lacks, as readable strings. */
export function missingFrom(codepoints, used = siteCodepoints()) {
  return [...used].filter(([cp]) => !codepoints.has(cp)).map(([cp, where]) => `${hex(cp)} "${String.fromCodePoint(cp)}" (${where})`);
}

function ranges(codepoints) {
  const sorted = [...codepoints].sort((a, b) => a - b);
  const out = [];
  for (let i = 0; i < sorted.length; i++) {
    let j = i;
    while (sorted[j + 1] === sorted[j] + 1) j++;
    out.push(j > i ? `${hex(sorted[i])}-${hex(sorted[j]).slice(2)}` : hex(sorted[i]));
    i = j;
  }
  return out.join(',');
}

function build() {
  const used = siteCodepoints();
  fs.mkdirSync(FONT_DIR, { recursive: true });
  for (const stale of fs.readdirSync(FONT_DIR)) fs.rmSync(path.join(FONT_DIR, stale));
  fs.copyFileSync(SOURCE_LICENCE, path.join(FONT_DIR, 'OFL.txt'));

  for (const face of FACES) {
    const source = path.join(SOURCE_DIR, `JetBrainsMonoNLNerdFontMono-${face.style}.ttf`);
    const original = readFont(source);
    if (original.family !== FAMILY || original.weight !== face.weight) throw new Error(`${source} is ${original.family} ${original.weight}, expected ${FAMILY} ${face.weight}`);
    const missing = missingFrom(original.codepoints, used);
    if (missing.length) throw new Error(`${FAMILY} ${face.style} has no glyph for:\n  ${missing.join('\n  ')}\nUse another character in the page.`);

    const wanted = new Set(used.keys());
    for (const [from, to = from] of BASE) for (let cp = from; cp <= to; cp++) if (original.codepoints.has(cp)) wanted.add(cp);

    const out = path.join(FONT_DIR, faceFile(face));
    execFileSync(PYFTSUBSET, [
      source,
      `--output-file=${out}`,
      '--flavor=woff2',
      `--unicodes=${ranges(wanted)}`,
      '--layout-features=',      // the NL cut has no ligatures; keep it that way
      '--name-IDs=*',            // copyright, trademark and licence strings stay in the file
      '--notdef-outline',
      '--no-recalc-timestamp',   // same input, same bytes
      '--drop-tables+=PfEd',     // FontForge's private table
    ], { stdio: ['ignore', 'inherit', 'inherit'] });

    const built = readFont(out);
    const lost = [...wanted].filter(cp => !built.codepoints.has(cp));
    if (lost.length) throw new Error(`${out} lost ${lost.map(hex).join(' ')}`);
    console.log(`${path.relative(site, out)}  ${face.weight}  ${built.codepoints.size} characters  ${built.bytes} bytes`);
  }
}

function check() {
  const used = siteCodepoints();
  let bad = false;
  for (const face of FACES) {
    const missing = missingFrom(readFont(path.join(FONT_DIR, faceFile(face))).codepoints, used);
    if (missing.length) { bad = true; console.error(`${faceFile(face)} lacks:\n  ${missing.join('\n  ')}`); }
  }
  if (bad) { console.error('run: node website/tools/build-fonts.mjs'); process.exit(1); }
  console.log(`fonts cover all ${used.size} characters the site uses`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (process.argv.includes('--check')) check(); else build();
}
