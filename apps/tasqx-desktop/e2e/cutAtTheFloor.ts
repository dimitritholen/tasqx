/**
 * Where the rail and the key strip cut something they show, by its text, and
 * how far the rail scrolls. Run in the page: by Playwright in the browser
 * build, and through WebDriver in the real window.
 */
export function cutAtTheFloor(): { cut: (string | null)[]; scrolls: number } {
  const box = (selector: string) => document.querySelector(selector)!.getBoundingClientRect();
  const [nav, strip, status] = [box('.sidebar-nav'), box('.keystrip'), box('.keystrip-status')];
  const all = (selector: string) => [...document.querySelectorAll(selector)].map((el) => ({ name: el.textContent, at: el.getBoundingClientRect() }));
  const links = all('.sidebar-nav a.nav-item').filter(({ at }) => at.height > 0 && (at.top < nav.top || at.bottom > nav.bottom));
  const keys = all('.keystrip-key').filter(({ at }) => at.top < strip.bottom && (at.right > status.left || at.bottom > strip.bottom + 1));
  const rail = document.querySelector('.sidebar-nav')!;
  return { cut: [...links, ...keys].map(({ name }) => name), scrolls: rail.scrollHeight - rail.clientHeight };
}
