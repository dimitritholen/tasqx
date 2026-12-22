//! What a setup says of the connection that this store has already (D354).

use tasqx_core::ApiError;

use super::{shown, Dialogue};
use crate::render::san;
use crate::sync::connection::{Connection, Place};
use crate::sync::join_code::{spelled_out, USUAL_KEY};
use crate::sync::layout::{self, row};
use crate::sync::person::Key;

impl Dialogue<'_> {
    /// Say what becomes of `now`, the connection of this store, when `new` is
    /// set up. Whether another one takes its place.
    pub(in crate::sync) fn takes_the_place_of(
        &mut self,
        now: Option<&Connection>,
        new: &Connection,
    ) -> bool {
        let Some(now) = now else {
            return false;
        };
        let place = match new.place {
            Place::Folder(_) => "folder",
            Place::Bucket { .. } => "bucket",
            Place::Unknown => "connection",
        };
        if now.is_the_same_place_as(new) {
            self.prose(&format!(
                "This store syncs with this {place} already. This sets it up again."
            ));
            return false;
        }
        self.syncs_now_with(now);
        self.prose(&format!(
            "The new {place} takes the place of that. The old copy stays where it is, and your \
             tasks stay on this computer."
        ));
        true
    }

    fn syncs_now_with(&mut self, now: &Connection) {
        match &now.place {
            Place::Folder(folder) => {
                self.prose("This store already syncs with a folder:");
                self.whole_line(&shown(folder));
            }
            Place::Bucket {
                account,
                bucket,
                object_key,
            } => {
                self.prose("This store already syncs with an R2 bucket:");
                let mut values = vec![
                    ("Bucket", spelled_out(bucket)),
                    ("Account ID", spelled_out(account)),
                ];
                if object_key != USUAL_KEY {
                    values.push(("Object key", spelled_out(object_key)));
                }
                self.person.say(&layout::values(self.ctx, &values));
            }
            Place::Unknown => self.prose(&format!(
                "This store syncs through `{}` now.",
                san(&now.connector)
            )),
        }
    }

    /// Before a passphrase is asked for, where no other question says it.
    pub(in crate::sync) fn agrees_to(
        &mut self,
        now: Option<&Connection>,
        new: &Connection,
    ) -> Result<(), ApiError> {
        if self.takes_the_place_of(now, new) {
            self.rows(&[row("enter", "Go on"), row("esc", "Cancel")]);
            self.person.key(&[Key::Enter])?;
        }
        Ok(())
    }
}
