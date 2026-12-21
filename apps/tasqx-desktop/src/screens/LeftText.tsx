import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';

import type { PaneText } from '../state/paneFields';
import { Button } from '../ui/primitives';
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

/** Text whose target is gone: nothing to send it to, and still the reader's to copy or let go. */
export function LeftText({ said, text, onDiscard, children }: { said: string; text: string; onDiscard: () => void; children?: ReactNode }) {
  const [copied, copy] = useCopy();
  return (
    <div className="edit-notice" role="group" aria-label="Unsent text" data-item>
      <p>{said} You typed:</p>
      <Quote text={text} />
      <div className="edit-buttons">
        {children}
        <Button size="sm" onClick={() => copy(text)}>
          Copy
        </Button>
        <Button size="sm" variant="ghost" onClick={onDiscard}>
          Discard
        </Button>
        <span role="status">{copied}</span>
      </div>
    </div>
  );
}

/** What was typed, on the fields of this task that `mine` picks; not what only stands there unchanged. */
export function typedFor(texts: Record<string, PaneText>, mine: (text: PaneText) => boolean): PaneText[] {
  return Object.values(texts).filter((text) => text.text !== text.base && text.kind !== 'link-kind' && mine(text));
}
