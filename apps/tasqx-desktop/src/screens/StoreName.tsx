import { useId } from 'react';

import { shortStore, storeOf, wentTo } from '../state/draftOwner';
import type { Went } from '../state/draftOwner';

/** A store that is not the one open, by its folder and file; its whole path shows under the pointer and on focus (D348). */
function StoreName({ store, short = shortStore(store) }: { store: string; short?: string }) {
  const id = useId();
  if (short === store) return store;
  return (
    <>
      <span className="store-name" tabIndex={0} aria-describedby={id}>
        {short}
      </span>
      <span className="store-path mono" role="tooltip" id={id}>
        {store}
      </span>
    </>
  );
}

/** `typed for tasqx/tasks.db`. `names` is what to call the stores where more than one is named. */
export function WentTo({ went, label, names }: { went: Went; label: string; names?: Map<string, string> }) {
  const store = storeOf(label);
  if (store === null) return wentTo(went, label);
  return (
    <>
      {went} <StoreName store={store} short={names?.get(store)} />
    </>
  );
}
