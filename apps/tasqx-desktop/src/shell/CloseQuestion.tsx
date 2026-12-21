import { useEffect, useId, useRef } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';

import { trapTab } from '../ui/focusTrap';
import { Button } from '../ui/primitives';
import { restoreFocus } from './pane';

export interface CloseQuestionProps {
  /** Goes up each time the window is asked to close: the harmless answer has the focus again. */
  asked: number;
  /** What would be lost; null when nothing is any more. */
  children: ReactNode;
  /** The reader said to close it, and it could not be closed. */
  refused: boolean;
  onShown: () => void;
  onStay: () => void;
  onClose: () => void;
}

type Field = HTMLInputElement | HTMLTextAreaElement;
const isField = (el: Element | null): el is Field => el instanceof HTMLTextAreaElement || el instanceof HTMLInputElement;

/** Focus goes to the dialog, and back with the caret where it was. */
function useFocusLoan(): void {
  useEffect(() => {
    const lender = document.activeElement;
    const [from, to, way] = isField(lender) ? [lender.selectionStart, lender.selectionEnd, lender.selectionDirection] : [null, null, null];
    return () => {
      restoreFocus(lender, () => document.getElementById('main-content'));
      if (isField(lender) && from !== null) lender.setSelectionRange(from, to, way ?? undefined);
    };
  }, []);
}

/** Asked before the window closes (D336). Esc, the backdrop and the button that has the focus all stay. */
export function CloseQuestion({ asked, children, refused, onShown, onStay, onClose }: CloseQuestionProps) {
  const id = useId();
  const stay = useRef<HTMLButtonElement>(null);
  useFocusLoan();
  useEffect(() => {
    stay.current?.focus();
    onShown();
  }, [asked, onShown]);

  function onKeyDown(event: KeyboardEvent): void {
    trapTab(event as KeyboardEvent<HTMLElement>);
    if (event.key !== 'Escape') return;
    event.preventDefault();
    event.stopPropagation();
    onStay();
  }

  return (
    <div
      className="palette-backdrop"
      onMouseDown={(event) => {
        // The press would take the focus from the field that just got it back.
        event.preventDefault();
        onStay();
      }}
    >
      <div
        className="close-dialog"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={`${id}-title`}
        aria-describedby={`${id}-body`}
        onKeyDown={onKeyDown}
        onMouseDown={(event) => event.stopPropagation()}
      >
        <h2 id={`${id}-title`}>Close the window?</h2>
        <div className="close-dialog-body" id={`${id}-body`} role="status">
          {children ?? <p>Nothing is unsaved or on its way any more.</p>}
        </div>
        {refused && (
          <p className="close-dialog-refused" role="alert">
            The window could not be closed.
          </p>
        )}
        <div className="close-dialog-foot">
          <button ref={stay} type="button" className="btn btn-secondary btn-md" onClick={onStay}>
            Stay
          </button>
          <Button variant="danger" onClick={onClose}>
            {children === null ? 'Close' : 'Close anyway'}
          </Button>
        </div>
      </div>
    </div>
  );
}
