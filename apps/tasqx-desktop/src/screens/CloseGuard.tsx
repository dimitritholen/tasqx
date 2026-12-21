import { useCallback, useEffect, useState, useSyncExternalStore } from 'react';
import type { ReactNode } from 'react';

import { useConnection } from '../api';
import { CloseQuestion } from '../shell/CloseQuestion';
import { closeAsked, closeWindow, guardClose } from '../shell/closing';
import { useStore } from '../state/store';
import { isNothing, whatIsLost } from './lost';
import type { Lost } from './lost';
import { useOverflow } from './Quote';

function LostList({ name, items }: { name: string; items: { what: string; text?: string }[] }) {
  if (items.length === 0) return null;
  return (
    <>
      <h3 aria-hidden="true">{name}</h3>
      <ul aria-label={name}>
        {items.map(({ what, text }, at) => (
          <li key={at}>
            {what}
            {text !== undefined && text.trim() !== '' && <span className="close-dialog-text">{text}</span>}
          </li>
        ))}
      </ul>
    </>
  );
}

const plain = (names: string[]) => names.map((what) => ({ what }));

function LostNow({ lost }: { lost: Lost }): ReactNode {
  const { ref, scrolls, onScroll } = useOverflow<HTMLDivElement>(lost);
  return (
    <div ref={ref} className="close-dialog-lost" tabIndex={scrolls ? 0 : undefined} onScroll={onScroll}>
      <LostList name="Not saved" items={lost.unsaved} />
      <LostList name="Still being sent, so it may or may not be saved" items={plain(lost.sending)} />
      <LostList name="Got no answer, so it may already be saved" items={plain(lost.unanswered)} />
    </div>
  );
}

/** Asks before the window closes over what is typed or on its way, and only then (D336). */
export function CloseGuard() {
  const { store } = useStore();
  const { client } = useConnection();
  const [asked, setAsked] = useState(0);
  useEffect(
    () =>
      guardClose({
        holds: () => !isNothing(whatIsLost(store, client.writesOut())),
        ask: () => setAsked((times) => times + 1),
      }),
    [client, store],
  );
  const stay = useCallback(() => setAsked(0), []);
  return asked === 0 ? null : <Asking asked={asked} onStay={stay} />;
}

/** The question, kept to what is true now: a write may land while it is being read. */
function Asking({ asked, onStay }: { asked: number; onStay: () => void }) {
  const { store } = useStore();
  const { client } = useConnection();
  const lost = whatIsLost(store, useSyncExternalStore(client.onWrites, client.writesOut));
  // Which asking it was refused at: the next one starts afresh.
  const [refused, setRefused] = useState(0);
  const close = () => void closeWindow().then((closed) => setRefused(closed ? 0 : asked));
  return (
    <CloseQuestion asked={asked} refused={refused === asked} onShown={closeAsked} onStay={onStay} onClose={close}>
      {isNothing(lost) ? null : <LostNow lost={lost} />}
    </CloseQuestion>
  );
}
