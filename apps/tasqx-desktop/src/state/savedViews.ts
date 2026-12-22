import { emptyViews, loadViews, parseViews } from './graphViews';
import type { ViewsChange, ViewsFile, ViewsStorage } from './graphViews';

/** The views on offer, and what the reader must know of their file. */
export interface SavedViewsState {
  views: ViewsFile;
  notice: string | null;
}

const said = (err: unknown): string => (err instanceof Error ? err.message : String(err));

/**
 * The saved views as this window has them (D350): what the file held when it
 * was last read or written, one read or write at a time, so that the last save
 * stays. It outlives the screen. What a save finds after the reader left is
 * there when they come back, and a backup is named until they dismiss it.
 */
export class SavedViews {
  private state: SavedViewsState = { views: emptyViews(), notice: null };
  /** Where bad files went. */
  private moved: string[] = [];
  /** How the last read failed, and the last change went. */
  private unread: string | null = null;
  private changed: string | null = null;
  private turn: Promise<unknown> = Promise.resolve();
  private readonly listeners = new Set<() => void>();

  constructor(private readonly storage: ViewsStorage) {}

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  readonly get = (): SavedViewsState => this.state;

  readonly dismiss = (): void => {
    [this.moved, this.unread, this.changed] = [[], null, null];
    this.show();
  };

  /** Read the file, after the writes before it. */
  read(): Promise<void> {
    return this.inTurn(async () => {
      try {
        await this.load();
      } catch (err) {
        this.unread = `Saved graph views could not be read: ${said(err)}`;
        this.show();
      }
    });
  }

  /**
   * Change the file, a bad one moved aside first. `message` says what was done
   * once it is. Resolves to what the file holds then, other windows' views
   * included, or null when it was not written: the views on offer are then
   * those it was read with just before.
   */
  readonly change = (change: ViewsChange, message: string | null = null): Promise<ViewsFile | null> =>
    this.inTurn(async () => {
      try {
        await this.load();
        const parsed = parseViews(await this.storage.change(change));
        if (!parsed.ok) throw new Error(parsed.reason);
        this.changed = message;
        this.show(parsed.file);
        return parsed.file;
      } catch (err) {
        this.changed = `Saved graph views could not be written: ${said(err)}`;
        this.show();
        return null;
      }
    });

  /** What the file holds, shown at once: a file moved aside is known whatever comes after it. */
  private async load(): Promise<void> {
    const { file, notice } = await loadViews(this.storage);
    if (notice !== null) this.moved.push(notice);
    this.unread = null;
    this.show(file);
  }

  private show(views = this.state.views): void {
    const news = [...this.moved, this.unread, this.changed].filter((text) => text !== null);
    this.state = { views, notice: news.length === 0 ? null : news.join(' ') };
    for (const listener of [...this.listeners]) listener();
  }

  private inTurn<T>(run: () => Promise<T>): Promise<T> {
    const next = this.turn.then(run);
    this.turn = next;
    return next;
  }
}

const opened = new WeakMap<ViewsStorage, SavedViews>();

/** The one `SavedViews` of a file. */
export function savedViews(storage: ViewsStorage): SavedViews {
  const views = opened.get(storage) ?? new SavedViews(storage);
  opened.set(storage, views);
  return views;
}
