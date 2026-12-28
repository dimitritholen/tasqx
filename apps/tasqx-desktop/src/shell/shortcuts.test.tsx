import { fireEvent, render, renderHook } from '@testing-library/react';

import { useShortcuts } from './shortcuts';
import type { Binding } from './shortcuts';

test('runs a single-key binding', () => {
  const run = vi.fn();
  renderHook(() => useShortcuts([{ keys: 'j', run }]));
  fireEvent.keyDown(document.body, { key: 'j' });
  expect(run).toHaveBeenCalledTimes(1);
});

describe('a key that opened a field and is still held down', () => {
  function opened() {
    const field = document.createElement('textarea');
    document.body.append(field);
    onTestFinished(() => field.remove());
    renderHook(() => useShortcuts([{ keys: 'x', run: () => field.focus() }]));
    fireEvent.keyDown(document.body, { key: 'x' });
    expect(field).toHaveFocus();
    return field;
  }
  // `fireEvent` answers false for an event that was prevented: nothing is typed then.
  const typed = (field: Element, key: string, repeat = false) => fireEvent.keyDown(field, { key, repeat });

  test('is not typed in it', () => {
    const field = opened();
    expect(typed(field, 'x', true)).toBe(false);
    expect(typed(field, 'x', true)).toBe(false);
  });

  test('is typed again once it was let go of', () => {
    const field = opened();
    fireEvent.keyUp(field, { key: 'x' });
    expect(typed(field, 'x')).toBe(true);
    expect(typed(field, 'x', true)).toBe(true);
  });

  test('is typed again after another key, whose own repeats are typed too', () => {
    const field = opened();
    expect(typed(field, 'a')).toBe(true);
    expect(typed(field, 'a', true)).toBe(true);
    expect(typed(field, 'x')).toBe(true);
    expect(typed(field, 'x', true)).toBe(true);
  });
});

test('a letter on a button of a form is not a command, a global key still is', () => {
  const letter = vi.fn();
  const escape = vi.fn();
  renderHook(() => useShortcuts([{ keys: 'g d', run: letter }, { keys: 'n', run: letter }, { keys: 'Escape', run: escape, global: true }]));
  const { getByRole } = render(
    <form>
      <button type="button">Cancel</button>
    </form>,
  );
  for (const key of ['n', 'g', 'd', 'Escape']) fireEvent.keyDown(getByRole('button'), { key });
  expect(letter).not.toHaveBeenCalled();
  expect(escape).toHaveBeenCalledTimes(1);
});

test('runs a modifier chord with Ctrl off macOS', () => {
  const run = vi.fn();
  renderHook(() => useShortcuts([{ keys: 'mod+k', run, global: true }]));
  fireEvent.keyDown(document.body, { key: 'k' });
  expect(run).not.toHaveBeenCalled();
  fireEvent.keyDown(document.body, { key: 'k', ctrlKey: true });
  expect(run).toHaveBeenCalledTimes(1);
});

test('runs a two-key sequence inside the 500 ms window', () => {
  const run = vi.fn();
  renderHook(() => useShortcuts([{ keys: 'g d', run }]));
  vi.useFakeTimers();
  try {
    fireEvent.keyDown(document.body, { key: 'g' });
    vi.advanceTimersByTime(400);
    fireEvent.keyDown(document.body, { key: 'd' });
    expect(run).toHaveBeenCalledTimes(1);
  } finally {
    vi.useRealTimers();
  }
});

test('forgets the first key of a sequence after 500 ms', () => {
  const run = vi.fn();
  renderHook(() => useShortcuts([{ keys: 'g d', run }]));
  vi.useFakeTimers();
  try {
    fireEvent.keyDown(document.body, { key: 'g' });
    vi.advanceTimersByTime(600);
    fireEvent.keyDown(document.body, { key: 'd' });
    expect(run).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

test('ignores bindings while typing unless they are global', () => {
  const row = vi.fn();
  const close = vi.fn();
  const bindings: Binding[] = [
    { keys: 'j', run: row },
    { keys: 'g d', run: row },
    { keys: 'Escape', run: close, global: true },
  ];
  renderHook(() => useShortcuts(bindings));
  const { getByRole } = render(<input aria-label="Filter" />);
  const input = getByRole('textbox');

  fireEvent.keyDown(input, { key: 'j' });
  fireEvent.keyDown(input, { key: 'g' });
  fireEvent.keyDown(input, { key: 'd' });
  expect(row).not.toHaveBeenCalled();

  fireEvent.keyDown(input, { key: 'Escape' });
  expect(close).toHaveBeenCalledTimes(1);
});

test('ignores bindings inside a contenteditable', () => {
  const run = vi.fn();
  renderHook(() => useShortcuts([{ keys: 'r', run }]));
  const { container } = render(<div contentEditable suppressContentEditableWarning />);
  fireEvent.keyDown(container.firstElementChild!, { key: 'r' });
  expect(run).not.toHaveBeenCalled();
});

test('listens on the document once, however many hooks are mounted', () => {
  const add = vi.spyOn(document, 'addEventListener');
  const remove = vi.spyOn(document, 'removeEventListener');
  try {
    const first = renderHook(() => useShortcuts([{ keys: 'j', run: vi.fn() }]));
    const listening = add.mock.calls.length;
    const second = renderHook(() => useShortcuts([{ keys: 'k', run: vi.fn() }]));
    expect(add.mock.calls).toHaveLength(listening);

    first.unmount();
    expect(remove.mock.calls).toHaveLength(0);
    second.unmount();
    expect(remove.mock.calls).toEqual(add.mock.calls);
  } finally {
    add.mockRestore();
    remove.mockRestore();
  }
});

test('a chord in progress wins over a one-key command on its second key, whoever registered first (D307)', () => {
  // The Tasks screen binds d (done) and registers before the shell's g d.
  const done = vi.fn();
  const dashboard = vi.fn();
  renderHook(() => useShortcuts([{ keys: 'd', run: done }]));
  renderHook(() => useShortcuts([{ keys: 'g d', run: dashboard }]));

  fireEvent.keyDown(document.body, { key: 'g' });
  fireEvent.keyDown(document.body, { key: 'd' });
  expect(dashboard).toHaveBeenCalledTimes(1);
  expect(done).not.toHaveBeenCalled();

  fireEvent.keyDown(document.body, { key: 'd' });
  expect(done).toHaveBeenCalledTimes(1);
});

test('bindings are case-sensitive, so case folding cannot merge two commands (D307)', () => {
  const run = vi.fn();
  const palette = vi.fn();
  renderHook(() => useShortcuts([{ keys: 'j', run }, { keys: 'mod+k', run: palette, global: true }]));
  fireEvent.keyDown(document.body, { key: 'J' });
  expect(run).not.toHaveBeenCalled();
  fireEvent.keyDown(document.body, { key: 'j' });
  expect(run).toHaveBeenCalledTimes(1);
  // A modifier chord still folds: Ctrl+Shift+K or Caps Lock is still mod+k.
  fireEvent.keyDown(document.body, { key: 'K', ctrlKey: true });
  expect(palette).toHaveBeenCalledTimes(1);
});

for (const platform of ['MacIntel', 'Win32'] as const) {
  test(`on ${platform} a bare letter never fires with Ctrl, ⌘ or Alt held, and the chord still does (D307)`, () => {
    // Codex review round 2, finding 1: on macOS Ctrl+D sent task.done,
    // because only ⌘ counted as a modifier there.
    const spy = vi.spyOn(navigator, 'platform', 'get').mockReturnValue(platform);
    const letter = vi.fn();
    const chord = vi.fn();
    const { unmount } = renderHook(() =>
      useShortcuts([
        { keys: 'd', run: letter },
        { keys: 'mod+k', run: chord, global: true },
      ]),
    );
    for (const held of [{ ctrlKey: true }, { metaKey: true }, { altKey: true }]) {
      fireEvent.keyDown(document.body, { key: 'd', ...held });
    }
    expect(letter).not.toHaveBeenCalled();
    fireEvent.keyDown(document.body, { key: 'd', shiftKey: false });
    expect(letter).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(document.body, { key: 'k', ...(platform === 'MacIntel' ? { metaKey: true } : { ctrlKey: true }) });
    expect(chord).toHaveBeenCalledTimes(1);
    unmount();
    spy.mockRestore();
  });
}

test('a sequence never starts or finishes with a modifier held (D307)', () => {
  const run = vi.fn();
  renderHook(() => useShortcuts([{ keys: 'g d', run }]));
  fireEvent.keyDown(document.body, { key: 'g', altKey: true });
  fireEvent.keyDown(document.body, { key: 'd' });
  fireEvent.keyDown(document.body, { key: 'g' });
  fireEvent.keyDown(document.body, { key: 'd', ctrlKey: true });
  expect(run).not.toHaveBeenCalled();
});
