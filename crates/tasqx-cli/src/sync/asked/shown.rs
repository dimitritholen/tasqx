//! What an answer shows of a connection.

use serde_json::{json, Value};

use crate::render::san;
use crate::sync::asking::Asking;
use crate::sync::connection::{Connection, Place};
use crate::sync::join_code::spelled_out;

/// A connection for a person to look at, and to compare with later.
pub(super) fn shown(connection: Option<&Connection>) -> Value {
    let Some(connection) = connection else {
        return Value::Null;
    };
    let place = match &connection.place {
        Place::Folder(path) => json!({
            "kind": "folder",
            "path": san(&path.to_string_lossy()),
        }),
        Place::Bucket {
            account,
            bucket,
            object_key,
        } => json!({
            "kind": "bucket",
            "account_id": spelled_out(account),
            "bucket": spelled_out(bucket),
            "object_key": spelled_out(object_key),
        }),
        Place::Unknown => Value::Null,
    };
    json!({ "connector": connection.connector, "place": place })
}

pub(super) fn is_same(now: Option<&Connection>, new: &Connection) -> bool {
    now.is_some_and(|now| now.is_the_same_place_as(new))
}

/// Where this computer reaches R2, when that is not Cloudflare's own address.
pub(super) fn address(asking: &Asking, new: &Connection) -> Option<String> {
    let is_folder = new.folder().is_some();
    let address = asking.own_address().filter(|_| !is_folder);
    address.map(|address| spelled_out(&address))
}
