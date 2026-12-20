//! A one-entry cache for what a frame would otherwise rebuild on every draw
//! (#36): `pick`'s card, column fit and summary, the memory browser's wrap.
//! A screen asks for the same thing several times per frame and again on
//! every key, and the answer only changes when its key does.

use std::cell::RefCell;
use std::rc::Rc;

/// The last value built, and the key it was built for.
pub(crate) struct Memo<K, V>(RefCell<Option<(K, Rc<V>)>>);

impl<K, V> Default for Memo<K, V> {
    fn default() -> Self {
        Memo(RefCell::new(None))
    }
}

impl<K: PartialEq, V> Memo<K, V> {
    /// The value for `key`: the one kept when the key is the same, else
    /// `build`'s, which is kept in its place.
    pub(crate) fn get(&self, key: K, build: impl FnOnce() -> V) -> Rc<V> {
        if let Some((have, value)) = &*self.0.borrow() {
            if *have == key {
                return Rc::clone(value);
            }
        }
        let value = Rc::new(build());
        *self.0.borrow_mut() = Some((key, Rc::clone(&value)));
        value
    }

    /// Forget the kept value: what it was built from has been read again.
    pub(crate) fn clear(&self) {
        self.0.borrow_mut().take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_built_once_per_key_and_again_after_a_clear() {
        let memo: Memo<u8, String> = Memo::default();
        let mut builds = 0;
        let mut get = |k: u8| {
            memo.get(k, || {
                builds += 1;
                format!("v{k}")
            })
        };
        let first = get(1);
        assert!(Rc::ptr_eq(&first, &get(1)));
        assert_eq!(*get(2), "v2");
        assert_eq!(*get(1), "v1");
        drop(get);
        assert_eq!(builds, 3);
        memo.clear();
        let mut rebuilt = false;
        memo.get(1, || {
            rebuilt = true;
            String::new()
        });
        assert!(rebuilt, "a clear kept the old value");
    }
}
