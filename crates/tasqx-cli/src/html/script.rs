//! The page's one inline script.

/// The page's one inline script (D48b): flips which scope's server-rendered
/// blocks show, searches the index, and opens a task in an overlay. Nothing
/// here aggregates, fetches, or touches the History API. Readable on purpose:
/// the generated file is a document a reader may need to trust.
pub(super) const SCRIPT: &str = r##"(function () {
"use strict";
var root = document.documentElement, $ = function (id) { return document.getElementById(id); };
root.classList.add("js");
var IX = JSON.parse($("ix").textContent), P = IX.p, T = IX.t, N = IX.n, BY = {};
T.forEach(function (t) { BY[t[0]] = t; });
var D0 = Date.UTC(IX.d0[0], IX.d0[1] - 1, IX.d0[2]);
var MON = ["Jan","Feb","Mar","Apr","May","Jun","Jul","Aug","Sep","Oct","Nov","Dec"];
var scope = "*", notes = false, cur = 0;
function esc(s) { return String(s).replace(/[&<>"]/g, function (c) { return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]; }); }
function day(n) { if (n === null) return "—"; var d = new Date(D0 + n * 864e5); return d.getUTCDate() + " " + MON[d.getUTCMonth()] + " " + d.getUTCFullYear(); }
/* Scope: every block is rendered per project already; this only picks one. */
function setScope(s) {
  scope = s;
  document.querySelectorAll("[data-sc]").forEach(function (el) { el.hidden = el.getAttribute("data-sc") !== s; });
  document.querySelectorAll("#projects tr[data-p]").forEach(function (tr) {
    var on = tr.getAttribute("data-p") === s;
    tr.classList.toggle("sel", on);
    tr.querySelector(".plink").setAttribute("aria-pressed", on);
  });
  var all = $("allp"), chip = $("scoped");
  if (all) { all.classList.toggle("on", s === "*"); all.setAttribute("aria-pressed", s === "*"); chip.hidden = s === "*"; $("scoped-name").textContent = s; }
  search();
}
function search() {
  var q = $("q").value.trim().toLowerCase(), f = $("sf").value, terms = q ? q.split(/\s+/) : [];
  var pool = T.filter(function (t) { return scope === "*" || P[t[2]] === scope; });
  if (!terms.length && !f) { $("hitcount").textContent = pool.length + " tasks in scope. Type to search."; $("hits").innerHTML = ""; return; }
  var hits = pool.filter(function (t) {
    if (f && t[3] !== f) return false;
    var s = ("#" + t[0] + " " + t[1] + " " + P[t[2]] + " " + t[3]).toLowerCase();
    return terms.every(function (m) { return /^#?\d+$/.test(m) ? String(t[0]) === m.replace("#", "") : s.indexOf(m) >= 0; });
  }).sort(function (a, b) { return b[0] - a[0]; });
  $("hitcount").textContent = hits.length + (hits.length === 1 ? " match" : " matches") + (hits.length > 40 ? ", showing the newest 40" : "") + ".";
  $("hits").innerHTML = hits.slice(0, 40).map(function (t) {
    return '<li><button type="button" class="hit" data-id="' + t[0] + '"><span class="tid">#' + t[0] + '</span><span class="ttl">' + esc(t[1]) + "</span>" +
      (scope === "*" ? '<span class="pj">' + esc(P[t[2]]) + "</span>" : "") + '<span class="st ' + t[3] + '">' + t[3] + "</span></button></li>";
  }).join("");
}
/* The overlay: one task's facts, its dependencies by title, its notes if embedded. */
var dlg = $("dd"), opener = null;
function dep(id) { var b = BY[id]; return '<li><button type="button" class="tid" data-id="' + id + '">#' + id + '</button><span class="t">' + esc(b ? b[1] : "") + "</span>" + (b ? '<span class="st ' + b[3] + '">' + b[3] + "</span>" : "") + "</li>"; }
function render(id) {
  var t = BY[id], ns = N[id] || [];
  cur = id;
  var rows = [["Project", esc(P[t[2]])], ["Priority", t[4] || "none"], ["Created", day(t[5])], ["Started", day(t[10])], ["Closed", day(t[6])],
    ["Due", day(t[7]) + (t[18] ? ' · <b class="od">overdue</b>' : "")], ["Estimate / tracked", t[8] + " / " + t[9]],
    ["Checks", t[15] ? t[16] + " of " + t[15] + " passed" : "none"], ["Reopened", t[11] === null ? "no" : day(t[11])]];
  var out = t[13] ? '<li><span class="t redact">a task outside this report</span></li>' : "";
  var s = '<div class="dhead"><h2 id="dd-title"><span class="mono dz">#' + id + "</span> " + esc(t[1]) + '</h2><span class="st ' + t[3] + '">' + t[3] +
    '</span><button type="button" class="x" id="dd-x" aria-label="Close">×</button></div><dl class="facts">' +
    rows.map(function (r) { return "<dt>" + r[0] + "</dt><dd>" + r[1] + "</dd>"; }).join("") + "</dl>";
  s += '<div class="dsec"><h3>Blocked by</h3>' + (t[12].length || out ? "<ul>" + t[12].map(dep).join("") + out + "</ul>" : '<p class="empty">No dependencies.</p>') + "</div>";
  s += '<div class="dsec"><h3>Blocks</h3>' + (t[14].length ? "<ul>" + t[14].map(dep).join("") + "</ul>" : '<p class="empty">Nothing waits on it.</p>') + "</div>";
  s += '<div class="dsec"><h3>Annotations ' + t[17] + "</h3>" + (!t[17] ? '<p class="empty">None.</p>' :
    notes ? "<ul>" + ns.map(function (n) { return '<li><span class="dz">' + n[0] + '</span><span class="t note">' + esc(n[1]) + "</span></li>"; }).join("") +
      (t[17] > ns.length ? '<li class="dz">' + (t[17] - ns.length) + " older: tasqx show " + id + "</li>" : "") + "</ul>" :
    '<p class="empty">' + (IX.notes ? "Hidden. Turn on “Show annotation bodies” to read them." : "Not in this file. Run tasqx show " + id + ", or regenerate with --with-notes.") + "</p>") + "</div>";
  $("dd-body").innerHTML = s;
}
function place(el) {
  var r = el.getBoundingClientRect(), vw = root.clientWidth, vh = window.innerHeight, dw = dlg.offsetWidth, dh = dlg.offsetHeight;
  var top = r.bottom + 6;
  if (top + dh > vh - 8) top = Math.max(8, r.top - dh - 6);
  if (top + dh > vh - 8) top = Math.max(8, vh - dh - 8);
  dlg.style.top = top + "px"; dlg.style.left = Math.max(16, Math.min(r.left, vw - dw - 16)) + "px";
}
function open(id, el) { if (!BY[id]) return; if (!dlg.open) opener = el; render(id); if (!dlg.open) dlg.showModal(); place(opener || el); $("dd-x").focus(); }
dlg.addEventListener("close", function () { if (opener && document.contains(opener)) opener.focus(); opener = null; });
dlg.addEventListener("click", function (e) { if (e.target === dlg) dlg.close(); });
document.addEventListener("click", function (e) {
  var el = e.target.closest("button,tr");
  if (!el) return;
  if (el.id === "dd-x") { dlg.close(); return; }
  if (el.hasAttribute("data-id")) { open(+el.getAttribute("data-id"), el); return; }
  if (el.hasAttribute("data-reset")) { setScope("*"); return; }
  var p = el.getAttribute("data-p");
  if (p !== null && el.closest("#projects")) {
    setScope(p === scope ? "*" : p);
    var b = document.querySelector('#projects .plink[data-p="' + CSS.escape(p) + '"]');
    if (b) b.focus();
  }
});
var nt = $("notes");
if (nt) nt.addEventListener("change", function () { notes = nt.checked; if (dlg.open) render(cur); });
$("q").addEventListener("input", search);
$("sf").addEventListener("change", search);
/* Light by default, dark by the OS; the button overrides either, kept per browser. */
var THEMES = ["auto", "light", "dark"], th = 0, KEY = "tasqx-report-theme";
function theme() { if (th) root.setAttribute("data-theme", THEMES[th]); else root.removeAttribute("data-theme"); $("theme").textContent = "Theme: " + THEMES[th]; }
try { th = Math.max(0, THEMES.indexOf(localStorage.getItem(KEY))); } catch (e) {}
theme();
$("theme").addEventListener("click", function () { th = (th + 1) % 3; try { localStorage.setItem(KEY, THEMES[th]); } catch (e) {} theme(); });
setScope("*");
})();"##;
