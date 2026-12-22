import { useState } from 'react';

import { maybeSaved, toApiError } from '../api/envelope';
import type { ApiError } from '../api/envelope';

/** A removal and what the daemon said of it. One that got no answer is said over the screen. */
export function useRemoval(onChanged: () => void) {
  const [removing, setRemoving] = useState<string | null>(null);
  const [refused, setRefused] = useState<ApiError | null>(null);
  async function remove(id: string, send: () => Promise<void>): Promise<void> {
    setRemoving(id);
    setRefused(null);
    try {
      await send();
      onChanged();
    } catch (err) {
      const error = toApiError(err);
      setRefused(maybeSaved(error) ? null : error);
    } finally {
      setRemoving(null);
    }
  }
  return { removing, refused, remove };
}
