import { useEffect, useRef } from 'react';

import type { ApiError } from '../api/envelope';
import { Refusal } from './paneParts';

/**
 * What a form has to say of its last send, right under its field. It comes into
 * view for someone who is in the form; if not everything fits, what has the
 * focus does.
 */
export function FieldNotice({ error }: { error: ApiError | null }) {
  const notice = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const focused = document.activeElement;
    if (error === null || focused === null || notice.current?.closest('form')?.contains(focused) !== true) return;
    notice.current.scrollIntoView?.({ block: 'nearest' });
    focused.scrollIntoView?.({ block: 'nearest' });
  }, [error]);
  if (error === null) return null;
  return (
    <div ref={notice}>
      <Refusal error={error} />
    </div>
  );
}
