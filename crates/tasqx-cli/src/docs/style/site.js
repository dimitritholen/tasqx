(function () {
  function list(sel, root) {
    return Array.prototype.slice.call((root || document).querySelectorAll(sel));
  }
  var navEl = document.getElementById('nav');
  var tree = document.getElementById('navtree');
  var hits = document.getElementById('navhits');
  var queryBox = document.getElementById('navq');
  var navLinks = list('nav a[data-page]');
  var TAB_KEY = 'tasqx-docs-tab';

  function readStore(k) {
    try { return window.localStorage.getItem(k); } catch (e) { return null; }
  }
  function writeStore(k, v) {
    try { window.localStorage.setItem(k, v); } catch (e) { /* storage refused */ }
  }

  // ---- code tabs -----------------------------------------------------------
  function applyTab(box, label) {
    var panels = list('.tabpanel', box), found = null;
    panels.forEach(function (p) {
      if (p.getAttribute('data-tab') === label) { found = p; }
    });
    if (!found) { return false; }
    panels.forEach(function (p) { p.classList.toggle('active', p === found); });
    list('.tab', box).forEach(function (b) {
      b.classList.toggle('active', b.getAttribute('data-tab') === label);
    });
    return true;
  }
  var storedTab = readStore(TAB_KEY);
  if (storedTab) {
    list('.tabs').forEach(function (box) {
      var panels = list('.tabpanel', box), wanted = null;
      panels.forEach(function (p) {
        if (p.getAttribute('data-tab') === storedTab) { wanted = p; }
      });
      // A remembered label whose panel is a placeholder is not applied: the
      // reader would land on "coming soon" in every section at once.
      if (wanted && !wanted.querySelector('.soon')) { applyTab(box, storedTab); }
    });
  }

  // ---- sidebar search ------------------------------------------------------
  // No index: the document is the index. Sidebar entries filter by label, and a
  // typed query also lists every matching heading and parameter across pages.
  var HIT_LIMIT = 14;
  function labelOfPage(page) {
    if (!page) { return ''; }
    var a = null;
    navLinks.forEach(function (x) {
      if (x.getAttribute('data-page') === page.id) { a = x; }
    });
    return a ? a.textContent : page.id;
  }
  function clearHits() {
    while (hits.firstChild) { hits.removeChild(hits.firstChild); }
  }
  function search() {
    var text = (queryBox.value || '').trim().toLowerCase();
    clearHits();
    if (!text) {
      hits.hidden = true;
      navLinks.forEach(function (a) { a.classList.remove('off'); });
      list('.navsec', tree).forEach(function (s) { s.classList.remove('off'); });
      return;
    }
    navLinks.forEach(function (a) {
      a.classList.toggle('off', a.textContent.toLowerCase().indexOf(text) < 0);
    });
    // A section with nothing left showing goes too — including the empty ones,
    // whose "coming soon" is an answer to nobody's query.
    list('.navsec', tree).forEach(function (s) {
      s.classList.toggle('off', !list('a[data-page]', s).some(function (a) {
        return !a.classList.contains('off');
      }));
    });
    var n = 0;
    list('.page h3, .page h4, .page [data-param]').forEach(function (el) {
      if (n >= HIT_LIMIT) { return; }
      var name = el.getAttribute('data-param') || el.textContent;
      if (name.toLowerCase().indexOf(text) < 0) { return; }
      var page = el.closest ? el.closest('.page') : null;
      var id = el.id || (page ? page.id : '');
      if (!id) { return; }
      n++;
      var a = document.createElement('a');
      a.className = 'hit';
      a.setAttribute('href', '#' + id);
      a.textContent = name;
      var where = document.createElement('span');
      where.className = 'hit-x';
      where.textContent = labelOfPage(page);
      a.appendChild(where);
      hits.appendChild(a);
    });
    if (!n) {
      var none = document.createElement('div');
      none.className = 'nohits';
      none.textContent = 'No matches';
      hits.appendChild(none);
    }
    hits.hidden = false;
  }
  if (queryBox && hits && tree) {
    queryBox.addEventListener('input', search);
    queryBox.addEventListener('search', search);
  }

  // ---- one click handler for the whole document ----------------------------
  document.addEventListener('click', function (e) {
    var t = e.target;
    if (!t || !t.classList) { return; }

    if (t.classList.contains('tab')) {
      var box = t.closest ? t.closest('.tabs') : null;
      var label = t.getAttribute('data-tab');
      if (box && applyTab(box, label)) { writeStore(TAB_KEY, label); }
      return;
    }
    if (t.classList.contains('copy')) { copyFrom(t); return; }
    if (t.id === 'navtoggle') {
      e.stopPropagation();
      if (navEl) {
        var open = navEl.classList.toggle('open');
        t.setAttribute('aria-expanded', open ? 'true' : 'false');
      }
      return;
    }
    // Following a link closes the drawer, so the page it opens is not
    // under it.
    var link = t.closest ? t.closest('a[href^="#"]') : null;
    if (link && navEl) { navEl.classList.remove('open'); }
  });

  // ---- copy buttons: clipboard where available, a textarea where not -------
  function copyFrom(btn) {
    var box = btn.closest ? btn.closest('.snip, .termbox') : null;
    if (!box) { return; }
    var node = box.querySelector('pre.cmd code') || box.querySelector('pre.term');
    if (!node) { return; }
    var text = node.textContent;
    function done() {
      btn.textContent = 'Copied';
      btn.classList.add('ok');
      setTimeout(function () {
        btn.textContent = 'Copy';
        btn.classList.remove('ok');
      }, 1200);
    }
    function fallback() {
      try {
        var ta = document.createElement('textarea');
        ta.value = text;
        ta.setAttribute('readonly', '');
        ta.style.position = 'fixed';
        ta.style.top = '-1000px';
        document.body.appendChild(ta);
        ta.select();
        document.execCommand('copy');
        document.body.removeChild(ta);
        done();
      } catch (err) { /* nothing left to try; the text is on screen */ }
    }
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(done, fallback);
    } else {
      fallback();
    }
  }
}());