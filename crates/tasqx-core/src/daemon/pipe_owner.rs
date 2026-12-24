//! Whose the daemon's named pipe is (Windows, D383).
//!
//! Every user of a computer shares one space of pipe names, and who makes
//! `tasqx-default` first gets what the clients send. So a client looks who owns
//! the pipe before it writes a byte. Windows lets nobody but an administrator
//! name another user as the owner, so the owner cannot be forged.
//!
//! The desktop host is a workspace of its own and compiles this same file
//! (`#[path]` in `apps/tasqx-desktop/src-tauri/src/lib.rs`): there is one check
//! for all clients. It uses nothing of the crate it is in.

use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};

use windows_sys::Win32::Security::{
    GetKernelObjectSecurity, GetLengthSid, GetSecurityDescriptorOwner, GetTokenInformation,
    TokenUser, OWNER_SECURITY_INFORMATION, PSID, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// `S-1-5-32-544`, the group Administrators. It owns what an elevated program
/// makes without saying for whom.
const ADMINISTRATORS: [u32; 4] = [0x0000_0201, 0x0500_0000, 32, 544];

/// Room for one SID, at most 68 bytes, and the structure in front of it.
type Buffer = [u64; 16];

/// A user or a group, in the words Windows keeps it in: its length is always a
/// multiple of four bytes, and two are the same when their bytes are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sid(pub(crate) Vec<u32>);

impl Sid {
    /// # Safety
    /// `sid` points at a valid SID.
    unsafe fn copy(sid: PSID) -> Sid {
        // SAFETY: the caller vouches for `sid`, and the copy is of its length.
        unsafe {
            let bytes = GetLengthSid(sid) as usize;
            let mut words = vec![0u32; bytes.div_ceil(4)];
            std::ptr::copy_nonoverlapping(sid.cast::<u8>(), words.as_mut_ptr().cast(), bytes);
            Sid(words)
        }
    }
}

/// The user this program runs as, the same one with and without elevation.
pub(crate) fn current_user() -> io::Result<Sid> {
    let mut token = std::ptr::null_mut();
    // SAFETY: `token` receives a handle that is ours to close.
    let token = unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(token)
    };
    let mut buffer: Buffer = [0; 16];
    let (size, mut used) = (size_of::<Buffer>() as u32, 0);
    let into = buffer.as_mut_ptr();
    // SAFETY: the call writes at most `size` bytes, and on success they hold a
    // TOKEN_USER whose SID lies in the same buffer.
    unsafe {
        let token = token.as_raw_handle();
        if GetTokenInformation(token, TokenUser, into.cast(), size, &mut used) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Sid::copy((*into.cast::<TOKEN_USER>()).User.Sid))
    }
}

pub(crate) fn owner_of(pipe: BorrowedHandle<'_>) -> io::Result<Sid> {
    let mut buffer: Buffer = [0; 16];
    let (size, mut used) = (size_of::<Buffer>() as u32, 0);
    let into = buffer.as_mut_ptr().cast();
    let (mut owner, mut defaulted) = (std::ptr::null_mut(), 0);
    // SAFETY: the first call writes at most `size` bytes, a security descriptor
    // on success; the second points `owner` into it, and it is copied from there.
    unsafe {
        let asked = OWNER_SECURITY_INFORMATION;
        if GetKernelObjectSecurity(pipe.as_raw_handle(), asked, into, size, &mut used) == 0
            || GetSecurityDescriptorOwner(into, &mut owner, &mut defaulted) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if owner.is_null() {
            return Err(io::Error::other("it has no owner"));
        }
        Ok(Sid::copy(owner))
    }
}

/// Refuse the pipe `name` unless `me` owns it. The error is what to tell the
/// person: whose it is, that nothing was sent, and what to do.
pub(crate) fn check(pipe: BorrowedHandle<'_>, me: &Sid, name: &str) -> Result<(), String> {
    match owner_of(pipe) {
        Ok(owner) => judge(&owner, me, name),
        Err(e) => Err(format!(
            "tasqx cannot see who made the pipe `{name}` ({e}), so it sent nothing to it"
        )),
    }
}

fn judge(owner: &Sid, me: &Sid, name: &str) -> Result<(), String> {
    if owner == me {
        return Ok(());
    }
    if owner.0 == ADMINISTRATORS {
        return Err(format!(
            "the pipe `{name}` was made by a program that runs as administrator and does not \
             say for which user, so tasqx sent nothing to it. If that is your own daemon, it is \
             of an older tasqx: stop it and start it again with this version"
        ));
    }
    Err(format!(
        "the pipe `{name}` belongs to another user of this computer, so tasqx sent nothing to \
         it. Choose a name of your own: set TASQX_SOCK to it, for `tasqx daemon` too"
    ))
}

/// What to tell the person when Windows refuses to open the pipe `name`.
pub(crate) fn locked(name: &str) -> String {
    format!(
        "the pipe `{name}` is there, but Windows does not let you open it, so tasqx sent nothing \
         to it. If that is your own daemon, it runs as administrator: stop it and start it in an \
         ordinary terminal. If not, it belongs to another user: set TASQX_SOCK to a name of your \
         own, for `tasqx daemon` too"
    )
}

// Inline: a file beside this one would be looked for in another folder by the
// desktop host.
#[cfg(test)]
mod tests {
    use super::*;

    /// An ordinary user: `S-1-5-21-1-2-3-<number>`.
    fn user(number: u32) -> Sid {
        Sid(vec![0x0000_0501, 0x0500_0000, 21, 1, 2, 3, number])
    }

    #[test]
    fn only_the_same_user_is_let_through() {
        assert_eq!(judge(&user(1001), &user(1001), "p"), Ok(()));
        let other = judge(&user(1002), &user(1001), "p").unwrap_err();
        assert!(other.contains("belongs to another user"), "{other}");
    }

    /// The group is not a user: another administrator is in it too.
    #[test]
    fn the_group_administrators_is_refused_with_what_to_do() {
        let group = Sid(ADMINISTRATORS.to_vec());
        let why = judge(&group, &user(1001), "p").unwrap_err();
        assert!(why.contains("runs as administrator"), "{why}");
        assert!(why.contains("start it again"), "{why}");
    }

    #[test]
    fn this_user_is_a_user_and_not_a_group() {
        let me = current_user().expect("this user");
        assert_eq!(me, current_user().expect("this user"));
        assert_ne!(me.0, ADMINISTRATORS);
        // The second byte counts the parts after the first eight bytes.
        assert_eq!(me.0.len(), 2 + me.0[0].to_le_bytes()[1] as usize);
    }
}
