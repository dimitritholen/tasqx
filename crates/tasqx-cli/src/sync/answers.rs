//! The answers `sync setup` hands on: each from `--set`, its environment
//! variable or the prompt.

use tasqx_core::remote;
use tasqx_core::ApiError;

/// What the name of each such variable begins with.
pub(super) const SECRET_ENV_PREFIX: &str = "TASQX_SYNC_";

/// The environment variable a secret field can be given in, off a terminal:
/// `TASQX_SYNC_<KEY>`, the key upper-cased with anything but a letter or a
/// digit made `_`. Read once by `sync setup`, handed to `configure`, never
/// stored by tasqx.
pub(super) fn secret_env(key: &str) -> String {
    let key: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("{SECRET_ENV_PREFIX}{key}")
}

/// Where `sync setup` reads the sync passphrase off a terminal.
pub(super) const PASSPHRASE_ENV: &str = "TASQX_SYNC_PASSPHRASE";

/// Under this many characters `sync setup` warns, and still takes it.
pub(super) const ADVISED_PASSPHRASE_CHARS: usize = 12;

/// How the passphrase is asked for on the terminal: twice, neither echoed.
pub(super) type AskTwice<'a> = dyn Fn() -> Result<(String, String), ApiError> + 'a;

/// The passphrase never comes from `--set`, for the reason a secret field
/// does not: argv lands in shell history and in `ps`.
pub(super) fn refuse_passphrase_in_set(given: &remote::Values) -> Result<(), ApiError> {
    if given.contains_key("passphrase") {
        return Err(ApiError::bad_request(format!(
            "the sync passphrase is never taken from --set, which would leave it in your shell \
             history and in `ps`: run `tasqx sync setup` on a terminal to be asked for it with \
             the prompt, which does not echo, or put it in the environment variable \
             {PASSPHRASE_ENV}"
        )));
    }
    Ok(())
}

/// The sync passphrase: [`PASSPHRASE_ENV`] when set, else asked twice on a
/// terminal. Refused when empty, or when the two answers differ.
pub(super) fn collect_passphrase(
    env: &dyn Fn(&str) -> Option<String>,
    ask: Option<&AskTwice>,
) -> Result<String, ApiError> {
    let passphrase = match (env(PASSPHRASE_ENV), ask) {
        (Some(p), _) => p,
        (None, Some(ask)) => {
            let (first, again) = ask()?;
            if first != again {
                return Err(ApiError::bad_request(
                    "the two passphrases differ; nothing was set up",
                ));
            }
            first
        }
        (None, None) => {
            return Err(ApiError::bad_request(format!(
                "sync needs a passphrase to encrypt this store's snapshots, and stdin is not a \
                 terminal to ask on: put it in the environment variable {PASSPHRASE_ENV}"
            )))
        }
    };
    if passphrase.is_empty() {
        return Err(ApiError::bad_request(
            "the sync passphrase is empty; every snapshot is encrypted with it, so it must \
             have at least one character (and should have many)",
        ));
    }
    Ok(passphrase)
}

/// How a field is asked for on the terminal.
pub(super) type Ask = dyn Fn(&remote::Field) -> Result<String, ApiError>;

/// The answers to hand `configure`, from `--set`, a secret's env var, and —
/// when `ask` is given, on a terminal — the prompt.
///
/// A secret field is refused in `--set`: argv lands in shell history and in
/// `ps`, where a token must never be. Its two ways in are the no-echo prompt
/// and [`secret_env`].
pub(super) fn collect_values(
    name: &str,
    fields: &[remote::Field],
    mut given: remote::Values,
    env: &dyn Fn(&str) -> Option<String>,
    ask: Option<&Ask>,
) -> Result<remote::Values, ApiError> {
    check_given(name, fields, &given)?;
    for f in fields.iter().filter(|f| f.secret) {
        if let Some(v) = env(&secret_env(&f.key)) {
            given.insert(f.key.clone(), v);
        }
    }
    let missing: Vec<&remote::Field> = fields
        .iter()
        .filter(|f| !given.contains_key(&f.key))
        .collect();
    if missing.is_empty() {
        return Ok(given);
    }
    let Some(ask) = ask else {
        let named: Vec<String> = missing
            .iter()
            .map(|f| format!("{} ({})", f.key, f.label))
            .collect();
        let ways: Vec<String> = missing
            .iter()
            .map(|f| {
                if f.secret {
                    format!("{}=<value> in the environment", secret_env(&f.key))
                } else {
                    format!("--set {}=<value>", f.key)
                }
            })
            .collect();
        return Err(ApiError::bad_request(format!(
            "{name} needs {} and stdin is not a terminal to ask on: pass {}",
            named.join(", "),
            ways.join(", ")
        )));
    };
    for field in missing {
        let value = ask(field)?;
        given.insert(field.key.clone(), value);
    }
    Ok(given)
}

/// Refuse settings that are not the connector's, and a secret among them.
pub(super) fn check_given(
    name: &str,
    fields: &[remote::Field],
    given: &remote::Values,
) -> Result<(), ApiError> {
    let keys: Vec<&str> = fields.iter().map(|f| f.key.as_str()).collect();
    if let Some(unknown) = given.keys().find(|k| !keys.contains(&k.as_str())) {
        return Err(ApiError::bad_request(format!(
            "{name} has no setting {unknown:?}; it asks for: {}",
            keys.join(", ")
        )));
    }
    if let Some(f) = fields
        .iter()
        .find(|f| f.secret && given.contains_key(&f.key))
    {
        return Err(ApiError::bad_request(format!(
            "{} ({}) is secret, and --set would leave it in your shell history and in `ps`: \
             run `tasqx sync setup {name}` on a terminal to be asked for it with the prompt, \
             which does not echo, or put it in the environment variable {}",
            f.key,
            f.label,
            secret_env(&f.key)
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(key: &str, secret: bool) -> remote::Field {
        remote::Field {
            key: key.into(),
            label: key.to_uppercase(),
            secret,
            help: String::new(),
            help_url: None,
        }
    }

    fn given(pairs: &[(&str, &str)]) -> remote::Values {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn the_passphrase_comes_from_its_env_var_or_the_prompt_never_set() {
        let env = |k: &str| (k == "TASQX_SYNC_PASSPHRASE").then(|| "from env".to_string());
        assert_eq!(collect_passphrase(&env, None).unwrap(), "from env");

        let err = refuse_passphrase_in_set(&given(&[("passphrase", "hunter2")])).unwrap_err();
        assert_eq!(err.code, tasqx_core::ErrorCode::BadRequest);
        assert!(err.message.contains("TASQX_SYNC_PASSPHRASE"), "{err}");
        assert!(!err.message.contains("hunter2"), "{err}");
        refuse_passphrase_in_set(&given(&[("path", "/x")])).unwrap();

        let err = collect_passphrase(&|_| None, None).unwrap_err();
        assert!(err.message.contains("TASQX_SYNC_PASSPHRASE"), "{err}");

        let twice = || Ok(("typed".to_string(), "typed".to_string()));
        assert_eq!(
            collect_passphrase(&|_| None, Some(&twice)).unwrap(),
            "typed"
        );
        let differ = || Ok(("typed".to_string(), "typo".to_string()));
        let err = collect_passphrase(&|_| None, Some(&differ)).unwrap_err();
        assert!(err.message.contains("differ"), "{err}");
    }

    #[test]
    fn an_empty_passphrase_is_refused() {
        let err = collect_passphrase(&|_| Some(String::new()), None).unwrap_err();
        assert!(err.message.contains("empty"), "{err}");
        let blank = || Ok((String::new(), String::new()));
        assert!(collect_passphrase(&|_| None, Some(&blank)).is_err());
    }

    #[test]
    fn a_secret_comes_from_its_env_var_and_is_refused_in_set() {
        let fields = [field("account", false), field("api-token", true)];
        let env = |k: &str| (k == "TASQX_SYNC_API_TOKEN").then(|| "s3cret".to_string());
        let values = collect_values("x", &fields, given(&[("account", "me")]), &env, None).unwrap();
        assert_eq!(values, given(&[("account", "me"), ("api-token", "s3cret")]));

        let err = collect_values(
            "x",
            &fields,
            given(&[("account", "me"), ("api-token", "s3cret")]),
            &env,
            None,
        )
        .unwrap_err();
        assert_eq!(err.code, tasqx_core::ErrorCode::BadRequest);
        assert!(err.message.contains("api-token"), "{}", err.message);
        assert!(
            err.message.contains("TASQX_SYNC_API_TOKEN"),
            "{}",
            err.message
        );
        assert!(!err.message.contains("s3cret"), "{}", err.message);
    }

    #[test]
    fn a_missing_secret_off_a_terminal_names_its_env_var_and_a_plain_field_names_set() {
        let fields = [field("account", false), field("token", true)];
        let err = collect_values("x", &fields, given(&[]), &|_| None, None).unwrap_err();
        assert!(
            err.message.contains("--set account=<value>"),
            "{}",
            err.message
        );
        assert!(err.message.contains("TASQX_SYNC_TOKEN"), "{}", err.message);
        assert!(!err.message.contains("--set token"), "{}", err.message);
    }

    #[test]
    fn on_a_terminal_every_missing_field_is_asked_for() {
        let fields = [field("account", false), field("token", true)];
        let ask = |f: &remote::Field| Ok(format!("typed {}", f.key));
        let values = collect_values("x", &fields, given(&[]), &|_| None, Some(&ask)).unwrap();
        assert_eq!(
            values,
            given(&[("account", "typed account"), ("token", "typed token")])
        );
    }
}
