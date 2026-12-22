//! The copy that is on a remote, fetched before anything is set up, so that a
//! passphrase can be tried on it (D354).
//!
//! The connector does it with the verbs it has: `configure` and `pull`, in a
//! state folder of this trial's own that goes again. That is only for the
//! connectors tasqx knows to keep nothing elsewhere then. `dir` has no other
//! place. `r2` keeps its secret in the system's keyring, except when the
//! secret is in [`R2_SECRET_ENV`], so a trial gives it there (D199).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use tasqx_core::remote::{self, Connector, Limits, Values};
use tasqx_core::ApiError;

use super::asking::{Remote, DIR, R2};
use super::connector::remote_error;
use super::guided::Dialogue;
use super::io_error;
use super::looking::not_here;
use super::run_loop::{WorkDir, MAX_ATTEMPTS};
use super::seal::{self, OpenError};
use super::setup::configure;

const R2_SECRET_ENV: &str = "TASQX_R2_SECRET_ACCESS_KEY";

/// The most a trial waits for a folder, as setup does for a copy to arrive.
const FOLDER_LIMIT: Duration = Duration::from_secs(60);

/// A trial that takes longer than this is said.
const QUIET: Duration = Duration::from_secs(1);

/// Gets the copy that a remote holds, `None` when it holds none.
pub(super) type Fetch<'a> =
    dyn Fn(&mut Dialogue, &Remote, &Values) -> Result<Option<Vec<u8>>, ApiError> + 'a;

/// The first snapshot on the remote that `values` lead to. The person can stop
/// the wait: reading a file that is only online can block.
pub(super) fn fetch(
    dialogue: &mut Dialogue,
    remote: &Remote,
    values: &Values,
) -> Result<Option<Vec<u8>>, ApiError> {
    // After the names that the attempts of a sync have.
    static NEXT: AtomicU32 = AtomicU32::new(MAX_ATTEMPTS + 1);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let work = WorkDir::new(&std::env::temp_dir(), number)?;
    let overridden = std::env::var_os(R2_SECRET_ENV).is_some_and(|s| !s.is_empty());
    let trial = Trial::new(remote, values, work.path().to_path_buf(), overridden);
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tell.send(trial.run());
    });
    let began = Instant::now();
    let mut answer = None;
    for is_last in [false, true] {
        dialogue.wait(&mut |moment| match told.recv_timeout(moment) {
            Ok(got) => {
                answer = Some(got);
                true
            }
            Err(RecvTimeoutError::Timeout) => !is_last && began.elapsed() >= QUIET,
            Err(RecvTimeoutError::Disconnected) => true,
        })?;
        if let Some(got) = answer {
            return got;
        }
        if !is_last {
            dialogue.note("Reading the copy that is there, to try its passphrase.");
        }
    }
    Err(ApiError::internal("sync: reading the copy stopped halfway"))
}

/// All that a trial needs, to run on a thread of its own.
struct Trial {
    connector: Connector,
    name: String,
    secret_keys: Vec<String>,
    values: Values,
    work: PathBuf,
}

impl Trial {
    /// `overridden`: the person's own environment gives the R2 secret already.
    fn new(remote: &Remote, values: &Values, work: PathBuf, overridden: bool) -> Trial {
        let program = remote.connector.program().to_path_buf();
        let timeout = match remote.name.as_str() {
            DIR => FOLDER_LIMIT,
            _ => remote::TRANSFER_TIMEOUT,
        };
        let mut connector = Connector::new(program, work.join("state")).with_limits(Limits {
            timeout,
            ..Limits::default()
        });
        if let Some((name, value)) = keep_out_of_the_keyring(&remote.name, values, overridden) {
            connector = connector.with_env(name, value);
        }
        Trial {
            connector,
            name: remote.name.clone(),
            secret_keys: remote.secret_keys(),
            values: values.clone(),
            work,
        }
    }

    fn run(&self) -> Result<Option<Vec<u8>>, ApiError> {
        configure(&self.connector, &self.name, &self.secret_keys, &self.values)?;
        let pulled = self.connector.pull(&self.work.join("pull"));
        let snapshots = pulled.map_err(|e| self.not_read(e))?;
        let Some(first) = snapshots.first() else {
            return Ok(None);
        };
        let read = std::fs::read(&first.path);
        read.map(Some)
            .map_err(io_error("cannot read the copy".into()))
    }

    fn not_read(&self, e: remote::Error) -> ApiError {
        let folder = self.values.get("path").filter(|_| self.name == DIR);
        let why = match e {
            remote::Error::Exec(_) => "reading it took too long",
            remote::Error::Failed { .. } => "its snapshot is not whole, or cannot be read",
            _ => return remote_error(e),
        };
        match folder {
            Some(folder) => ApiError::bad_request(not_here(folder.trim().as_ref(), why)),
            None => remote_error(e),
        }
    }
}

/// What a trial adds to the environment of the connector `name`, so that it
/// saves no secret. A secret that is there already does the same, and a
/// different one typed is then the connector's to refuse.
fn keep_out_of_the_keyring<'v>(
    name: &str,
    values: &'v Values,
    overridden: bool,
) -> Option<(&'static str, &'v str)> {
    let secret = values.get("secret_access_key")?.trim();
    (name == R2 && !overridden).then_some((R2_SECRET_ENV, secret))
}

/// Whether `passphrase` opens `copy`. An error when none would.
pub(super) fn opens(passphrase: &str, copy: &[u8]) -> Result<bool, ApiError> {
    match seal::open(passphrase, copy) {
        Ok(_) => Ok(true),
        Err(OpenError::Unauthentic) => Ok(false),
        Err(e) => Err(ApiError::bad_request(format!(
            "sync: the copy that is there cannot be used: {e}. Nothing was changed"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In the keyring it would outlive a trial that was refused.
    #[test]
    fn a_trial_hands_the_r2_secret_over_where_it_is_not_saved() {
        let values = Values::from([("secret_access_key".into(), " s3cret ".into())]);
        let env = |name, overridden| keep_out_of_the_keyring(name, &values, overridden);
        assert_eq!(env(R2, false), Some((R2_SECRET_ENV, "s3cret")));
        assert_eq!(env(R2, true), None);
        assert_eq!(env(DIR, false), None);
    }

    #[test]
    fn a_passphrase_is_wrong_only_for_a_copy_that_another_one_opens() {
        let copy = seal::seal(&seal::SyncKey::cheap("right"), b"tasks").unwrap();
        assert!(opens("right", &copy).unwrap());
        assert!(!opens("wrong", &copy).unwrap());
        let e = opens("right", b"{}").unwrap_err();
        assert!(e.message.contains("not encrypted"), "{e}");
    }
}
