import type { MouseEventHandler, ReactNode, RefObject } from 'react';

import { useConnection } from '../api';
import type { ApiError } from '../api/envelope';
import { ChangedError } from '../state/guard';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { Button, cx } from '../ui/primitives';
import type { Disclosure } from './paneFocus';
import { useUnanswered, useWrites } from './paneWrites';

/** What the sections of the task pane are built of (D329). */

/** `code message`, as ErrorState spells it; what changed under the reader is said in words alone (D368). */
export function Refusal({ error, children }: { error: ApiError | null; children?: ReactNode }) {
  if (error === null && children === undefined) return null;
  return (
    <div className="edit-notice" role="alert">
      {children}
      {error !== null && (
        <p>
          {!(error instanceof ChangedError) && <span className="mono">{error.code} </span>}
          {error.message}
        </p>
      )}
    </div>
  );
}

/** The yes to a change like that: only after it is there something to decide again. */
export const HAVE_READ_IT = 'I have read it';

/** Said where what someone was asked to decide on is not what they read any more. */
export function ChangedWhileReading() {
  return (
    <p className="pane-ask-changed" role="alert">
      It changed while you were reading. This is how it is now.
    </p>
  );
}

/**
 * Said where what is stored moved on under an open form. Not whose change it
 * was, nor whether the reader's is saved: the pane cannot know. `same` is null
 * while what is stored is not read.
 */
export function changedMeanwhile(same: boolean | null): string {
  const changed = 'This changed while you were editing.';
  if (same === null) return changed;
  return `${changed} What is stored now ${same ? 'is the same as' : 'differs from'} what is in this form.`;
}

/**
 * That a write of the task got no answer. The pane's frame shows it, so it
 * stands beside whatever is open, and nothing that opens or closes hides it.
 */
export function Unanswered({ task }: { task: string }) {
  const { store } = useStore();
  // Only a store that is connected can be checked (D336).
  const live = useConnection().state.status === 'live';
  if (!useUnanswered(task)) return null;
  return (
    <div className="edit-notice pane-unanswered" role="alert">
      <p>{`A change you sent got no answer, so it may already be saved. Check before you try again.`}</p>
      {live ? (
        <div className="edit-buttons">
          <Button size="sm" aria-label="I have checked what was sent" onClick={() => store.fields.checked(task)}>
            I have checked
          </Button>
        </div>
      ) : null}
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
