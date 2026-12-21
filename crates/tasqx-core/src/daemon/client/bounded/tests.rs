//! A half whose peer has closed.

use super::*;

/// A half whose peer has closed, as macOS shows it: `setsockopt` answers
/// `EINVAL`, while the bytes the peer sent first are still there to read.
struct Closed<R>(R);

impl<R> SocketTimeout for Closed<R> {
    fn set_socket_timeout(&self, _: Option<Duration>) -> io::Result<bool> {
        Err(io::Error::from(io::ErrorKind::InvalidInput))
    }
}

impl<R: Read> Read for Closed<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

/// #163: with the refusal in its socket, the client on macOS answered
/// `InvalidInput`, because it could not set a timeout on the closed socket.
#[test]
fn bytes_a_closed_peer_left_are_read_though_no_timeout_can_be_set() {
    let mut half = Bounded::new(Closed(&b"refusal"[..]));
    half.deadline = Some(Instant::now() + Duration::from_secs(60));
    let mut got = String::new();
    half.read_to_string(&mut got)
        .expect("the bytes are there to read");
    assert_eq!(got, "refusal");
}
