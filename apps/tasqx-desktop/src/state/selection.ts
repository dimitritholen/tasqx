import type { TaskRow } from '../api/types';

/**
 * Several tasks selected in the list, to change in one step (D397). One
 * selected task is the open one, which the address holds; this is empty then.
 */

/** What is known of a selected task: enough to name it, and to refuse a change of what the reader has not seen. */
export type Picked = Pick<TaskRow, 'id' | 'short_id' | 'title' | '_rev'>;
export type BulkMethod = 'task.done' | 'task.cancel';

export interface Several {
  /** None, or at least two. */
  rows: Picked[];
  ids: ReadonlySet<string>;
  /** What the reader is asked to say yes to. */
  asking: BulkMethod | null;
}

const NONE: Several = { rows: [], ids: new Set(), asking: null };

export class Selection {
  private now = NONE;
  /** Where Shift stretches from, and what was selected when that row was chosen. */
  private from: { id: string; base: Picked[] } | null = null;
  /** Bumped by every choice: a "select all" that is overtaken lands nowhere. */
  private choice = 0;
  /** The number of the open task, as the last choice left it. */
  private open: number | null = null;
  private readonly listeners = new Set<() => void>();

  readonly get = (): Several => this.now;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /**
   * `shortId` is the open task now. The address follows a choice later, maybe
   * after the next one: only a task opened by something else ends the selection.
   */
  opened(shortId: number | null): void {
    if (shortId !== this.open) this.clear(shortId);
  }

  /** Back to one task, `open`, or to none. */
  clear(open = this.open): void {
    this.open = open;
    this.choice += 1;
    this.from = null;
    this.put(NONE);
  }

  /** Add `row` or take it out. Each choice starts from `open` while nothing else is selected, and answers what is selected now. */
  toggle(row: Picked, open: Picked[]): Picked[] {
    const was = this.selected(open);
    const rows = was.some(({ id }) => id === row.id) ? was.filter(({ id }) => id !== row.id) : [...was, row];
    this.from = { id: row.id, base: rows };
    return this.choose(rows);
  }

  /** Select from the row chosen last up to the one `at`, of `page` as it is shown. What was selected before that row was chosen stays. */
  stretch(page: Picked[], at: number, open: Picked[]): Picked[] {
    const { id, base } = this.from ?? { id: open[0]?.id, base: open };
    const start = page.findIndex((row) => row.id === id);
    // Chosen on another page, or gone: this row is the first of a new range.
    const from = start < 0 ? at : start;
    this.from = start < 0 ? { id: page[at]!.id, base: this.selected(open) } : { id: id!, base };
    const range = page.slice(Math.min(from, at), Math.max(from, at) + 1);
    const inRange = new Set(range.map((row) => row.id));
    return this.choose([...this.from.base.filter((row) => !inRange.has(row.id)), ...range]);
  }

  /** Select what `read` brings, unless something else was chosen by then: null. */
  async all(read: () => Promise<Picked[]>): Promise<Picked[] | null> {
    const mine = (this.choice += 1);
    const rows = await read();
    if (mine !== this.choice) return null;
    this.from = null;
    return this.choose(rows);
  }

  /** Keep only what is in `listed`, in its newest copy: the answer can be older than what is held. */
  keep(listed: Picked[]): Picked[] {
    const found = new Map(listed.map((row) => [row.id, row]));
    const kept = (rows: Picked[]) =>
      rows.flatMap((row) => {
        const read = found.get(row.id);
        return read === undefined ? [] : [read._rev < row._rev ? row : read];
      });
    if (this.from !== null) this.from = { ...this.from, base: kept(this.from.base) };
    return this.hold(kept(this.now.rows), this.now.asking);
  }

  /** Take one task out from within the question, which then is about the rest. */
  drop(id: string): void {
    this.keep(this.now.rows.filter((row) => row.id !== id));
  }

  ask(asking: BulkMethod | null): void {
    if (this.now.rows.length > 0 && this.now.asking !== asking) this.put({ ...this.now, asking });
  }

  private selected(open: Picked[]): Picked[] {
    return this.now.rows.length > 0 ? this.now.rows : open;
  }

  /** A question was about the tasks selected before, so it goes. */
  private choose(rows: Picked[]): Picked[] {
    this.choice += 1;
    return this.hold(rows, null);
  }

  private hold(rows: Picked[], asking: BulkMethod | null): Picked[] {
    this.put(rows.length < 2 ? NONE : { rows, ids: new Set(rows.map(({ id }) => id)), asking });
    return rows;
  }

  private put(now: Several): void {
    if (now === this.now) return;
    this.now = now;
    for (const listener of [...this.listeners]) listener();
  }
}
