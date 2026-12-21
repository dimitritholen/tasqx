import type { MouseEventHandler, ReactNode, RefObject } from 'react';

import { maybeSaved } from '../api/envelope';
import type { ApiError } from '../api/envelope';
import { paneKey } from '../state/paneFields';
import type { PaneWrite } from '../state/paneFields';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { Button, cx } from '../ui/primitives';
import type { Disclosure } from './paneFocus';
import { useWrites } from './paneWrites';

/** What the sections of the task pane are built of (D329). */

/** `code message`, as ErrorState spells it; of a write without an answer what that means, once. */
export function Refusal({ error, children }: { error: ApiError | null; children?: ReactNode }) {
  if (error === null && children === undefined) return null;
  const open = maybeSaved(error);
  return (
    <div className="edit-notice" role="alert">
      {children}
      {error !== null && !open && (
        <p>
          <span className="mono">{error.code}</span> {error.message}
        </p>
      )}
      {open && children === undefined && <p>{outcome({ open })}</p>}
    </div>
  );
}

/** What became of the reader's own change, said where theirs and somebody else's meet. */
export const outcome = ({ open }: Pick<PaneWrite, 'open'>): string =>
  open === true
    ? 'A change you made got no answer, so it may already be saved. Check before you try again.'
    : 'What you typed is not saved.';

/** Writes of a task that may be saved, once the place they were made in no longer says it. */
export function OpenOutcome({ task }: { task: string }) {
  const { state, store } = useStore();
  const writes = Object.entries(state.paneWrites).filter(([key]) => key.startsWith(paneKey(task, '')));
  if (!writes.some(([, write]) => write.open === true && !write.busy && write.error === null)) return null;
  return (
    <div className="edit-notice" role="alert">
      <p>{outcome({ open: true })}</p>
      <Button size="sm" onClick={() => store.fields.read(task)}>
        I have checked
      </Button>
    </div>
  );
}

/** Under a form that was open when the daemon behind it changed; the head already says it when it is offline. */
export function NotTaken({ method }: { method: string }) {
  const { writable, offers } = useWrites();
  if (!writable || offers(method)) return null;
  return <p className="pane-hint">The daemon now connected does not take this. What you typed is kept.</p>;
}

export interface PaneSectionProps {
  name: string;
  label: string;
  count?: string | number;
  action?: ReactNode;
  said?: ReactNode;
  children: ReactNode;
}

/**
 * One block of the pane: its label, an optional count and action, and a line
 * that says what a write did where the row that would have said it is gone.
 */
export function PaneSection({ name, label, count, action, said, children }: PaneSectionProps) {
  return (
      <section className="pane-s" aria-labelledby={`pane-${name}`} data-focus-group={name}>
        <div className="pane-label">
          <h3>
            <span id={`pane-${name}`}>{label}</span>
            {count !== undefined && <span className="pane-count"> {count}</span>}
          </h3>
          {action}
        </div>
        {children}
        <p className="pane-said" role="status">
          {said}
        </p>
      </section>
  );
}

export interface ItemButtonProps {
  icon: IconName;
  label: string;
  buttonRef?: RefObject<HTMLButtonElement | null>;
  /** What it opens, for the ••• menu to find it by. */
  opens?: string;
  expanded?: boolean;
  disabled: boolean;
  danger?: boolean;
  onClick: MouseEventHandler<HTMLButtonElement>;
}

/** A small icon button on an item; its name says which item. */
export function ItemButton({ icon, label, buttonRef, opens, expanded, disabled, danger, onClick }: ItemButtonProps) {
  return (
    <button
      ref={buttonRef}
      type="button"
      className={cx('item-btn', danger && 'item-btn-danger')}
      aria-label={label}
      aria-expanded={expanded}
      data-opens={opens}
      title={label}
      disabled={disabled}
      onClick={onClick}
    >
      <Icon name={icon} size={14} />
    </button>
  );
}

export interface AddButtonProps {
  label: string;
  opens: string;
  adding: Disclosure;
}

/** The "+" that opens the form of a section in place. */
export function AddButton({ label, opens, adding }: AddButtonProps) {
  const { writable } = useWrites();
  return (
    <ItemButton
      icon="plus"
      label={label}
      opens={opens}
      buttonRef={adding.opener}
      expanded={adding.open}
      disabled={!writable}
      onClick={adding.toggle}
    />
  );
}
