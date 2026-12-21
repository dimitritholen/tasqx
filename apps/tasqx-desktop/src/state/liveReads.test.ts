import { ApiError } from '../api/envelope';
import { LiveReads } from './liveReads';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((yes, no) => ([resolve, reject] = [yes, no]));
  return { promise, resolve, reject };
}

describe('LiveReads', () => {
  it('has one read in flight per key and one waiting behind it, whatever comes in between', async () => {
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
    expect(reads.get('k')).toEqual({ data: 2, loading: false, error: null });
  });

  it('a read whose screen has gone lands nowhere, and does not hold up the next one', async () => {
    const reads = new LiveReads();
    const old = deferred<number>();
    const first = reads.run('k', () => old.promise);
    reads.drop('k');
    await reads.run('k', async () => 2);
    old.resolve(1);
    await first;
    expect(reads.get('k').data).toBe(2);
  });

  it('marks what it holds as from an earlier visit once the screen left, until a new answer lands', async () => {
    const reads = new LiveReads();
    await reads.run('k', async () => 1);
    expect(reads.get('k').left).toBeUndefined();
    reads.drop('k');
    expect(reads.get('k')).toMatchObject({ data: 1, left: true });
    await reads.run('k', () => Promise.reject(new ApiError('internal', 'disk full')));
    expect(reads.get('k').left).toBe(true);
    await reads.run('k', async () => 2);
    expect(reads.get('k').left).toBeUndefined();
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
