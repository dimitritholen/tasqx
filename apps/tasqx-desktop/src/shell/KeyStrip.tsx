import { useEffect, useId, useRef } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';

import { isMac } from '../platform';
import { Icon } from '../ui/icons';
import { trapTab } from '../ui/focusTrap';
import { cx } from '../ui/primitives';

/**
 * One key the focused mode answers, as the strip and the ? sheet show it.
 * `write` keys change the store, so they leave the strip while writes are
 * paused; `esc` hints move to the front at the window floor; `sheet` keys are
 * listed on the ? sheet only.
 */
export type KeyHint = { keys: string; label: string; write?: boolean; esc?: boolean; sheet?: boolean };

/** The mode that leads the strip when one is active: SEARCH, KEYS, READ-ONLY. */
export type StripMode = { label: string; warn?: boolean };

/** `mod+k` is Ctrl K on Windows and Linux and ⌘K on macOS, from this one table. */
export function keyLabel(keys: string): string {
  const mac = isMac();
  return keys.replace(/mod\+(\S)/g, (_, key: string) => (mac ? `⌘${key.toUpperCase()}` : `Ctrl ${key.toUpperCase()}`));
}

/** The bottom strip (28px): the focused mode's keys, then the connection and version. */
export function KeyStrip({ mode, keys, status }: { mode: StripMode | null; keys: KeyHint[]; status?: ReactNode }) {
  return (
    <div className="keystrip" data-testid="key-strip">
      {mode && <span className={cx('keystrip-mode', mode.warn && 'keystrip-mode-warn')}>{mode.label}</span>}
      <span className="keystrip-keys">
        {keys.map((hint) => (
          <span className={cx('keystrip-key', hint.esc && 'keystrip-esc')} key={`${hint.keys}-${hint.label}`}>
            <b>{keyLabel(hint.keys)}</b>
            {hint.label}
          </span>
        ))}
      </span>
      {status && <span className="keystrip-status">{status}</span>}
    </div>
  );
}

/**
 * The ? sheet: the focused screen's keys and the rules they follow. It takes
 * focus when it opens, its Esc is the innermost one, and closing it puts focus
 * back where it was.
 */
export function KeysDialog({
  screen,
  keys,
  readOnly,
  onClose,
}: {
  screen: string;
  keys: KeyHint[];
  readOnly: boolean;
  onClose: () => void;
}) {
  const titleId = useId();
  const closeRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    closeRef.current?.focus();
    return () => previous?.focus?.();
  }, []);

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>): void {
    trapTab(event);
    if (event.key !== 'Escape') return;
    event.preventDefault();
    event.stopPropagation();
    onClose();
  }

  return (
    <div className="palette-backdrop" onMouseDown={onClose}>
      <div
        className="keys-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onKeyDown={onKeyDown}
        onMouseDown={(event) => event.stopPropagation()}
      >
        <div className="keys-dialog-head">
          <h2 id={titleId}>Keys · {screen}</h2>
          <button ref={closeRef} type="button" className="icon-btn" aria-label="Close keys" title="Close (Esc)" onClick={onClose}>
            <Icon name="close" />
          </button>
        </div>
        <p className="keys-dialog-lede">
          Keys belong to the focused mode. Single letters act on the focused list or pane and are off while a text field
          has focus. Bindings are case-sensitive and none needs Shift.
        </p>
        <div className="keys-dialog-cols">
          <h3>This screen</h3>
          {keys.map((hint) => (
            <div className={cx('keys-dialog-row', readOnly && hint.write && 'keys-dialog-off')} key={`${hint.keys}-${hint.label}`}>
              <kbd className="kbd">{keyLabel(hint.keys)}</kbd>
              <span>
                {hint.label}
                {readOnly && hint.write ? ' (paused while offline)' : ''}
              </span>
            </div>
          ))}
          <h3>Everywhere</h3>
          <div className="keys-dialog-row">
            <kbd className="kbd">Tab</kbd>
            <span>skip link → sidebar → screen controls → selected row → pane actions</span>
          </div>
          <div className="keys-dialog-row">
            <kbd className="kbd">{keyLabel('mod+k')}</kbd>
            <span>search and commands</span>
          </div>
          <div className="keys-dialog-row">
            <kbd className="kbd">g t</kbd>
            <span>go to a screen: g waits for its second key</span>
          </div>
          <div className="keys-dialog-row">
            <kbd className="kbd">r</kbd>
            <span>refresh; when offline, retry now</span>
          </div>
          <div className="keys-dialog-row">
            <kbd className="kbd">i</kbd>
            <span>open or close the detail pane</span>
          </div>
          <h3>Esc, innermost first</h3>
          <ol className="keys-dialog-esc">
            <li>close the open dialog or palette</li>
            <li>leave the text field</li>
            <li>close the pane</li>
            <li>clear the filter, or on Graph the selection</li>
          </ol>
          <p className="keys-dialog-lede">One Esc does one of these, then stops. Closing a dialog, palette or pane puts focus back on what opened it.</p>
        </div>
      </div>
    </div>
  );
}
