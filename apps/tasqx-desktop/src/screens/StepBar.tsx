import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import type { MouseEvent } from 'react';

import { restoreFocus, selectedRow } from '../shell/pane';
import { useShortcuts } from '../shell/shortcuts';
import type { Steps, StepSaid } from '../state/steps';
import { useStore } from '../state/store';
import { Button, cx } from '../ui/primitives';

/** Long enough to get there with Tab; after it Ctrl+Z still does the same. */
const STAYS_MS = 20_000;

/** What waits for an answer in the page itself. A modal dialog keeps every key already. */
const QUESTION = '.pane-ask, .remove-confirm, [role="menu"]';

const toScreen = (): void => restoreFocus(selectedRow(), () => document.getElementById('main-content'));

function useStepKeys(steps: Steps): void {
  const bindings = useMemo(() => {
    const on = (run: (event: KeyboardEvent) => Promise<void>) => (event: KeyboardEvent) => {
      if (!event.repeat && document.querySelector(QUESTION) === null) void run(event);
    };
    return [
      // With a modifier held, Shift is not part of the key.
      { keys: 'mod+z', run: on((event) => (event.shiftKey ? steps.redo() : steps.undo())) },
      { keys: 'mod+y', run: on(() => steps.redo()) },
    ];
  }, [steps]);
  useShortcuts(bindings);
}

/** Whether the pointer or the focus is in the bar: then it stays. */
function useStay(said: StepSaid | null, dismiss: () => void) {
  const [pointer, setPointer] = useState(false);
  const [focus, setFocus] = useState(false);
  const goes = said !== null && !said.refused && !pointer && !focus;
  useEffect(() => {
    if (!goes) return;
    const timer = setTimeout(dismiss, STAYS_MS);
    return () => clearTimeout(timer);
  }, [goes, said?.seq, dismiss]);
  return {
    onPointerEnter: () => setPointer(true),
    onPointerLeave: () => setPointer(false),
    onFocus: () => setFocus(true),
    onBlur: () => setFocus(false),
  };
}

/**
 * One button for one step: a press that began on it does not end on the Undo
 * of the next message. When it goes with the focus on it, that stays in the bar.
 */
function UndoButton({ onGone, onClick }: { onGone: () => void; onClick: (event: MouseEvent) => void }) {
  const button = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    const shown = button.current;
    return () => {
      if (shown !== null && document.activeElement === shown) onGone();
    };
  }, [onGone]);
  return (
    <Button buttonRef={button} size="sm" onClick={onClick}>
      Undo
    </Button>
  );
}

/**
 * What the last change, undo or redo did, in a row of its own over the key
 * strip (D395): it covers nothing, and the rows above it do not move. The
 * status is there before its text, or a screen reader misses it.
 */
export function StepBar() {
  const { steps } = useStore().store.task;
  const said = useSyncExternalStore(steps.subscribe, steps.get);
  const close = useRef<HTMLButtonElement>(null);
  useStepKeys(steps);
  const stay = useStay(said, steps.dismiss);
  const toClose = useCallback(() => close.current?.focus(), []);

  // The button goes with the press, so the focus does not stay on it.
  function undo(event: MouseEvent, step: number): void {
    if (event.detail === 0) close.current?.focus();
    else toScreen();
    void steps.undo(step);
  }

  return (
    <div className={cx('step-bar', said?.refused && 'step-bar-refused')} {...stay}>
      <div role="status">{said !== null && <p key={said.seq}>{said.text}</p>}</div>
      {said !== null && said.step !== null && <UndoButton key={said.step} onGone={toClose} onClick={(event) => undo(event, said.step!)} />}
      {said !== null && (
        <Button
          buttonRef={close}
          size="sm"
          variant="ghost"
          aria-label="Dismiss this message"
          onClick={() => {
            steps.dismiss();
            toScreen();
          }}
        >
          Dismiss
        </Button>
      )}
    </div>
  );
}
