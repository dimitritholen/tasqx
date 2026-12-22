/**
 * The rule for answers that come out of turn (D350): an answer is shown only
 * when no read that left after it was answered before it. A read is numbered
 * when it leaves, and an event during one, the first included, sends a later
 * one instead of being skipped. So nothing older ever lands on something newer.
 *
 * Reads that go one at a time (`LiveReads`, `OpenGraph`'s read of the whole)
 * keep it by that. A list whose question changes (`task.list`,
 * `memory.search`, `note.list`) is stricter: only its newest read lands, as an
 * older one answers another question (D307).
 */
export class ReadOrder {
  private sent = 0;
  private landed = 0;
  private dropped = 0;

  /** A read leaves; the result names it. */
  begin(): number {
    return (this.sent += 1);
  }

  /** Whether a later read has landed, or all until now were dropped. */
  isOvertaken(read: number): boolean {
    return read < this.landed;
  }

  /** Whether what `read` was of is gone. Then its end says nothing, where that of an overtaken one may still count. */
  isDropped(read: number): boolean {
    return read < this.dropped;
  }

  /** The answer to `read` is here: whether to show it. If so, every read before it is overtaken. */
  land(read: number): boolean {
    if (this.isOvertaken(read)) return false;
    this.landed = read;
    return true;
  }

  /** Something else is asked for: no read on its way lands. */
  drop(): void {
    this.landed = this.dropped = this.begin();
  }
}
