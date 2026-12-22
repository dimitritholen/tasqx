import { useId } from 'react';

import { shortStore } from '../state/draftOwner';

/** A store that is not the one open, by its folder and file; its whole path shows under the pointer and on focus (D348). */
export function StoreName({ store }: { store: string }) {
  const id = useId();
  const short = shortStore(store);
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
