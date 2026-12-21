const nav = one('#nav');
const menuBox = one('.menu');
const narrow = matchMedia('(max-width: 60rem)');
const home = one('#overview');
const siteTitle = document.title;
let page = home;

// The menu, on a screen too narrow for the sidebar. It opens and closes by
// itself; with the script it covers the page, which then has to stand still.
function menu(open) {
  menuBox.open = open;
}
menuBox.ontoggle = () => {
  document.body.classList.toggle('open-menu', menuBox.open);
  one('main').inert = menuBox.open;
  if (menuBox.open) all('#nav > details').forEach((d) => (d.open = !!one('[aria-current]', d)));
};
narrow.onchange = () => {
  menu(false);
  if (!narrow.matches) all('#nav > details').forEach((d) => (d.open = true));
};
one('.skip').onclick = (e) => {
  e.preventDefault();
  one('main').focus();
  page.scrollIntoView();
};

// "On this page": the page's own headings, made when it is first shown.
function contents() {
  const heads = all('h2[id]', page);
  if (page === home || heads.length < 2 || one('.toc', page)) return;
  const links = heads.map((h) => make('a', { href: '#' + h.id }, h.textContent));
  const list = make('div', {}, make('b', {}, 'On this page'), ...links);
  one('.cols', page).append(make('nav', { class: 'toc', 'aria-label': 'On this page' }, list));
}
function spy() {
  const links = all('.toc a', page);
  if (!links.length) return;
  const passed = all('h2[id]', page).filter((h) => h.getBoundingClientRect().top < 140);
  const id = passed.length ? '#' + passed.at(-1).id : '';
  for (const a of links) a.classList.toggle('on', a.getAttribute('href') === id);
}

// A block that scrolls has to be reachable from the keyboard.
function reach() {
  for (const block of all('.term pre, .arch', page)) {
    const scrolls = block.scrollWidth > block.clientWidth || block.scrollHeight > block.clientHeight + 1;
    if (scrolls) block.tabIndex = 0;
    else block.removeAttribute('tabindex');
  }
}

// Mark the row of the page on screen, and bring it into view.
function mark() {
  for (const a of all('[aria-current]', nav)) a.removeAttribute('aria-current');
  for (const sub of all('.sub.open', nav)) sub.classList.remove('open');
  const row = one(`.navrow[href="#${CSS.escape(page.id)}"]`, nav);
  if (!row) return;
  row.setAttribute('aria-current', 'page');
  for (let el = row; el !== nav; el = el.parentElement) if (el.matches('.sub')) el.classList.add('open');
  if (row.nextElementSibling?.matches('.sub')) row.nextElementSibling.classList.add('open');
  if (narrow.matches) return;
  const y = row.getBoundingClientRect().top - nav.getBoundingClientRect().top;
  if (y < 40 || y > nav.clientHeight - 80) nav.scrollTop += y - nav.clientHeight / 2;
}

function show() {
  const target = document.getElementById(decodeURIComponent(location.hash.slice(1)));
  page = target?.closest('.page') || home;
  if (target?.getAttribute('role') === 'tab') target.click();
  menu(false);
  // What changes the page comes before what measures it: one layout, not three.
  copyButtons(page);
  contents();
  mark();
  spy();
  reach();
  document.title = page === home ? siteTitle : `${one('h1', page).textContent} - tasqx`;
}
addEventListener('hashchange', show);
// The browser sets `:target` once the document is read, after this script ran.
addEventListener('load', show);
addEventListener('scroll', spy, { passive: true });
addEventListener('resize', reach);
