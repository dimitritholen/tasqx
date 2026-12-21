// The search window over what search.js finds.
const dialog = one('#s');
const input = one('#q');
const list = one('#r');
const SHOWN = 40;
let index;
let results = [];
let at = 0;

const safe = (s) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
function marked(text, words) {
  const low = text.toLowerCase();
  const [hit] = words.map((w) => [low.indexOf(w), w.length]).filter(([i]) => i >= 0).sort((a, b) => a[0] - b[0]);
  if (!hit) return safe(text);
  const [from, to] = [hit[0], hit[0] + hit[1]];
  return `${safe(text.slice(0, from))}<mark>${safe(text.slice(from, to))}</mark>${safe(text.slice(to))}`;
}
// The piece of the text around the word, starting at a word of its own.
function piece({ entry, words }) {
  const hits = words.map((w) => entry.low.indexOf(w)).filter((i) => i >= 0);
  let from = hits.length ? Math.max(0, Math.min(...hits) - 36) : 0;
  if (from) from = entry.text.indexOf(' ', from) + 1;
  return (from ? '\u2026 ' : '') + marked(entry.text.slice(from, from + 150), words);
}
const item = (r, i) => `<li role="option" id="o${i}" aria-selected="${i === 0}"><b>${marked(r.entry.title, r.words)}</b>`
  + `<small>${safe(r.entry.where)}</small><p>${piece(r)}</p></li>`;
const nothing = (asked) => `<li class="none"><b>Nothing found for "${safe(asked)}"</b>`
  + '<p>Try the name of a command, or open Commands for the whole list.</p></li>';

function draw() {
  index ??= entries(one('main'));
  const asked = input.value.trim();
  const found = rank(index, asked);
  results = found.slice(0, SHOWN);
  at = 0;
  list.innerHTML = asked && !found.length ? nothing(asked) : results.map(item).join('');
  list.scrollTop = 0;
  const total = `${found.length} ${found.length === 1 ? 'result' : 'results'}`;
  one('#c').textContent = !asked ? '' : found.length > SHOWN ? `${SHOWN} of ${total}` : total;
  input.setAttribute('aria-activedescendant', results.length ? 'o0' : '');
}
function move(step) {
  if (!results.length) return;
  at = (at + step + results.length) % results.length;
  all('li', list).forEach((li, i) => li.setAttribute('aria-selected', i === at));
  list.children[at].scrollIntoView({ block: 'nearest' });
  input.setAttribute('aria-activedescendant', 'o' + at);
}
function go(i) {
  if (!results[i]) return;
  dialog.close();
  location.hash = results[i].entry.id;
}
function openSearch() {
  menu(false);
  dialog.showModal();
  input.select();
  draw();
}

input.oninput = draw;
input.onkeydown = (e) => {
  const act = { ArrowDown: () => move(1), ArrowUp: () => move(-1), Enter: () => go(at) }[e.key];
  if (!act) return;
  e.preventDefault();
  act();
};
list.onclick = (e) => {
  const li = e.target.closest('li[id]');
  if (li) go(+li.id.slice(1));
};
dialog.onclick = (e) => e.target === dialog && dialog.close();
one('.find').onclick = openSearch;
addEventListener('keydown', (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
    e.preventDefault();
    if (dialog.open) dialog.close();
    else openSearch();
  } else if (e.key === 'Escape' && menuBox.open) {
    menu(false);
    one('summary', menuBox).focus();
  }
});

one('.find').hidden = false;
