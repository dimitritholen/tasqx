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
use super::connector::{remote_error_without, secrets_it_sees, R2_SECRET_ENV};
use super::guided::Dialogue;
use super::io_error;
use super::looking::not_here;
use super::run_loop::MAX_ATTEMPTS;
use super::seal::{self, OpenError};
use super::setup::configure;
use super::two_passphrases::{self, Tried};
use super::work_dir::WorkDir;

/// The most a trial waits for a folder, as setup does for a copy to arrive.
const FOLDER_LIMIT: Duration = Duration::from_secs(60);

/// A trial that takes longer than this is said.
const QUIET: Duration = Duration::from_secs(1);

/// What a remote holds: the snapshot of HEAD, and of each conflict copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Copy {
    pub(super) snapshots: Vec<Sealed>,
    /// Where `dir` keeps them.
    pub(super) folder: Option<PathBuf>,
}

/// One snapshot as it is on the remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Sealed {
    pub(super) version: String,
    pub(super) bytes: Vec<u8>,
}

/// Gets the copy that a remote holds, `None` when it holds none.
pub(super) type Fetch<'a> =
    dyn Fn(&mut Dialogue, &Remote, &Values) -> Result<Option<Copy>, ApiError> + 'a;

/// All snapshots on the remote that `values` lead to. The person can stop
/// the wait: reading a file that is only online can block.
pub(super) fn fetch(
    dialogue: &mut Dialogue,
    remote: &Remote,
    values: &Values,
) -> Result<Option<Copy>, ApiError> {
    // After the names that the attempts of a sync have.
    static NEXT: AtomicU32 = AtomicU32::new(MAX_ATTEMPTS + 1);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let work = WorkDir::new(&std::env::temp_dir(), number)?;
    let env = |name: &str| std::env::var(name).ok();
    let trial = Trial::new(remote, values, work.path().to_path_buf(), &env);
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
    /// What the connector can repeat, and nobody is to see.
    secrets: Vec<String>,
    values: Values,
    work: PathBuf,
}

impl Trial {
    fn new(
        remote: &Remote,
        values: &Values,
        work: PathBuf,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Trial {
        // The person's own environment gives the R2 secret already.
        let overridden = env(R2_SECRET_ENV).is_some_and(|s| !s.is_empty());
        let secret_keys = remote.secret_keys();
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
            secrets: secrets_it_sees(&secret_keys, values, env),
            secret_keys,
            values: values.clone(),
            work,
        }
    }

    fn run(&self) -> Result<Option<Copy>, ApiError> {
        configure(&self.connector, &self.name, &self.secret_keys, &self.values)?;
        let pulled = self.connector.pull(&self.work.join("pull"));
        let pulled = pulled.map_err(|e| self.not_read(e))?;
        let read = |s: remote::Snapshot| -> Result<Sealed, ApiError> {
            let bytes = std::fs::read(&s.path).map_err(io_error("cannot read the copy".into()))?;
            let version = s.version;
            Ok(Sealed { version, bytes })
        };
        let snapshots = pulled
            .into_iter()
            .map(read)
            .collect::<Result<Vec<_>, _>>()?;
        let folder = self.folder().map(PathBuf::from);
        Ok((!snapshots.is_empty()).then_some(Copy { snapshots, folder }))
    }

    fn folder(&self) -> Option<&str> {
        let path = self.values.get("path").filter(|_| self.name == DIR);
        path.map(|path| path.trim())
    }

    fn not_read(&self, e: remote::Error) -> ApiError {
        let why = match e {
            remote::Error::Exec(_) => "reading it took too long",
            remote::Error::Failed { .. } => "its snapshot is not whole, or cannot be read",
            _ => return self.said(e),
        };
        match self.folder() {
            Some(folder) => ApiError::bad_request(not_here(folder.as_ref(), why)),
            None => self.said(e),
        }
    }

    /// What the connector said, without the secrets it was given.
    fn said(&self, e: remote::Error) -> ApiError {
        remote_error_without(e, &self.secrets)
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

/// Whether `passphrase` opens every snapshot of `copy`: a sync merges them all,
/// and stops at one that it cannot open. An error when no passphrase does.
pub(super) fn opens(passphrase: &str, copy: &Copy) -> Result<bool, ApiError> {
    let mut tried = Vec::new();
    for Sealed { version, bytes } in &copy.snapshots {
        let opens = match seal::open(passphrase, bytes) {
            Ok(_) => true,
            Err(OpenError::Unauthentic) => false,
            Err(e) => {
                return Err(ApiError::bad_request(format!(
                    "sync: the copy that is there cannot be used: {e}. Nothing was changed"
                )))
            }
        };
        let version = version.clone();
        tried.push(Tried { version, opens });
    }
    let all = tried.iter().all(|t| t.opens);
    if all || !tried.iter().any(|t| t.opens) {
        return Ok(all);
    }
    let folder = copy.folder.as_deref();
    let why = folder.and_then(|folder| two_passphrases::way_out(folder, &tried));
    let why = why.unwrap_or_else(|| {
        "this passphrase opens only some of the snapshots that are there. The others have \
         another passphrase, or are damaged"
            .into()
    });
    Err(ApiError::bad_request(format!(
        "sync: nothing was changed: {why}"
    )))
}

#[cfg(test)]
mod tests {
    use super::super::asking::tests::unused;
    use super::super::tests::scratch;
    use super::*;

    use crate::config_cmd::tests::workspace_connector;

    fn snapshot(passphrase: &str) -> Sealed {
        Sealed {
            version: format!("of {passphrase}"),
            bytes: seal::seal(&seal::SyncKey::cheap(passphrase), b"tasks").unwrap(),
        }
    }

    /// `dir` names its folder in what it says of a pull that failed, so here
    /// the folder is the secret.
    #[test]
    fn what_a_connector_says_of_a_failed_pull_loses_the_secrets_it_was_given() {
        let root = scratch("trial-s3cret-folder");
        std::fs::write(root.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let Some(program) = workspace_connector("tasqx-remote-dir") else {
            return;
        };
        let secret = root.display().to_string();
        let said = |given: &str, inherited: Option<&str>| {
            let mut remote = unused("other");
            remote.connector = Connector::new(program.clone(), "unused".into());
            remote.description.fields = vec![remote::Field {
                key: "token".into(),
                label: "Token".into(),
                secret: true,
                help: String::new(),
                help_url: None,
            }];
            let env = |name: &str| (name == R2_SECRET_ENV).then(|| inherited.map(String::from))?;
            let values = Values::from([("token".into(), given.into())]);
            let mut trial = Trial::new(&remote, &values, scratch("trial-work"), &env);
            trial.values = Values::from([("path".into(), secret.clone())]);
            trial.run().unwrap_err().message
        };
        let open = said("", None);
        assert!(open.contains("s3cret"), "it is not repeated: {open}");
        for said in [said(&secret, None), said("", Some(&secret))] {
            assert!(said.contains("HEAD does not hold"), "{said}");
            assert!(!said.contains("s3cret"), "{said}");
        }
    }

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
        let copy = |of: &[&str]| Copy {
            snapshots: of.iter().map(|p| snapshot(p)).collect(),
            folder: None,
        };
        let right = copy(&["right", "right"]);
        assert!(opens("right", &right).unwrap());
        assert!(!opens("wrong", &right).unwrap());
        let mixed = opens("right", &copy(&["right", "other"])).unwrap_err();
        assert!(mixed.message.contains("only some of"), "{mixed}");
        assert!(mixed.message.contains("nothing was changed"), "{mixed}");
        let mut in_a_folder = copy(&["right", "other"]);
        in_a_folder.folder = Some(scratch("trial-mixed"));
        let mixed = opens("right", &in_a_folder).unwrap_err();
        assert!(mixed.message.contains("set up apart"), "{mixed}");
        let mut plain = copy(&["right"]);
        plain.snapshots[0].bytes = b"{}".to_vec();
        let e = opens("right", &plain).unwrap_err();
        assert!(e.message.contains("not encrypted"), "{e}");
    }
}
