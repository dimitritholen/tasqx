import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';

import { Button } from '../ui/primitives';
import { inlineKeys } from './paneFocus';
import type { Press } from './paneFocus';
import { NotTaken, Refusal } from './paneParts';
import { useUnanswered, useWrite, useWrites } from './paneWrites';

/**
 * The one way the task pane asks before it destroys something (D329): in
 * place, naming exactly what goes. What was asked about is held by its id, so
 * a refresh underneath can take the question away or make it be asked again,
 * and can never turn it into a question about another item.
 */

/** One asking. Asked again about the same item it is another one. */
interface Question {
  key: string;
  label: string;
}

export interface Ask {
  question: Question | null;
  /** The id of the item asked about, or null. */
  key: string | null;
  /** The section's status line: what the last answer did, or that the item went first. */
  said: string | null;
  /** Ask about an item; with the press, focus goes back to the button that was pressed. */
  ask: (key: string, label: string, press?: Press) => void;
  /** Say something in the status line; it answers no question. */
  say: (said: string | null) => void;
  /** The write that answered `question` is done. Any other question stays, with nothing said over it. */
  finish: (question: Question, said: string) => void;
  keep: () => void;
  write: ReturnType<typeof useWrite>;
}

interface Asked {
  asked: Question | null;
  said: string | null;
  /** What the answer to an earlier question about the same item did: why it went, if it goes. */
  done: string | null;
}

const NOTHING: Asked = { asked: null, said: null, done: null };

/**
 * `gone` says whether an item is known to be no longer there, by its id: one
 * that is only not loaded is not. `wentFirst` says that it went without us, or
 * by a write of ours that got no answer. Where the items are of no task, `task`
 * is null and each is asked about for itself.
 */
export function useAsk(
  task: string | null,
  group: string,
  gone: (key: string) => boolean,
  wentFirst = (label: string, unanswered: boolean) => (unanswered ? `${label} is gone.` : `${label} was already gone; nothing was removed.`),
): Ask {
  const [{ asked, said, done }, set] = useState<Asked>(NOTHING);
  const opener = useRef<HTMLElement | null>(null);
  const subject = task ?? asked?.key ?? '';
  const write = useWrite(subject, `ask-${group}:${asked?.key ?? ''}`);
  const unanswered = useUnanswered(subject);
  // For good: an undo that brings the item back does not bring the question
  // back. Not while our own write is out: then it is us the item leaves for.
  if (asked !== null && !write.busy && gone(asked.key)) {
    // A write that got no answer may have been what removed it.
    set({ ...NOTHING, said: done ?? wentFirst(asked.label, unanswered) });
  }
  return {
    question: asked,
    key: asked?.key ?? null,
    said,
    ask: (key, label, press) => {
      opener.current = press?.currentTarget ?? (document.activeElement as HTMLElement | null);
      set({ ...NOTHING, asked: { key, label } });
    },
    say: (text) => set((was) => ({ ...was, said: text })),
    finish: (question, text) =>
      set((was) => {
        if (was.asked === null || was.asked === question) return { ...NOTHING, said: text };
        return was.asked.key === question.key ? { ...was, done: text } : was;
      }),
    keep: () => {
      set((was) => ({ ...was, asked: null }));
      opener.current?.focus();
    },
    write,
  };
}

export interface PaneAskProps {
  ask: Ask;
  /** The group's name: what is about to happen, to what. */
  label: string;
  /** What the reader was shown of the item. If it changes, the question is asked again. */
  subject?: string;
  /** What it calls: the answer is off while the daemon does not offer it. */
  method: string;
  verb: string;
  keepLabel?: string;
  /** Said once it is done. */
  done: string;
  send: () => Promise<string | void>;
  children: ReactNode;
}

export function PaneAsk({ ask, label, subject = '', method, verb, keepLabel = 'Keep', done, send, children }: PaneAskProps) {
  const { can } = useWrites();
  const [read, setRead] = useState(subject);
  const keep = useRef<HTMLButtonElement>(null);
  const changed = read !== subject;
  const { busy, error, run } = ask.write;
  const question = ask.question!;
  const asked = useRef(false);
  // The harmless answer has the focus, and gets it back when the question
  // changes under a reader who is still in it; one who went on to something
  // else stays there. The question comes into view with it; if both do not fit, the answer does.
  useEffect(() => {
    const group = keep.current?.closest('.pane-ask');
    if (asked.current && group?.contains(document.activeElement) !== true) return;
    asked.current = true;
    keep.current?.focus({ preventScroll: true });
    group?.scrollIntoView?.({ block: 'nearest' });
    keep.current?.scrollIntoView?.({ block: 'nearest' });
  }, [changed]);

  return (
    <div className="pane-ask" role="group" aria-label={label} onKeyDown={inlineKeys(ask.keep)}>
      {children}
      {changed && (
        <p className="pane-ask-changed" role="alert">
          It changed while you were reading. This is how it is now.
        </p>
      )}
      {/* A conflict over what the reader saw is the line above, in words. */}
      <Refusal error={changed && error?.code === 'conflict' ? null : error} />
      <NotTaken method={method} />
      <div className="edit-buttons">
        <button ref={keep} type="button" className="btn btn-secondary btn-sm" onClick={ask.keep}>
          {keepLabel}
        </button>
        {changed ? (
          <Button
            size="sm"
            onClick={() => {
              ask.write.clear();
              setRead(subject);
            }}
          >
            I have read it
          </Button>
        ) : (
          <Button
            size="sm"
            variant="danger"
            disabled={!can(method)}
            aria-busy={busy || undefined}
            onClick={() => void run(async () => ask.finish(question, (await send()) ?? done))}
          >
            {verb}
          </Button>
        )}
      </div>
    </div>
  );
}
