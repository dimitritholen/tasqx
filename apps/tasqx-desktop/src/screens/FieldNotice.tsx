import { useEffect, useRef } from 'react';
import type { ReactNode, RefObject } from 'react';

import type { ApiError } from '../api/envelope';
import { ChangedWhileReading, HAVE_READ_IT, Refusal } from './paneParts';
import { WriteButton } from './WriteButton';

/** What a reader has read of the task a form is about: any newer revision is a change, whatever is in it. */
export interface Reading {
  /** The revision they read. */
  rev: number;
  /** There is a newer one, and nothing is sent until they have read that. */
  changed: boolean;
  /** They have read it as it is now. */
  readAgain: () => void;
}

interface FieldNoticeProps {
  field: RefObject<HTMLTextAreaElement | null>;
  error: ApiError | null;
  reading?: Reading;
  /** What it is now: above the button that says it was read, so that nobody says so of what was not on screen. */
  children?: ReactNode;
}

/**
 * What a form has to say of its last send or of a change under it, right under
 * its field. It comes into view for someone who is in the form; if not
 * everything fits, what has the focus does.
 */
export function FieldNotice({ field, error, reading, children }: FieldNoticeProps) {
  const notice = useRef<HTMLDivElement>(null);
  const changed = reading?.changed === true;
  useEffect(() => {
    const focused = document.activeElement;
    if (!changed && error === null) return;
    if (focused === null || notice.current?.closest('form')?.contains(focused) !== true) return;
    notice.current.scrollIntoView?.({ block: 'nearest' });
    focused.scrollIntoView?.({ block: 'nearest' });
  }, [changed, error]);
  if (!changed && error === null) return null;
  const confirm = () => {
    field.current?.focus();
    reading?.readAgain();
  };
  return (
    <div ref={notice}>
      {/* A conflict over what the reader saw is the line below, in words. */}
      <Refusal error={changed && error?.code === 'conflict' ? null : error} />
      {changed && (
        <div className="edit-notice">
          <ChangedWhileReading />
          {children}
          <div className="edit-buttons">
            {/* It sends nothing itself, but it is the yes that lets the write go. */}
            <WriteButton size="sm" onClick={confirm}>
              {HAVE_READ_IT}
            </WriteButton>
          </div>
        </div>
      )}
    </div>
  );
}
