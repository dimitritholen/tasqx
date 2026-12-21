import { useLayoutEffect, useRef, useState } from 'react';
import type { RefObject } from 'react';

export interface Overflow<E> {
  ref: RefObject<E | null>;
  /** There is more than fits: a keyboard has to be able to stop here to scroll. */
  scrolls: boolean;
  /** Some of it is still below; the end fades out to say so. */
  more: boolean;
  onScroll: () => void;
}

/** How a box of limited height stands to what is in it. `content` is what makes it change. */
export function useOverflow<E extends HTMLElement>(content: unknown): Overflow<E> {
  const ref = useRef<E>(null);
  const [{ scrolls, more }, set] = useState({ scrolls: false, more: false });
  const onScroll = () => {
    const box = ref.current;
    if (box === null) return;
    const now = { scrolls: box.scrollHeight > box.clientHeight + 1, more: box.scrollHeight > box.scrollTop + box.clientHeight + 1 };
    set((was) => (was.scrolls === now.scrolls && was.more === now.more ? was : now));
  };
  useLayoutEffect(() => {
    onScroll();
    window.addEventListener('resize', onScroll);
    return () => window.removeEventListener('resize', onScroll);
  }, [content]);
  return { ref, scrolls, more, onScroll };
}

/** Text that is about to go, or that has nowhere to go: all of it, in a box that scrolls when it is long. */
export function Quote({ text }: { text: string }) {
  const { ref, scrolls, more, onScroll } = useOverflow<HTMLParagraphElement>(text);
  return (
    <p ref={ref} className="pane-ask-quote" data-more={more || undefined} tabIndex={scrolls ? 0 : undefined} onScroll={onScroll}>
      {text}
    </p>
  );
}
