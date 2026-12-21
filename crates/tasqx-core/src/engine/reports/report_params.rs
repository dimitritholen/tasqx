//! The params both reports read alike: the axis, the window and the metrics.

use super::*;

pub(super) fn report_group_by(p: &Value) -> Result<String, ApiError> {
    let group_by = opt_str(p, "group_by")?.unwrap_or_else(|| SUMMARY_GROUP_BY[0].to_string());
    if !SUMMARY_GROUP_BY.contains(&group_by.as_str()) {
        return Err(ApiError::bad_request(format!(
            "group_by must be {} (got {group_by:?})",
            SUMMARY_GROUP_BY.join("|")
        )));
    }
    Ok(group_by)
}

pub(super) fn report_window(
    p: &Value,
    now_ts: Timestamp,
) -> Result<(Option<Timestamp>, Option<Timestamp>), ApiError> {
    let since = opt_when(p, "since", now_ts)?
        .map(|when| {
            parse_ts(&when).ok_or_else(|| {
                ApiError::bad_request(format!(
                    "`since` resolved to an unreadable instant {when:?}"
                ))
            })
        })
        .transpose()?;
    let until = opt_when(p, "until", now_ts)?
        .map(|when| {
            parse_ts(&when).ok_or_else(|| {
                ApiError::bad_request(format!(
                    "`until` resolved to an unreadable instant {when:?}"
                ))
            })
        })
        .transpose()?;
    if let (Some(s), Some(u)) = (since, until) {
        if u <= s {
            return Err(ApiError::bad_request(format!(
                "`until` ({u}) must be after `since` ({s})"
            )));
        }
    }
    Ok((since, until))
}

/// The `metrics` param both reports validate identically: absent means either
/// every name in `allowed` (`default_all`) or just its first (`report.
/// summary`'s `count`-only default); present must be an array of names drawn
/// from `allowed`, checked against the same closed set the MCP schema renders
/// its `enum` from, so an unknown name is refused rather than silently
/// dropped — a table quietly missing a column still looks like a valid one.
pub(super) fn parse_metrics(
    p: &Value,
    allowed: &[&str],
    default_all: bool,
) -> Result<Vec<String>, ApiError> {
    match p.get("metrics") {
        None if default_all => Ok(allowed.iter().map(|m| m.to_string()).collect()),
        None => Ok(vec![allowed[0].to_string()]),
        Some(Value::Array(a)) => {
            let mut v = Vec::with_capacity(a.len());
            for m in a {
                let name = m.as_str().filter(|s| allowed.contains(s));
                let Some(name) = name else {
                    return Err(ApiError::bad_request(format!(
                        "unknown metric {m} (valid metrics: {})",
                        allowed.join(", ")
                    )));
                };
                v.push(name.to_string());
            }
            Ok(v)
        }
        Some(_) => Err(ApiError::bad_request(
            "`metrics` must be an array of metric names",
        )),
    }
}

/// The group-by axis's key for one task. `group_by` is validated against
/// [`SUMMARY_GROUP_BY`] before either caller reaches this, so the wildcard arm
/// is unreachable.
///
/// D28: the `status` arm goes through the one choke point (`Task::status_text`)
/// that prefers the stored text over the in-memory placeholder — an
/// unrecognized status files under `pending` for matching purposes (D24's
/// scope check keeps counting it), but no read surface may print that
/// placeholder as fact, so the group *label* still says what was actually
/// stored.
pub(super) fn group_key(t: &Task, group_by: &str) -> String {
    match group_by {
        "project" => t.project.clone().unwrap_or_else(|| "(none)".to_string()),
        "status" => t.status_text().to_string(),
        "priority" => t
            .priority
            .map(|x| x.as_str().to_string())
            .unwrap_or_else(|| "(none)".to_string()),
        _ => unreachable!(),
    }
}
