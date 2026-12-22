// The start page's first commands, typed one after the other the first time the
// page is opened. Every line is in the page from the start: playing only hides
// what is still to come, by opacity, so nothing moves. Without the script, or for
// a reader who asked for less motion, the session is simply all there.
const session = one('#overview .session');
if (session) {
  const steps = all(':scope > ol > li', session);
  const button = make('button', { type: 'button', class: 'replay' }, 'Replay');
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  let timers = [];
  const later = (ms, then) => timers.push(setTimeout(then, ms));
  const finish = () => {
    timers.forEach(clearTimeout);
    timers = [];
    session.classList.remove('play');
    for (const step of steps) step.classList.remove('on', 'said');
    button.textContent = 'Replay';
  };
  const play = () => {
    finish();
    session.classList.add('play');
    button.textContent = 'Skip';
    let at = 300;
    for (const step of steps) {
      const line = one('.ln', step);
      const chars = line.textContent.length + 2;
      const typing = still.matches ? 0 : chars * 38;
      line.style.setProperty('--n', chars);
      line.style.setProperty('--t', typing + 'ms');
      later(at, () => step.classList.add('on'));
      at += typing + 250;
      later(at, () => step.classList.add('said'));
      at += still.matches ? 700 : 1500;
    }
    later(at, finish);
  };
  button.onclick = () => (session.classList.contains('play') ? finish() : play());
  one('h2', session).after(button);
  if (!still.matches && session.checkVisibility()) play();
}
