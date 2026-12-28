import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

import { Unconnected } from '../test/harness';
import { AppShell } from './AppShell';
import { shellCommands } from './CommandPalette';
import { DEFAULT_LAYOUT, LAYOUT_KEY, reloadLayout } from './layout';
import { useEscapeFallback } from './pane';
import { navigate } from './router';

const commands = shellCommands({
  navigate,
  toggleTheme: vi.fn(),
  toggleSidebar: vi.fn(),
  toggleInspector: vi.fn(),
  reconnect: vi.fn(),
});

function renderShell(props: Partial<Parameters<typeof AppShell>[0]> = {}, body = <p>Tasks body</p>) {
  return render(
    <AppShell screen="tasks" commands={commands} inspector={<p>Inspector body</p>} {...props}>
      {body}
    </AppShell>,
    { wrapper: Unconnected },
  );
}

/** jsdom has no media queries; this fakes a window of the given width. */
function stubViewport(width: number) {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: width >= Number(/(\d+)px/.exec(query)![1]),
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
}

beforeEach(() => {
  localStorage.clear();
  reloadLayout();
  window.location.hash = '';
  Object.defineProperty(window, 'innerWidth', { value: 1400, writable: true, configurable: true });
  document.documentElement.dataset.theme = 'dark';
  stubViewport(1400);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

test('the sidebar lists every screen in its group and marks the current one', () => {
  renderShell();
  const nav = screen.getByRole('navigation', { name: 'Screens' });
  for (const group of ['Work', 'Knowledge', 'Insight']) expect(within(nav).getByText(group)).toBeInTheDocument();
  for (const label of ['Dashboard', 'Tasks', 'Projects', 'Memory', 'Notes', 'Graph', 'Charts', 'Reports', 'Settings']) {
    expect(within(nav).getByRole('link', { name: label })).toBeInTheDocument();
  }
  expect(within(nav).getByRole('link', { name: 'Tasks' })).toHaveAttribute('aria-current', 'page');
  expect(within(nav).getByRole('link', { name: 'Memory' })).not.toHaveAttribute('aria-current');
});

test('a count is part of the link name, with what it counts, and only where one is given', () => {
  renderShell({
    counts: { tasks: { count: 42, noun: 'open' }, dashboard: { count: 2, noun: 'overdue', warn: true } },
    savedViews: [{ id: 'blocked', label: 'Blocked', href: '#/tasks?filter=blocked', count: 3, current: false }],
  });
  const nav = screen.getByRole('navigation', { name: 'Screens' });
  expect(within(nav).getByRole('link', { name: 'Tasks, 42 open' })).toBeInTheDocument();
  expect(within(nav).getByRole('link', { name: 'Dashboard, 2 overdue' })).toBeInTheDocument();
  expect(within(nav).getByRole('link', { name: 'Memory' })).toBeInTheDocument();
  expect(within(nav).getByRole('link', { name: 'Saved view Blocked, 3 tasks' })).toHaveAttribute('href', '#/tasks?filter=blocked');
});

test.each(['dark', 'light'])('the shell renders under data-theme=%s with the title in the top bar', (theme) => {
  document.documentElement.dataset.theme = theme;
  renderShell();
  expect(screen.getByRole('heading', { level: 1, name: 'Tasks' })).toBeInTheDocument();
  expect(screen.getByRole('main')).toHaveTextContent('Tasks body');
});

test('the collapse button is icon-only, named, folds the sidebar to a rail and persists it', async () => {
  const user = userEvent.setup();
  const { container } = renderShell();
  const collapse = screen.getByRole('button', { name: 'Collapse sidebar' });
  expect(collapse).toHaveAttribute('title', 'Collapse sidebar');

  await user.click(collapse);
  expect(container.querySelector('.app-shell')).toHaveAttribute('data-rail', 'true');
  // On the rail every link keeps its name and gains it as a tooltip.
  expect(screen.getByRole('link', { name: 'Notes' })).toHaveAttribute('title', 'Notes');
  expect(screen.getByRole('button', { name: 'Expand sidebar' })).toBeInTheDocument();
  expect(JSON.parse(localStorage.getItem(LAYOUT_KEY)!).sidebarCollapsed).toBe(true);
});

test('the slots render: running card, connection line, summary and banner', () => {
  renderShell({
    running: <span>Running card</span>,
    connection: <span>Live</span>,
    summary: <span>42 tasks</span>,
    banner: <p>Offline notice</p>,
  });
  expect(screen.getByText('Running card')).toBeInTheDocument();
  expect(screen.getByText('Live')).toBeInTheDocument();
  expect(screen.getByText('42 tasks')).toBeInTheDocument();
  expect(within(screen.getByRole('main')).getByText('Offline notice')).toBeInTheDocument();
});

test('the detail pane starts closed and does not take a third of the window (D307)', () => {
  renderShell();
  expect(screen.queryByRole('complementary', { name: 'Inspector' })).not.toBeInTheDocument();
  expect(DEFAULT_LAYOUT.inspectorOpen).toBe(false);
});

test('the pane toggle opens it, Close pane shuts it and focus goes back to the opener', async () => {
  const user = userEvent.setup();
  renderShell();
  const toggle = screen.getByRole('button', { name: 'Show inspector' });
  await user.click(toggle);
  const pane = screen.getByRole('complementary', { name: 'Inspector' });
  expect(pane).toHaveTextContent('Inspector body');

  await user.click(within(pane).getByRole('button', { name: 'Close pane' }));
  expect(screen.queryByRole('complementary', { name: 'Inspector' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Show inspector' })).toHaveFocus();
});

test('i toggles the pane, and a screen with nothing to show keeps it shut', () => {
  const { rerender } = renderShell();
  fireEvent.keyDown(document.body, { key: 'i' });
  expect(screen.getByRole('complementary', { name: 'Inspector' })).toBeInTheDocument();

  rerender(
    <AppShell screen="tasks" commands={commands} inspector={<p>Inspector body</p>} paneSubject={false}>
      <p>Tasks body</p>
    </AppShell>,
  );
  expect(screen.queryByRole('complementary', { name: 'Inspector' })).not.toBeInTheDocument();
});

test('a paneKey opens the pane: the screens whose pane is their only reader', () => {
  const { rerender } = renderShell({ screen: 'memory', paneKey: null });
  expect(screen.queryByRole('complementary', { name: 'Inspector' })).not.toBeInTheDocument();
  rerender(
    <AppShell screen="memory" commands={commands} inspector={<p>Inspector body</p>} paneKey="mem-1">
      <p>Memory body</p>
    </AppShell>,
  );
  expect(screen.getByRole('complementary', { name: 'Inspector' })).toBeInTheDocument();
});

test('the resize handle is a keyboard-operable separator that resizes with the arrows, Home and End', () => {
  renderShell();
  fireEvent.keyDown(document.body, { key: 'i' });
  const separator = screen.getByRole('separator', { name: 'Resize inspector' });
  expect(separator).toHaveAttribute('aria-orientation', 'vertical');
  expect(separator).toHaveAttribute('aria-valuemin', '280');
  expect(separator).toHaveAttribute('aria-valuemax', String(1400 - 220 - 480));
  expect(separator).toHaveAttribute('aria-valuenow', String(DEFAULT_LAYOUT.inspectorWidth));
  expect(separator).toHaveAttribute('tabindex', '0');

  fireEvent.keyDown(separator, { key: 'ArrowLeft' });
  expect(separator).toHaveAttribute('aria-valuenow', '400');
  fireEvent.keyDown(separator, { key: 'ArrowRight' });
  fireEvent.keyDown(separator, { key: 'ArrowRight' });
  expect(separator).toHaveAttribute('aria-valuenow', '368');
  fireEvent.keyDown(separator, { key: 'Home' });
  expect(separator).toHaveAttribute('aria-valuenow', '280');
  fireEvent.keyDown(separator, { key: 'End' });
  expect(separator).toHaveAttribute('aria-valuenow', String(1400 - 220 - 480));
});

test('dragging the separator sets the pane width', () => {
  renderShell();
  fireEvent.keyDown(document.body, { key: 'i' });
  const separator = screen.getByRole('separator', { name: 'Resize inspector' });
  fireEvent.pointerDown(separator, { pointerId: 1, clientX: 1040 });
  fireEvent.pointerMove(separator, { pointerId: 1, clientX: 1000 });
  fireEvent.pointerUp(separator, { pointerId: 1, clientX: 1000 });
  expect(separator).toHaveAttribute('aria-valuenow', '400');

  fireEvent.pointerMove(separator, { pointerId: 1, clientX: 900 });
  expect(separator).toHaveAttribute('aria-valuenow', '400');
});

test('the Search button opens the palette, Escape closes it and focus returns to the button', async () => {
  const user = userEvent.setup();
  renderShell();
  const search = screen.getByRole('button', { name: 'Search' });
  expect(search).toHaveAttribute('aria-keyshortcuts', 'Control+K Meta+K');
  await user.click(search);
  expect(screen.getByRole('dialog', { name: 'Command palette' })).toBeInTheDocument();
  expect(screen.getByTestId('key-strip')).toHaveTextContent('SEARCH');

  await user.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(search).toHaveFocus();
});

test('mod+k opens the palette from anywhere', async () => {
  const user = userEvent.setup();
  renderShell();
  await user.keyboard('{Control>}k{/Control}');
  expect(screen.getByRole('dialog', { name: 'Command palette' })).toBeInTheDocument();
});

test('Esc is innermost first: the palette, then the text field, then the pane, then the screen', async () => {
  const user = userEvent.setup();
  const fallback = vi.fn(() => true);
  function Screen() {
    useEscapeFallback(fallback);
    return <input aria-label="Filter" />;
  }
  renderShell({}, <Screen />);
  fireEvent.keyDown(document.body, { key: 'i' });
  const filter = screen.getByRole('textbox', { name: 'Filter' });
  await user.click(filter);
  await user.keyboard('{Control>}k{/Control}');

  await user.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(screen.getByRole('complementary', { name: 'Inspector' })).toBeInTheDocument();

  filter.focus();
  await user.keyboard('{Escape}');
  expect(filter).not.toHaveFocus();
  expect(screen.getByRole('complementary', { name: 'Inspector' })).toBeInTheDocument();
  expect(fallback).not.toHaveBeenCalled();

  await user.keyboard('{Escape}');
  expect(screen.queryByRole('complementary', { name: 'Inspector' })).not.toBeInTheDocument();
  expect(fallback).not.toHaveBeenCalled();

  await user.keyboard('{Escape}');
  expect(fallback).toHaveBeenCalledTimes(1);
});

test('? opens the keys sheet for the screen and Escape closes it', async () => {
  const user = userEvent.setup();
  renderShell({ keys: [{ keys: 'j k', label: 'move' }] });
  await user.keyboard('?');
  const sheet = screen.getByRole('dialog', { name: 'Keys · Tasks' });
  expect(sheet).toHaveTextContent('move');
  await user.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test('read-only drops the write keys from the strip and says so', () => {
  renderShell({
    readOnly: true,
    keys: [
      { keys: 'j k', label: 'move' },
      { keys: 'n', label: 'new', write: true },
    ],
  });
  const strip = screen.getByTestId('key-strip');
  expect(strip).toHaveTextContent('READ-ONLY');
  expect(strip).toHaveTextContent('move');
  expect(strip).not.toHaveTextContent('new');
});

test('the skip link moves focus to the content', async () => {
  const user = userEvent.setup();
  renderShell();
  await user.tab();
  const skip = screen.getByRole('link', { name: 'Skip to content' });
  expect(skip).toHaveFocus();
  await user.keyboard('{Enter}');
  expect(screen.getByRole('main')).toHaveFocus();
});

test('the g sequences navigate and r refreshes', () => {
  const onRefresh = vi.fn();
  renderShell({ onRefresh });

  fireEvent.keyDown(document.body, { key: 'g' });
  fireEvent.keyDown(document.body, { key: 'm' });
  expect(window.location.hash).toBe('#/memory');

  fireEvent.keyDown(document.body, { key: 'g' });
  fireEvent.keyDown(document.body, { key: 'p' });
  expect(window.location.hash).toBe('#/projects');

  fireEvent.keyDown(document.body, { key: 'g' });
  fireEvent.keyDown(document.body, { key: 'd' });
  expect(window.location.hash).toBe('#/dashboard');

  fireEvent.keyDown(document.body, { key: 'r' });
  expect(onRefresh).toHaveBeenCalledTimes(1);
});

test('between 760 and 1180px an open pane folds the sidebar to a rail; the list keeps its width', () => {
  stubViewport(1000);
  const { container } = renderShell();
  expect(container.querySelector('.app-shell')).not.toHaveAttribute('data-rail');
  fireEvent.keyDown(document.body, { key: 'i' });
  expect(container.querySelector('.app-shell')).toHaveAttribute('data-rail', 'true');
  expect(screen.getByRole('complementary', { name: 'Inspector' })).not.toHaveAttribute('data-overlay');
  expect(screen.queryByRole('separator')).not.toBeInTheDocument();
});

test('under 760px the sidebar is always a rail and the pane overlays the list', () => {
  stubViewport(700);
  const { container } = renderShell();
  expect(container.querySelector('.app-shell')).toHaveAttribute('data-rail', 'true');
  expect(screen.getByRole('navigation', { name: 'Screens' })).toBeInTheDocument();
  expect(screen.getByRole('main')).toBeInTheDocument();
  fireEvent.keyDown(document.body, { key: 'i' });
  expect(screen.getByRole('complementary', { name: 'Inspector' })).toHaveAttribute('data-overlay', 'true');
});
