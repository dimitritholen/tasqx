import { ApiError } from '../api/envelope';
import { LiveReads } from './liveReads';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((yes, no) => ([resolve, reject] = [yes, no]));
  return { promise, resolve, reject };
}

describe('LiveReads', () => {
  it('has one read in flight per slot and one waiting behind it, whatever comes in between', async () => {
    const reads = new LiveReads();
    const answers = [deferred<number>(), deferred<number>()];
    const asked: string[] = [];
    const load = (name: string, at: number) => () => (asked.push(name), answers[at]!.promise);
    const done = reads.run('k', load('first', 0));
    void reads.run('k', load('second', 1));
    void reads.run('k', load('third', 1));
    expect(asked).toEqual(['first']);
    answers[0]!.resolve(1);
    await vi.waitFor(() => expect(asked).toEqual(['first', 'third']));
    expect(reads.get('k').data).toBe(1);
    answers[1]!.resolve(2);
    await done;
    expect(reads.get('k')).toEqual({ data: 2, fresh: true, error: null, goodAt: expect.any(Number) });
  });

  it('a read whose question has gone is finished and lands nowhere; only the last question follows it', async () => {
    const reads = new LiveReads();
    const old = deferred<number>();
    const asked: string[] = [];
    const seen: unknown[] = [];
    reads.subscribe(() => seen.push(reads.get('k').data));
    void reads.run('k', () => (asked.push('first'), old.promise));
    let last = Promise.resolve();
    for (const name of ['second', 'third']) {
      reads.drop('k');
      last = reads.run('k', async () => (asked.push(name), 2));
    }
    expect(asked).toEqual(['first']);
    old.resolve(1);
    await last;
    expect(asked).toEqual(['first', 'third']);
    expect(seen).toEqual([2]);
  });

  it('a read that is dropped with nothing after it asks nothing more', async () => {
    const reads = new LiveReads();
    const old = deferred<number>();
    const done = reads.run('k', () => old.promise);
    void reads.run('k', async () => 2);
    reads.drop('k');
    old.resolve(1);
    await done;
    expect(reads.get('k').data).toBeUndefined();
  });

  it('what it holds is no longer fresh once the screen left, until a new answer lands', async () => {
    const reads = new LiveReads();
    await reads.run('k', async () => 1);
    expect(reads.get('k')).toEqual({ data: 1, fresh: true, error: null, goodAt: expect.any(Number) });
    reads.drop('k');
    expect(reads.get('k')).toEqual({ data: 1, fresh: false, error: null, goodAt: expect.any(Number) });
    await reads.run('k', () => Promise.reject(new ApiError('internal', 'disk full')));
    expect(reads.get('k')).toMatchObject({ data: 1, fresh: false, error: { code: 'internal' } });
    reads.drop('k');
    expect(reads.get('k').error).toBeNull();
    await reads.run('k', async () => 2);
    expect(reads.get('k')).toEqual({ data: 2, fresh: true, error: null, goodAt: expect.any(Number) });
  });

  it('keeps what it had when a later read fails, and says what went wrong', async () => {
    const reads = new LiveReads();
    await reads.run('k', async () => 1);
    await reads.run('k', () => Promise.reject(new ApiError('internal', 'disk full')));
    expect(reads.get('k')).toMatchObject({ data: 1, fresh: false, error: { code: 'internal', message: 'disk full' } });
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
