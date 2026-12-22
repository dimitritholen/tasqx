import { act, screen, within } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';

/** A test's Tauri window: what the app hooks on its close, and pressing that close. Its file mocks both modules. */

type Handler = (event: { preventDefault: () => void }) => unknown;

export function nativeWindow() {
  let handler: Handler | null = null;
  const destroy = vi.fn(() => Promise.resolve());
  const unlisten = vi.fn(() => void (handler = null));
  vi.mocked(getCurrentWindow).mockReturnValue({
    onCloseRequested: (next: Handler) => {
      handler = next;
      return Promise.resolve(unlisten);
    },
    destroy,
  } as unknown as ReturnType<typeof getCurrentWindow>);
  vi.mocked(invoke).mockResolvedValue(undefined);
  Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {}, configurable: true });
  return {
    destroy,
    unlisten,
    /** The × of the window; answers whether it closes now. */
    close: async (): Promise<boolean> => {
      let prevented = false;
      await act(async () => void (await handler?.({ preventDefault: () => (prevented = true) })));
      return handler === null || !prevented;
    },
    /** How often the host heard that the question is on screen. */
    heard: () => vi.mocked(invoke).mock.calls.filter(([command]) => command === 'close_asked').length,
  };
}

export function noNativeWindow(): void {
  Reflect.deleteProperty(window, '__TAURI_INTERNALS__');
}

export const question = () => screen.queryByRole('alertdialog', { name: 'Close the window?' });

/** The items of one of its lists as they read, without the whole path that a store's short name has behind it. */
export const listed = (name: string) =>
  within(within(question()!).getByRole('list', { name }))
    .getAllByRole('listitem')
    .map((item) => {
      const shown = item.cloneNode(true) as HTMLElement;
      for (const path of shown.querySelectorAll('[role="tooltip"]')) path.remove();
      return shown.textContent;
    });

/** What the browser is told when the tab goes: true when it has to ask. */
export function leavingAsks(): boolean {
  const event = new Event('beforeunload', { cancelable: true });
  window.dispatchEvent(event);
  return event.defaultPrevented;
}
