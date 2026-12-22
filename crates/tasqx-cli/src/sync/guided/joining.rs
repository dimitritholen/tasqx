//! The parts about joining a copy that is there, and about the code for it.

use tasqx_core::remote::Values;
use tasqx_core::ApiError;

use super::Dialogue;
use crate::sync::asking::R2;
use crate::sync::connection::Connection;
use crate::sync::join_code::spelled_out;
use crate::sync::layout::{self, row};
use crate::sync::person::Key;
use crate::sync::trial::{opens, Copy};

impl Dialogue<'_> {
    /// The passphrase that opens `copy`, asked for until one does.
    pub(in crate::sync) fn passphrase_of(&mut self, copy: &Copy) -> Result<String, ApiError> {
        self.heading("Type the passphrase of the copy that is there");
        self.prose(
            "It is the one from the computer that made the copy. tasqx tries it first, and \
             saves nothing until it is right.",
        );
        loop {
            let typed = self.person.passphrase()?;
            if opens(&typed, copy)? {
                return Ok(typed);
            }
            self.refused(
                "That is not the passphrase of this copy. Nothing was changed. Type it again, \
                 or press Esc to cancel.",
            );
        }
    }

    /// Where a join code leads, before anything is asked or saved: its maker
    /// can be anybody. `address`: where this computer reaches R2, when that is
    /// not Cloudflare's own. `now`: where this store syncs.
    pub(in crate::sync) fn code_leads_to(
        &mut self,
        settings: &Values,
        address: Option<&str>,
        now: Option<&Connection>,
    ) {
        self.heading("This code leads to the tasqx copy in this R2 bucket:");
        let labels = [
            ("Bucket", "bucket"),
            ("Account ID", "account_id"),
            ("Access Key ID", "access_key_id"),
            ("Object key", "object_key"),
        ];
        let shown = labels.map(|(label, key)| {
            let value = settings.get(key).map(|v| spelled_out(v));
            (label, value.unwrap_or_default())
        });
        let address_is_set = address.is_some();
        let address = address.map(|address| ("Address", spelled_out(address)));
        let shown: Vec<_> = shown.into_iter().chain(address).collect();
        self.person.say(&layout::values(self.ctx, &shown));
        if address_is_set {
            self.prose(
                "The address comes from TASQX_R2_ENDPOINT on this computer, not from the code.",
            );
        }
        self.takes_the_place_of(now, &Connection::with(R2, settings));
    }

    pub(in crate::sync) fn agrees_to_join(&mut self) -> Result<(), ApiError> {
        self.prose("Next you type the R2 secret and the passphrase of the copy.");
        self.rows(&[row("enter", "Join this copy"), row("esc", "Cancel")]);
        self.person.key(&[Key::Enter]).map(|_| ())
    }

    /// What is left to do on a computer that joined.
    pub(in crate::sync) fn has_joined(&mut self) {
        self.heading("This computer has joined the copy");
        self.prose("Run `tasqx sync` now to get its tasks.");
    }

    /// What is left to do once a new copy in a bucket is set up.
    pub(in crate::sync) fn is_set_up_with(&mut self, code: &str, own_address: bool) {
        self.heading("A new sync passphrase is set");
        self.prose(
            "tasqx does not show it again. Run `tasqx sync` on this computer now. Then run this \
             on each of your other computers:",
        );
        let command = format!("tasqx sync join {code}");
        self.whole_line(&command);
        self.what_a_code_is(own_address);
        self.prose("`tasqx sync join` shows the code again.");
    }

    /// What the code of this computer is for, above it.
    pub(in crate::sync) fn about_the_code(&mut self, own_address: bool) {
        self.heading("The join code of this R2 setup");
        self.prose("On your other computer, run `tasqx sync join` and this code.");
        self.what_a_code_is(own_address);
    }

    fn what_a_code_is(&mut self, own_address: bool) {
        self.prose(
            "The code holds no secret. The other computer asks you for the R2 secret and for \
             the sync passphrase.",
        );
        if own_address {
            self.prose(
                "This computer reaches R2 through TASQX_R2_ENDPOINT, which is not in the code. \
                 Set it on the other computer too.",
            );
        }
    }
}
