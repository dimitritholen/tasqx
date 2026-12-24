//! Whose pipe a client uses, on pipes of this test's own.

use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::{
    InitializeAcl, InitializeSecurityDescriptor, SetSecurityDescriptorDacl, ACL, ACL_REVISION,
    SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
};
use windows_sys::Win32::Storage::FileSystem::{ReadFile, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Pipes::CreateNamedPipeW;

use super::*;
use crate::daemon::client::connect;
use crate::daemon::socket::bind;
use crate::daemon::tests::client_test_socket;

/// `S-1-5-21-1-2-3-1001`: an ordinary user, of no computer.
fn somebody_else() -> Sid {
    Sid(vec![0x0000_0501, 0x0500_0000, 21, 1, 2, 3, 1001])
}

/// The only instance of the pipe `name`, with these rights or the system's own.
fn pipe(name: &str, rights: *const SECURITY_ATTRIBUTES) -> OwnedHandle {
    let path: Vec<u16> = format!(r"\\.\pipe\{name}")
        .encode_utf16()
        .chain([0])
        .collect();
    let (mode, path) = (PIPE_ACCESS_DUPLEX, path.as_ptr());
    // SAFETY: `path` ends in a zero, and what `rights` points at is the caller's.
    let handle = unsafe { CreateNamedPipeW(path, mode, 0, 1, 512, 512, 0, rights) };
    assert_ne!(handle, INVALID_HANDLE_VALUE);
    // SAFETY: just made, and nobody else's.
    unsafe { OwnedHandle::from_raw_handle(handle) }
}

/// A pipe that nobody may open, as an elevated daemon's is for an ordinary
/// client: an empty list of rights, so that it holds for an elevated test too.
fn pipe_for_nobody(name: &str) -> OwnedHandle {
    // SAFETY: all zeros are valid for both, and the calls fill them in.
    let (mut nobody, mut descriptor): (ACL, SECURITY_DESCRIPTOR) = unsafe { std::mem::zeroed() };
    let sd = (&raw mut descriptor).cast();
    // SAFETY: `sd` and `nobody` are the two above, which outlive the pipe's making.
    let made = unsafe {
        InitializeAcl(&mut nobody, size_of::<ACL>() as u32, ACL_REVISION) != 0
            && InitializeSecurityDescriptor(sd, 1) != 0
            && SetSecurityDescriptorDacl(sd, 1, &nobody, 0) != 0
    };
    assert!(made, "{}", std::io::Error::last_os_error());
    let rights = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };
    pipe(name, &rights)
}

/// The daemon says for which user it runs, so its own user's clients know it.
/// An elevated one would leave the pipe to the group Administrators otherwise;
/// the test runs elevated on CI and not on a developer's computer.
#[test]
fn a_daemons_pipe_is_its_users() {
    let socket = client_test_socket("ours");
    let _listener = bind(&socket).expect("bind");
    let stream = reach(&socket).expect("the pipe of this user");
    let Stream::NamedPipe(pipe) = &stream;
    let me = pipe_owner::current_user().expect("this user");
    assert_eq!(
        pipe_owner::owner_of(pipe.inner().as_handle()).expect("an owner"),
        me
    );
}

/// The whole point: a client that is not the owner's hangs up without a byte.
#[test]
fn a_pipe_of_another_user_is_refused_before_anything_is_sent() {
    let socket = client_test_socket("theirs");
    let server = pipe(&socket, std::ptr::null());
    let refused = reach_as(&socket, &somebody_else()).expect_err("not theirs to use");
    let Unreachable::NotOurs(why) = &refused else {
        panic!("{refused:?}");
    };
    // Whose it is depends on how this test runs: elevated, the pipe is the
    // group Administrators'.
    assert!(why.contains("sent nothing"), "{why}");
    assert!(why.contains(&socket), "{why}");

    let (mut byte, mut read) = ([0u8; 1], 0);
    let none = std::ptr::null_mut();
    // SAFETY: the buffer is one byte, as the call is told.
    let got = unsafe { ReadFile(server.as_raw_handle(), &raw mut byte[0], 1, &mut read, none) };
    let end = std::io::Error::last_os_error().raw_os_error();
    assert_eq!((got, read), (0, 0), "nothing left the client");
    assert_eq!(end, Some(ERROR_BROKEN_PIPE as i32), "the client hung up");
}

#[test]
fn a_pipe_that_may_not_be_opened_is_told_from_no_daemon() {
    let socket = client_test_socket("locked");
    assert_eq!(connect(&socket).err(), Some(Unreachable::NoDaemon));
    let _pipe = pipe_for_nobody(&socket);
    let Some(Unreachable::Locked(why)) = connect(&socket).err() else {
        panic!("a pipe that is there is not no daemon");
    };
    assert!(why.contains("runs as administrator"), "{why}");
}

#[test]
fn a_daemon_says_that_another_program_has_its_name() {
    let socket = client_test_socket("held");
    let _held = pipe_for_nobody(&socket);
    let err = bind(&socket).expect_err("the name is taken");
    let said = err.to_string();
    assert!(
        said.contains("another program already has the pipe"),
        "{said}"
    );
    assert!(
        said.contains(&socket) && said.contains("--socket"),
        "{said}"
    );
    assert_ne!(
        err.raw_os_error(),
        Some(ERROR_ACCESS_DENIED as i32),
        "in words of our own"
    );
}
