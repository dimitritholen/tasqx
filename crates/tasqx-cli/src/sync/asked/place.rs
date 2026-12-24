//! Where a question leads: the connector, its settings, and for a folder that it
//! can hold the copy.

use std::path::{Path, PathBuf};

use tasqx_core::remote::{is_valid_name, Description, Values};
use tasqx_core::ApiError;

use super::question::To;
use crate::sync::answers::collect_values;
use crate::sync::asking::{Asking, Remote, DIR, R2};
use crate::sync::cloud_folders::Machine;
use crate::sync::copy_folder::{Made, Stopped};
use crate::sync::guided::{whole_folder, Dialogue};
use crate::sync::looking::prepare;

pub(super) struct Place {
    pub(super) remote: Remote,
    pub(super) values: Values,
    /// The folder, when it was made for this.
    pub(super) made: Option<Made>,
}

/// How a path is meant.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PathIs {
    /// As a person typed it: tasqx says which folder that is.
    Typed,
    /// This very folder, which a look has answered.
    Agreed,
}

impl Place {
    pub(super) fn of(
        asking: &Asking,
        dialogue: &mut Dialogue,
        to: &To,
        path: PathIs,
    ) -> Result<Place, ApiError> {
        let (remote, given) = match (&to.code, &to.connector) {
            (Some(code), None) if to.values.is_empty() => asking.of_a_code(code)?,
            (None, Some(name)) => (ours(asking, name)?, to.values.clone()),
            _ => {
                return Err(ApiError::bad_request(
                    "sync setup: name a connector with its settings, or give a join code",
                ))
            }
        };
        let mut values = all_of(asking, &remote, given, &to.secrets)?;
        let mut made = None;
        if remote.name == DIR {
            let folder = folder(&values["path"], path)?;
            let (path, new) = prepare(dialogue, &folder).map_err(|stopped| match stopped {
                Stopped::Cancelled(e) => e,
                Stopped::Refused(why) => ApiError::bad_request(format!("sync: {why}")),
            })?;
            values.insert("path".into(), path);
            made = Some(new);
        }
        Ok(Place {
            remote,
            values,
            made,
        })
    }

    /// The folder, for the save that comes after this look.
    pub(super) fn path(&self) -> Option<&str> {
        let path = self.values.get("path").filter(|_| self.remote.name == DIR);
        path.map(String::as_str)
    }
}

/// The connector `name`, when tasqx can look at its place before it is set up,
/// and knows which of its words are secret (D379).
fn ours(asking: &Asking, name: &str) -> Result<Remote, ApiError> {
    if [DIR, R2].contains(&name) {
        return asking.remote(name);
    }
    let name = if is_valid_name(name) {
        name
    } else {
        "<connector>"
    };
    Err(ApiError::bad_request(format!(
        "sync: tasqx cannot look at the place of another connector than `dir` and `r2` before it \
         is set up. Set this one up in a terminal: `tasqx sync setup {name}`"
    )))
}

/// All settings of `remote`: those `given`, and its secret ones from the
/// question, through the environment that `asking` was made with.
fn all_of(
    asking: &Asking,
    remote: &Remote,
    given: Values,
    secrets: &Values,
) -> Result<Values, ApiError> {
    let Description { fields, .. } = &remote.description;
    for field in fields {
        let (from, other) = match field.secret {
            true => (secrets, &given),
            false => (&given, secrets),
        };
        // `collect_values` says both for a script, which has no such places.
        if other.contains_key(&field.key) || !from.contains_key(&field.key) {
            return Err(ApiError::bad_request(format!(
                "sync setup: {} is missing. Nothing was changed",
                crate::render::san(&field.label)
            )));
        }
    }
    collect_values(&remote.name, fields, given, asking.env, None)
}

fn folder(path: &str, how: PathIs) -> Result<PathBuf, ApiError> {
    if how == PathIs::Agreed {
        // Read once more, it could lead elsewhere than the person saw.
        let path = Path::new(path);
        return path.is_absolute().then(|| path.into()).ok_or_else(|| {
            ApiError::bad_request(
                "sync setup: a save needs the whole `path` that the look before it answered. \
                 Nothing was changed",
            )
        });
    }
    let env = |key: &str| std::env::var_os(key);
    let machine = Machine {
        os: Machine::this_os(),
        env: &env,
    };
    let folder = whole_folder(path, machine.home().as_deref());
    folder.map_err(|why| ApiError::bad_request(format!("sync: {why}")))
}
