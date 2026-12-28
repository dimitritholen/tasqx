import { useEffect } from 'react';

import { isMac } from '../platform';

export type Binding = {
  /** `j`, `Escape`, `mod+k` (⌘ on macOS, Ctrl elsewhere) or a `g d` sequence. */
  keys: string;
  /** Fire even while the user is typing. Reserve it for Escape and mod+k. */
  global?: boolean;
  run: (event: KeyboardEvent) => void;
};

const SEQUENCE_WINDOW_MS = 500;

type Parsed = { mod: boolean; key: string; first?: string };

function parse(keys: string): Parsed {
  if (keys.includes(' ')) {
    const [first = '', second = ''] = keys.split(' ');
    return { mod: false, key: second, first };
  }
  const mod = keys.startsWith('mod+');
  return { mod, key: normalize(mod ? keys.slice(4) : keys, mod) };
}

/**
 * Bindings are case-sensitive (D307), so case folding cannot merge two
 * commands and Caps Lock cannot fire one. Only a modifier chord folds: with
 * Ctrl or ⌘ held, Shift or Caps Lock still means mod+k.
 */
function normalize(key: string, mod: boolean): string {
  return mod && key.length === 1 ? key.toLowerCase() : key;
}

export function isTyping(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  // closest() also catches a node inside an editable host, and works where
  // isContentEditable is not implemented (jsdom).
  if (target.closest('[contenteditable]:not([contenteditable="false"])')) return true;
  return ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName);
}

/** A form's buttons are the form's too: a letter pressed on one is meant for its fields, not for the list behind it (D307). */
function isInForm(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest('form') !== null;
}

// One listener for the whole document; every mounted hook registers its array.
const registered = new Set<{ bindings: Binding[] }>();
let pending: { key: string; at: number } | null = null;

/** The one-key command that is still held down, for all we know. */
let down: string | null = null;

/** The key that opened a field repeats into it while it is held: that is the same press, and nothing to type. */
function holdBack(event: KeyboardEvent): void {
  if (!event.repeat || event.key !== down) down = null;
  else if (isTyping(event.target)) event.preventDefault();
}

function onKeyUp(event: KeyboardEvent): void {
  if (event.key === down) down = null;
}

function listen(): void {
  document.addEventListener('keydown', onKeyDown);
  // Before a form in between keeps its keys to itself.
  document.addEventListener('keydown', holdBack, true);
  document.addEventListener('keyup', onKeyUp, true);
}

function unlisten(): void {
  document.removeEventListener('keydown', onKeyDown);
  document.removeEventListener('keydown', holdBack, true);
  document.removeEventListener('keyup', onKeyUp, true);
}

function onKeyDown(event: KeyboardEvent): void {
  // An open modal owns the keyboard (D307): its own handlers take Esc, Tab and
  // whatever else it answers, and nothing behind it is reachable, not even
  // the global chords that would stack a second modal on it.
  if (document.querySelector('[aria-modal="true"]') !== null) {
    pending = null;
    return;
  }
  const mod = isMac() ? event.metaKey : event.ctrlKey;
  // Any of Ctrl, ⌘ or Alt makes this a chord, never a bare letter or a step of
  // a sequence: on macOS Ctrl+D is not D (D307). Shift is part of the key.
  const held = event.ctrlKey || event.metaKey || event.altKey;
  const key = normalize(event.key, mod);
  const typing = isTyping(event.target) || isInForm(event.target);
  const usable = (binding: Binding) => !typing || binding.global;

  const previous = pending && Date.now() - pending.at <= SEQUENCE_WINDOW_MS ? pending : null;
  pending = null;

  // A chord in progress finishes before any one-key command is considered:
  // `g d` from Tasks goes to the dashboard, it does not mark a task done,
  // whichever of the two registered first.
  const passes: ((parsed: Parsed) => boolean)[] = [
    (parsed) => parsed.first !== undefined && !held && previous?.key === parsed.first && parsed.key === key,
    (parsed) => parsed.first === undefined && (parsed.mod ? mod : !held) && parsed.key === key,
  ];
  for (const matches of passes) {
    for (const { bindings } of registered) {
      for (const binding of bindings) {
        if (!usable(binding) || !matches(parse(binding.keys))) continue;
        event.preventDefault();
        if (!held) down = event.key;
        binding.run(event);
        return;
      }
    }
  }

  if (held) return;
  for (const { bindings } of registered) {
    for (const binding of bindings) {
      if (!usable(binding)) continue;
      if (parse(binding.keys).first === key) {
        pending = { key, at: Date.now() };
        return;
      }
    }
  }
}

/**
 * Registers `bindings` on the shared document listener. Memoise the array, or
 * it re-registers on every render (harmless, but pointless work).
 */
export function useShortcuts(bindings: Binding[]): void {
  useEffect(() => {
    const entry = { bindings };
    registered.add(entry);
    if (registered.size === 1) listen();
    return () => {
      registered.delete(entry);
      if (registered.size === 0) unlisten();
    };
  }, [bindings]);
}
