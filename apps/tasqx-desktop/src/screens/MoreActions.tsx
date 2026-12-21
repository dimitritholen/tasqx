import { useEffect, useRef } from 'react';
import type { KeyboardEvent } from 'react';

import { Icon } from '../ui/icons';
import { cx } from '../ui/primitives';
import { useDisclosure } from './paneFocus';

export type MenuItem = { label: string; danger?: boolean; run: () => void };

/** The ••• menu: arrows move, Esc closes it alone, and focus goes back to its button. */
export function MoreActions({ task, items, disabled }: { task: number; items: MenuItem[]; disabled: boolean }) {
  const { open, opener, toggle, close } = useDisclosure();
  const menu = useRef<HTMLDivElement>(null);
  const shown = open && !disabled;
  useEffect(() => {
    if (shown) menu.current?.querySelector('button')?.focus();
  }, [shown]);

  function onKeyDown(event: KeyboardEvent): void {
    // Nothing typed at the menu is a command for the task behind it.
    event.stopPropagation();
    if (event.key === 'Escape' || event.key === 'Tab') {
      event.preventDefault();
      close();
      return;
    }
    const options = [...(menu.current?.querySelectorAll('button') ?? [])];
    const at = options.indexOf(document.activeElement as HTMLButtonElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: options.length - 1 }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    options.at(to % options.length)?.focus();
  }

  return (
    <div
      className="pane-more"
      onBlur={(event) => {
        if (shown && !event.currentTarget.contains(event.relatedTarget)) toggle();
      }}
    >
      <button
        ref={opener}
        type="button"
        className="icon-btn"
        aria-label={`More actions for #${task}`}
        aria-haspopup="menu"
        aria-expanded={shown}
        disabled={disabled}
        // The press would blur the menu shut first, and the click then reopen it.
        onPointerDown={(event) => shown && event.preventDefault()}
        onClick={toggle}
      >
        <Icon name="more" />
      </button>
      {shown && (
        <div className="pane-menu" role="menu" aria-label={`More actions for #${task}`} ref={menu} onKeyDown={onKeyDown}>
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              role="menuitem"
              tabIndex={-1}
              className={cx('pane-menu-item', item.danger && 'pane-menu-danger')}
              onClick={() => {
                close();
                item.run();
              }}
            >
              {item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
