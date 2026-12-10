/* omegaG site behaviour. No dependencies; every block is optional and the pages
   read fine without it. An inline script in each <head> puts `.js` on <html>, so
   the stylesheet lays out JS-only controls before first paint. */

/* Lightbar demo: selected-slot state projection.
   States from the runtime spec: idle / thinking / complete-unread /
   requires-input / error / unassigned. Selected projection pulses at 500 ms. */
(function () {
  var stage  = document.querySelector('.lb-stage');
  if (!stage) return;

  var bar    = stage.querySelector('.lightbar');
  var chips  = Array.prototype.slice.call(stage.querySelectorAll('.chip'));
  var etch   = stage.querySelector('.etch-state');
  var live   = stage.querySelector('.live-state');

  function hexToGlow(hex) {
    if (!hex) return 'transparent';
    var r = parseInt(hex.slice(1, 3), 16);
    var g = parseInt(hex.slice(3, 5), 16);
    var b = parseInt(hex.slice(5, 7), 16);
    return 'rgba(' + r + ',' + g + ',' + b + ',0.45)';
  }

  function setStatus(chip) {
    var color = chip.getAttribute('data-color');
    var state = chip.getAttribute('data-state');

    chips.forEach(function (c) {
      c.classList.remove('is-on');
      c.setAttribute('aria-pressed', 'false');
    });
    chip.classList.add('is-on');
    chip.setAttribute('aria-pressed', 'true');

    if (color) {
      stage.style.setProperty('--lb', color);
      stage.style.setProperty('--lb-glow', hexToGlow(color));
      bar.classList.remove('off');
      bar.classList.add('pulsing');      // selected slot pulses at 500 ms
    } else {
      // unassigned — lightbar off
      bar.classList.remove('pulsing');
      bar.classList.add('off');
    }

    if (etch) etch.textContent = state;
    if (live) live.textContent = state;
  }

  chips.forEach(function (chip) {
    chip.style.setProperty('--c', chip.getAttribute('data-color') || '#3a3a3f');
    chip.addEventListener('click', function () { setStatus(chip); });
  });

  // initial state: thinking on slot 3
  setStatus(chips[1]);
})();

/* Button map: pointing at a row lights its button on the drawing, and back. */
(function () {
  var pad = document.querySelector('.pad');
  if (!pad) return;
  var parts = Array.prototype.slice.call(pad.querySelectorAll('[data-btn]'));

  function light(name, on) {
    parts.forEach(function (el) {
      if (el.getAttribute('data-btn') === name) el.classList[on ? 'add' : 'remove']('is-hot');
    });
  }
  parts.forEach(function (el) {
    var name = el.getAttribute('data-btn');
    el.addEventListener('pointerenter', function () { light(name, true); });
    el.addEventListener('pointerleave', function () { light(name, false); });
  });
})();

/* Copy buttons on code blocks. */
(function () {
  var buttons = Array.prototype.slice.call(document.querySelectorAll('.copy'));

  function fallbackCopy(text) {
    var area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', '');
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.appendChild(area);
    area.select();
    var ok = false;
    try { ok = document.execCommand('copy'); } catch (e) { ok = false; }
    document.body.removeChild(area);
    return ok;
  }

  buttons.forEach(function (button) {
    var block = button.closest('.code');
    var pre = block && block.querySelector('pre');
    if (!pre) return;
    var timer = 0;

    function report(ok) {
      button.textContent = ok ? 'Copied' : 'Select and copy';
      button.classList[ok ? 'add' : 'remove']('is-done');
      clearTimeout(timer);
      timer = setTimeout(function () {
        button.textContent = 'Copy';
        button.classList.remove('is-done');
      }, 1800);
    }

    button.setAttribute('aria-live', 'polite');
    button.addEventListener('click', function () {
      var text = pre.textContent;
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).then(
          function () { report(true); },
          function () { report(fallbackCopy(text)); }
        );
      } else {
        report(fallbackCopy(text));
      }
    });
  });
})();

/* Mapping guide: contents panel, current-section marker, finder. */
(function () {
  var side = document.querySelector('.docs-side');
  var main = document.querySelector('.doc');
  if (!side || !main) return;

  var toggle  = side.querySelector('.toc-toggle');
  var current = side.querySelector('.toc-current');
  var links   = Array.prototype.slice.call(side.querySelectorAll('.toc a'));
  var page    = links[0].getAttribute('href').split('#')[0];
  var compact = window.matchMedia('(max-width: 960px)');

  /* ---- contents panel (phones and tablets) ---- */
  function setOpen(open) {
    side.classList[open ? 'add' : 'remove']('is-open');
    toggle.setAttribute('aria-expanded', open ? 'true' : 'false');
    if (!open) mark();
  }
  toggle.addEventListener('click', function () { setOpen(!side.classList.contains('is-open')); });
  side.addEventListener('click', function (event) {
    if (event.target.closest('a')) setOpen(false);
  });
  document.addEventListener('keydown', function (event) {
    if (event.key === 'Escape' && side.classList.contains('is-open')) {
      setOpen(false);
      toggle.focus();
    }
  });

  /* ---- current section ---- */
  var spots = links.map(function (a) {
    var el = document.getElementById(decodeURIComponent(a.getAttribute('href').split('#')[1]));
    return el ? { link: a, el: el } : null;
  }).filter(Boolean);
  var active = null;
  var queued = false;

  function mark() {
    queued = false;
    // Hold the list still while the panel is open: it must not reshuffle under a finger.
    if (side.classList.contains('is-open')) return;
    var line = compact.matches ? 72 : 96;
    var hit = spots[0];
    for (var i = 0; i < spots.length; i++) {
      if (spots[i].el.getBoundingClientRect().top <= line) hit = spots[i]; else break;
    }
    if (hit === active) return;
    if (active) active.link.removeAttribute('aria-current');
    links.forEach(function (a) { a.parentNode.classList.remove('is-open'); });
    active = hit;
    hit.link.setAttribute('aria-current', 'location');
    var item = hit.link.parentNode;
    var top = item.parentNode.parentNode;
    (top.tagName === 'LI' ? top : item).classList.add('is-open');
    current.textContent = hit.link.textContent;
    if (!compact.matches) {
      var box = side.getBoundingClientRect();
      var row = hit.link.getBoundingClientRect();
      if (row.top < box.top + 8 || row.bottom > box.bottom - 8) {
        side.scrollTop += row.top - box.top - box.height / 2;
      }
    }
  }
  window.addEventListener('scroll', function () {
    if (!queued) { queued = true; window.requestAnimationFrame(mark); }
  }, { passive: true });
  mark();

  /* ---- finder: headings and table rows ---- */
  var input   = document.getElementById('doc-find');
  var list    = document.getElementById('doc-find-results');
  var status  = side.querySelector('.find-status');
  var entries = null;
  var LIMIT   = 8;

  function text(el) { return el.textContent.replace(/\s+/g, ' ').trim(); }

  function index() {
    entries = [];
    var h2 = '';
    var h3 = '';
    Array.prototype.forEach.call(main.querySelectorAll('h2[id], h3[id], tbody tr[id]'), function (el) {
      if (el.tagName === 'TR') {
        entries.push({
          id: el.id,
          title: text(el.children[0]),
          where: h3 || h2,
          hay: text(el).toLowerCase(),
          codes: Array.prototype.map.call(el.querySelectorAll('code'), function (c) { return c.textContent.toLowerCase(); }),
          row: true
        });
        return;
      }
      var title = text(el).replace(/\s*#$/, '');
      if (el.tagName === 'H2') { h2 = title; h3 = ''; } else { h3 = title; }
      entries.push({
        id: el.id,
        title: title,
        where: el.tagName === 'H2' ? 'Section' : h2,
        hay: title.toLowerCase(),
        codes: [],
        row: false
      });
    });
  }

  function score(entry, query, terms) {
    for (var i = 0; i < terms.length; i++) if (entry.hay.indexOf(terms[i]) < 0) return 0;
    var title = entry.title.toLowerCase();
    if (!entry.row) return title.indexOf(query) === 0 ? 100 : 80;
    if (entry.codes.indexOf(query) >= 0) return 90;
    return title.indexOf(query) >= 0 ? 60 : 30;
  }

  function search() {
    var query = input.value.trim().toLowerCase();
    list.textContent = '';
    if (!query) {
      list.hidden = true;
      status.textContent = '';
      return;
    }
    if (!entries) index();
    var terms = query.split(/\s+/);
    var hits = [];
    entries.forEach(function (entry, order) {
      var s = score(entry, query, terms);
      if (s) hits.push({ entry: entry, s: s, order: order });
    });
    hits.sort(function (a, b) { return b.s - a.s || a.order - b.order; });

    hits.slice(0, LIMIT).forEach(function (hit) {
      var li = document.createElement('li');
      var a = document.createElement('a');
      var title = document.createElement('span');
      var where = document.createElement('span');
      a.href = page + '#' + hit.entry.id;
      title.className = 'find-t';
      title.textContent = hit.entry.title;
      where.className = 'find-c';
      where.textContent = hit.entry.where;
      a.appendChild(title);
      a.appendChild(where);
      li.appendChild(a);
      list.appendChild(li);
    });
    list.hidden = hits.length === 0;
    status.textContent = hits.length === 0 ? 'No match. Try a shorter word.'
      : hits.length > LIMIT ? hits.length + ' matches, showing the first ' + LIMIT + '.'
      : hits.length === 1 ? '1 match.' : hits.length + ' matches.';
  }

  input.addEventListener('input', search);
  input.addEventListener('keydown', function (event) {
    var first = list.querySelector('a');
    if (event.key === 'Enter' && first) { event.preventDefault(); first.click(); }
    if (event.key === 'ArrowDown' && first) { event.preventDefault(); first.focus(); }
    if (event.key === 'Escape' && input.value) { event.stopPropagation(); input.value = ''; search(); }
  });
  list.addEventListener('keydown', function (event) {
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    var item = event.target.closest('li');
    if (!item) return;
    event.preventDefault();
    var next = event.key === 'ArrowDown' ? item.nextElementSibling : item.previousElementSibling;
    (next ? next.querySelector('a') : input).focus();
  });
  document.addEventListener('keydown', function (event) {
    if (event.key !== '/' || event.ctrlKey || event.metaKey || event.altKey) return;
    if (/^(INPUT|TEXTAREA|SELECT)$/.test(event.target.tagName)) return;
    event.preventDefault();
    if (compact.matches) setOpen(true);
    input.focus();
  });
})();
