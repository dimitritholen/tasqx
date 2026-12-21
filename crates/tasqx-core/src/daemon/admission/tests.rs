//! The client limit holds, and a permit that is dropped frees a slot.

use super::*;

#[test]
fn admission_never_exceeds_its_limit_and_release_reopens_a_slot() {
    let admission = Arc::new(Admission::new(2));
    let first = admission.try_acquire().expect("first slot");
    let second = admission.try_acquire().expect("second slot");
    assert!(
        admission.try_acquire().is_none(),
        "the third client must be refused"
    );
    assert_eq!(admission.active(), 2);

    drop(first);
    let replacement = admission.try_acquire().expect("released slot is reusable");
    assert_eq!(admission.active(), 2);
    drop((second, replacement));
    assert_eq!(admission.active(), 0);
}
