// The start page's first commands, typed one after the other when Home is the
// first page shown. The stylesheet hides them before the first paint whenever a
// script runs and motion is welcome, so nothing painted ever disappears; this
// settles the session as played or `done`, and plays only steps still hidden.
// Hiding is by opacity alone, so nothing moves. While it plays the list is inert,
// out of reach and out of the accessibility tree, and a plain-text copy a screen
// reader reads holds every step at once, with nothing in it to focus.
const session = one('#overview .session');
if (session) {
  const list = one(':scope > ol', session);
  const steps = all(':scope > li', list);
  const plain = (step) =>
    [`$ ${one('.ln', step).textContent}`, one('.out .wide', step).textContent, one(':scope > p', step).textContent];
  const told = make('ol', { class: 'vh' }, ...steps.map((step) => make('li', {}, plain(step).join('\n'))));
  const button = make('button', { type: 'button', class: 'replay' }, 'Replay');
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  let timers = [];
  const later = (ms, then) => timers.push(setTimeout(then, ms));
  const finish = () => {
    timers.forEach(clearTimeout);
    timers = [];
    session.classList.remove('play');
    session.classList.add('done');
    list.inert = false;
    told.hidden = true;
    for (const step of steps) step.classList.remove('on', 'said');
    button.textContent = 'Replay';
  };
  const play = () => {
    finish();
    if (still.matches) return;
    session.classList.replace('done', 'play');
    list.inert = true;
    told.hidden = false;
    button.textContent = 'Skip';
    let at = 300;
    for (const step of steps) {
      const line = one('.ln', step);
      const chars = line.textContent.length + 2;
      line.style.setProperty('--n', chars);
      line.style.setProperty('--t', chars * 38 + 'ms');
      later(at, () => step.classList.add('on'));
      at += chars * 38 + 250;
      later(at, () => step.classList.add('said'));
      at += 1500;
    }
    later(at, finish);
  };
  button.onclick = () => (session.classList.contains('play') ? finish() : play());
  still.addEventListener('change', finish);
  addEventListener('hashchange', finish);
  one('h2', session).after(button);
  session.after(told);
  // Shown already (the stylesheet's fallback, or no wish for motion): leave it.
  const hidden = getComputedStyle(steps[0]).opacity === '0';
  if (hidden && (!location.hash || location.hash === '#overview')) play();
  else finish();
}
