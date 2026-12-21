//! An accept error the loop cannot go on from.

use super::*;

#[test]
fn non_would_block_accept_errors_are_contextual_fatal_errors() {
    let source = io::Error::new(io::ErrorKind::ConnectionAborted, "listener broke");
    let fatal = accept_failure(source);
    assert_eq!(fatal.kind(), io::ErrorKind::ConnectionAborted);
    assert!(fatal.to_string().contains("listener accept failed"));
}
