// What the search finds: the document itself, read once, on the first search.

// A word a reader may try, and the words the guide uses for it.
const SAME = new Map(Object.entries({
  recurring: ['recurrence', 'repeat'], recurrence: ['repeat'], snooze: ['wait', 'defer'], defer: ['wait'],
  hide: ['wait'], delete: ['cancel', 'remove'], remove: ['cancel'], label: ['tag'], subtask: ['dep'],
  blocked: ['dep'], backup: ['export'], color: ['theme'], colour: ['theme'], timer: ['start'],
  gui: ['desktop app'], window: ['desktop app'], login: ['setup'],
}));

const joined = (texts) => texts.join(' ').replace(/\s+/g, ' ').replace(/ ([.,;:)])/g, '$1').trim();

// Every page, heading, tab and option as { title, where, id, kind, text }.
// `where` tells two results with one title apart: the page it is on, or for a
// page the part of the guide it is in. An option of `tasqx check add` is under
// that heading, and `tasqx check set` has one of the same name.
function entries(main) {
  return all('.page', main).flatMap(pageEntries);
}
function pageEntries(page) {
  const title = one('h1', page).textContent;
  const found = [{ title, where: page.dataset.in, id: page.id, kind: 'page', texts: [] }];
  let command = title;
  const start = (kind, id, name, where) => found.push({ title: name, where, id, kind, texts: [] });
  const read = (node) => {
    if (node.nodeType === Node.TEXT_NODE) found.at(-1).texts.push(node.data);
    if (node.nodeType !== Node.ELEMENT_NODE || node.matches('h1, nav, button, .slim, thead.vh')) return;
    if (node.matches('h2[id], h3[id]')) {
      const name = node.textContent;
      if (name.startsWith(title + ' ')) command = name;
      start('heading', node.id, name, title);
      return;
    }
    const { param } = node.dataset;
    const tab = node.matches('[role=tabpanel]') && node.getAttribute('aria-labelledby');
    if (param) start('option', node.id, param, command);
    if (tab) start('heading', tab, document.getElementById(tab).textContent, title);
    node.childNodes.forEach(read);
  };
  read(one('.text', page));
  return found.map(({ texts, ...entry }) => ({ ...entry, text: joined(texts) }));
}

const BONUS = { page: 8, heading: 4, option: 0 };

// How well one word fits an entry: 100 is its whole name, 0 is not there.
function score(entry, word) {
  const title = entry.title.toLowerCase();
  const names = title.split(/[^a-z0-9@+._-]+/).map((n) => n.replace(/^-+/, ''));
  if (title === word || title === 'tasqx ' + word || (names.length === 1 && names[0] === word)) return 100;
  if (names.includes(word)) return 75;
  if (names.some((n) => n.startsWith(word))) return 60;
  if (title.includes(word)) return 45;
  const at = entry.low.indexOf(word);
  if (at < 0) return 0;
  return /[a-z0-9]/.test(entry.low[at - 1] || ' ') ? 10 : 20;
}

// The better of the word itself and the words the guide uses for it.
function bestWord(entry, word) {
  return [word, ...(SAME.get(word) || [])]
    .map((w, i) => [score(entry, w) * (i ? 0.85 : 1), w])
    .reduce((a, b) => (b[0] > a[0] ? b : a));
}

// The entries that hold every word of `query`, best first, each with the words
// it was found by.
function rank(index, query) {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const found = [];
  index.forEach((entry, order) => {
    entry.low ??= entry.text.toLowerCase();
    const hits = words.map((w) => bestWord(entry, w));
    if (hits.some(([points]) => !points)) return;
    const mean = hits.reduce((sum, [points]) => sum + points, 0) / hits.length;
    const whole = `${entry.title.toLowerCase()} ${entry.low}`.includes(words.join(' '));
    const points = mean + BONUS[entry.kind] + (words.length > 1 && whole ? 30 : 0);
    found.push({ entry, order, points, words: hits.map(([, w]) => w) });
  });
  return found.sort((a, b) => b.points - a.points || a.order - b.order);
}
