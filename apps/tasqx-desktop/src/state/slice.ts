import type { ApiError } from '../api/envelope';

/** Data that survives its own failure, plus what the failure was. */
export interface Slice<T> {
  data: T;
  loading: boolean;
  error: ApiError | null;
  /**
   * When `data` was read, or null before a read succeeded (#127). Only `landed`
   * sets it: a failure leaves it, and so does what the app changes in `data` itself.
   */
  goodAt: number | null;
}

/** Before anything is read. */
export function idle<T>(data: T): Slice<T> {
  return { data, loading: false, error: null, goodAt: null };
}

/** A read succeeded with `data`, at `goodAt`. */
export function landed<T>(data: T, goodAt = Date.now()): Slice<T> {
  return { data, loading: false, error: null, goodAt };
}
