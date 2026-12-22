import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';

import type { PaneText } from '../state/paneFields';
import { Button } from '../ui/primitives';
import { excerpt } from './paneNames';
import { Quote } from './Quote';

/** Copies a text and says so for as long as it takes to read. */
export function useCopy(): [said: string, copy: (text: string) => void] {
  const [said, setSaid] = useState('');
  useEffect(() => {
    if (said === '') return;
    const timer = setTimeout(() => setSaid(''), 2000);
    return () => clearTimeout(timer);
  }, [said]);
  return [
    said,
    (text) =>
      void navigator.clipboard.writeText(text).then(
        () => setSaid('Copied'),
        () => setSaid('Could not copy'),
      ),
  ];
}

const FIELDS: Record<string, string> = {
  tag: 'a tag',
  check: 'a check',
  note: 'an annotation',
  link: 'what to link it to',
  evidence: 'evidence for a check',
  'edit-note': 'an edit of an annotation',
  decline: 'a reason to decline',
  duplicate: 'what it is a duplicate of',
  'move-note': 'where to move an annotation',
};

/** What a text was, in words: its field and what it was about. */
export function leftName({ kind, about }: PaneText): string {
  const field = FIELDS[kind.split(':', 1)[0]!] ?? 'text';
  return about === undefined ? field : `${field}, “${excerpt(about)}”`;
}

export interface LeftTextProps {
  /** What it was: names the group and its buttons. */
  name: string;
  said: ReactNode;
  text: string;
  onDiscard: () => void;
  children?: ReactNode;
}

/** Text whose target is gone: nothing to send it to, and still the reader's to copy or let go. */
export function LeftText({ name, said, text, onDiscard, children }: LeftTextProps) {
  const [copied, copy] = useCopy();
  return (
    <div className="edit-notice" role="group" aria-label={`Unsent text: ${name}`} data-item>
      <p>{said} You typed:</p>
      <Quote text={text} />
      <div className="edit-buttons">
        {children}
        <Button size="sm" aria-label={`Copy ${name}`} onClick={() => copy(text)}>
          Copy
        </Button>
        <Button size="sm" variant="ghost" aria-label={`Discard ${name}`} onClick={onDiscard}>
          Discard
        </Button>
        <span role="status">{copied}</span>
      </div>
    </div>
  );
}

/** What was typed, on the fields of this task that `mine` picks. */
export function typedFor(texts: Record<string, PaneText>, mine: (text: PaneText) => boolean): PaneText[] {
  return Object.values(texts).filter((text) => text.kind !== 'link-kind' && mine(text));
}
