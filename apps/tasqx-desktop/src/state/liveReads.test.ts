import { ApiError } from '../api/envelope';
import { LiveReads } from './liveReads';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((yes, no) => ([resolve, reject] = [yes, no]));
  return { promise, resolve, reject };
}

describe('LiveReads', () => {
  it('lands only the newest read, so a slow older answer never replaces a newer one', async () => {
    const reads = new LiveReads();
    const [old, fresh] = [deferred<number>(), deferred<number>()];
    const first = reads.run('k', () => old.promise);
    const second = reads.run('k', () => fresh.promise);
    fresh.resolve(2);
    await second;
    old.resolve(1);
    await first;
    expect(reads.get('k')).toEqual({ data: 2, loading: false, error: null });
  });

  it('keeps what it had when a later read fails, and says what went wrong', async () => {
    const reads = new LiveReads();
    await reads.run('k', async () => 1);
    await reads.run('k', () => Promise.reject(new ApiError('internal', 'disk full')));
    expect(reads.get('k')).toMatchObject({ data: 1, loading: false, error: { code: 'internal', message: 'disk full' } });
  });

  it('is loading only until it has something to show, or when asked again by hand', async () => {
    const reads = new LiveReads();
    const answer = deferred<number>();
    const first = reads.run('k', () => answer.promise);
    expect(reads.get('k').loading).toBe(true);
    answer.resolve(1);
    await first;
    void reads.run('k', () => new Promise(() => undefined));
    expect(reads.get('k')).toMatchObject({ data: 1, loading: false });
    void reads.run('k', () => new Promise(() => undefined), true);
    expect(reads.get('k').loading).toBe(true);
  });

  it('an event re-reads what is on screen for its kind, and nothing that has left it', () => {
    const reads = new LiveReads();
    const ran: string[] = [];
    const leave = reads.watch('charts', () => ran.push('a'));
    reads.watch('activity', () => ran.push('b'));
    reads.stale('charts');
    leave();
    reads.stale('charts');
    reads.stale('activity');
    expect(ran).toEqual(['a', 'b']);
  });
});
