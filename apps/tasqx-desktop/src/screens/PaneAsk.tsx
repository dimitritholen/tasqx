import { useEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';

import { Button } from '../ui/primitives';
import { Refusal, useWrite, useWrites } from './paneWrites';

/**
 * The one way the task pane asks before it destroys something (D329): in
 * place, naming exactly what goes. What was asked about is held by its id, so
 * a refresh underneath can take the question away or make it be asked again,
 * and can never turn it into a question about another item.
 */

export interface Ask {
  /** The id of the item asked about, or null. */
  key: string | null;
  /** The section's status line: what the last answer did, or that the item went first. */
  said: string | null;
  ask: (key: string, label: string) => void;
  say: (said: string | null) => void;
  keep: () => void;
  write: ReturnType<typeof useWrite>;
}

/**
 * `present` says whether an item is still there to be asked about, by its id;
 * `wentFirst` how to say that it is not.
 */
export function useAsk(
  present: (key: string) => boolean,
  wentFirst = (label: string) => `${label} was already gone; nothing was removed.`,
): Ask {
  const [asked, setAsked] = useState<{ key: string; label: string } | null>(null);
  const [said, say] = useState<string | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const write = useWrite();
  // Not while our own write is out: then it is us the item is leaving for.
  const gone = asked !== null && !present(asked.key) && !write.busy;
  return {
    key: asked === null || gone ? null : asked.key,
    // A write that lost its connection may have been what removed it.
    said: !gone ? said : write.error?.code === 'transport_unavailable' ? `${asked.label} is gone.` : wentFirst(asked.label),
    ask: (key, label) => {
      opener.current = document.activeElement as HTMLElement | null;
      write.clear();
      say(null);
      setAsked({ key, label });
    },
    say: (text) => {
      setAsked(null);
      say(text);
    },
    keep: () => {
      setAsked(null);
      opener.current?.focus();
    },
    write,
  };
}

export function PaneAsk({
  ask,
  label,
  subject = '',
  verb,
  keepLabel = 'Keep',
  done,
  send,
  children,
}: {
  ask: Ask;
  /** The group's name: what is about to happen, to what. */
  label: string;
  /** What the reader was shown of the item. If it changes, the question is asked again. */
  subject?: string;
  verb: string;
  keepLabel?: string;
  /** Said once it is done. */
  done: string;
  send: () => Promise<string | void>;
  children: ReactNode;
}) {
  const { writable } = useWrites();
  const [read, setRead] = useState(subject);
  const keep = useRef<HTMLButtonElement>(null);
  const changed = read !== subject;
  // The harmless answer has the focus, and gets it back when the question changes.
  useEffect(() => {
    keep.current?.focus();
  }, [changed]);

  async function confirm(): Promise<void> {
    let said: string | void;
    if (await ask.write.run(async () => void (said = await send()))) ask.say(said! ?? done);
  }

  function onKeyDown(event: KeyboardEvent): void {
    // `d` here would complete the task the question is about.
    if (event.key !== 'Tab') event.stopPropagation();
    if (event.key === 'Escape') ask.keep();
  }

  return (
    <div className="pane-ask" role="group" aria-label={label} onKeyDown={onKeyDown}>
      {children}
      {changed && (
        <p className="pane-ask-changed" role="alert">
          It changed while you were reading. This is how it is now.
        </p>
      )}
      <Refusal error={ask.write.error} />
      <div className="edit-buttons">
        <button ref={keep} type="button" className="btn btn-secondary btn-sm" onClick={ask.keep}>
          {keepLabel}
        </button>
        {changed ? (
          <Button size="sm" onClick={() => setRead(subject)}>
            I have read it
          </Button>
        ) : (
          <Button size="sm" variant="danger" disabled={!writable} aria-busy={ask.write.busy || undefined} onClick={() => void confirm()}>
            {verb}
          </Button>
        )}
      </div>
    </div>
  );
}
