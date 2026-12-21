// The page works without the script: it adds copy buttons, tabs, the list of
// headings, the exact row in the sidebar and the search.
const one = (selector, root = document) => root.querySelector(selector);
const all = (selector, root = document) => [...root.querySelectorAll(selector)];
function make(tag, attributes, ...inside) {
  const el = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) el.setAttribute(name, value);
  el.append(...inside);
  return el;
}

// A page gets its copy buttons when it is first shown: all of them at once is
// most of what the script would do at the start.
function copyButtons(page) {
  for (const row of all('.cmdrow:not(:has(.copy))', page)) {
    row.append(make('button', { class: 'copy', type: 'button' }, 'Copy'));
  }
}
document.addEventListener('click', async (e) => {
  const button = e.target.closest('.copy');
  if (!button) return;
  try {
    await navigator.clipboard.writeText(one('.cmd', button.parentNode).textContent);
    button.textContent = 'Copied';
  } catch {
    button.textContent = 'Failed';
  }
  setTimeout(() => (button.textContent = 'Copy'), 1200);
});

// Each heading in a `.tabs` box, with what is under it, becomes a tab.
function tabFor(heading, box) {
  const panel = make('div', { role: 'tabpanel', id: heading.id + '-panel', 'aria-labelledby': heading.id,
    'data-title': heading.textContent });
  while (heading.nextElementSibling && !heading.nextElementSibling.matches('h3, [role=tabpanel]')) {
    panel.append(heading.nextElementSibling);
  }
  heading.remove();
  box.append(panel);
  return make('button', { type: 'button', role: 'tab', id: heading.id, 'aria-controls': panel.id }, heading.textContent);
}
function pick(tabs, chosen) {
  for (const tab of tabs) {
    tab.setAttribute('aria-selected', tab === chosen);
    tab.tabIndex = tab === chosen ? 0 : -1;
    document.getElementById(tab.getAttribute('aria-controls')).hidden = tab !== chosen;
  }
}
for (const box of all('.tabs')) {
  const tabs = all('h3', box).map((heading) => tabFor(heading, box));
  tabs.forEach((tab, i) => {
    tab.onclick = () => pick(tabs, tab);
    tab.onkeydown = (e) => {
      const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
      if (!step) return;
      e.preventDefault();
      const next = tabs[(i + step + tabs.length) % tabs.length];
      pick(tabs, next);
      next.focus();
    };
  });
  box.prepend(make('div', { role: 'tablist', 'aria-label': 'Ways to do this' }, ...tabs));
  pick(tabs, /Windows/.test(navigator.userAgent) ? tabs[1] : tabs[0]);
}
