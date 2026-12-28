//! What the server fills into a call that left it out: the revision guard, the
//! page, the body cap, and who is calling.

use serde_json::{json, Value};

use super::{
    limits::{ANNOTATION_PAGE, LIST_DEFAULT_FIELDS, LIST_PAGE, MEMORY_LIST_PAGE},
    spec::{ListPage, RevPin, ToolSpec},
    McpServer,
};
use crate::dispatch::dispatch;

impl McpServer<'_> {
    /// Optimistic concurrency by default: pin an omitted `expected_rev` to the
    /// entity's current rev (`prepare_args`' first rewrite).
    pub(super) fn pin_expected_rev(&self, spec: &ToolSpec, args: &mut Value) {
        // Optimistic concurrency by default (DESIGN §7): for a modify the server
        // reads `_rev` first and pins it as `expected_rev`, so a task a human
        // edited in another shell yields a `conflict` instead of a silent
        // last-writer-wins clobber. A caller that pins its own `expected_rev`
        // (e.g. re-reading after a conflict) is respected as-is.
        // D165: `annotation.update` guards on the same task `_rev`.
        if let Some(RevPin::Task) = spec.prep.pin_rev {
            if let Some(obj) = args.as_object_mut() {
                if !obj.contains_key("expected_rev") {
                    if let Some(rev) = self.current_rev(obj.get("ref")) {
                        obj.insert("expected_rev".to_string(), json!(rev));
                    }
                }
            }
        }

        // The same optimistic-concurrency default one entity over (#135):
        // `memory.update` gets the identical treatment `task.modify` gets
        // above, so `tasqx_update_memory`'s own description ("when omitted,
        // this server reads the doc's current rev and pins it") is true
        // rather than aspirational.
        if let Some(RevPin::Doc(read)) = spec.prep.pin_rev {
            if let Some(obj) = args.as_object_mut() {
                if !obj.contains_key("expected_rev") {
                    // D241: a note is read the same way, by its own method.
                    if let Some(rev) = self.current_memory_rev(read, obj.get("id")) {
                        obj.insert("expected_rev".to_string(), json!(rev));
                    }
                }
            }
        }
    }

    /// Supply the transport's page (and, for tasks, the default row) to a
    /// browse tool that named none. Answers whether the default row was supplied here.
    pub(super) fn default_list_page(spec: &ToolSpec, args: &mut Value) -> bool {
        // The expected_rev pattern a third time, for the one field with no
        // bound: a task's annotations are unbounded text, and the tasks worth
        // reading are the ones that have the most of them, so `task.get`
        // answered whole is how the richest history became the one this
        // transport could not carry. The core keeps answering whole — clients
        // have read it that way since v1 was frozen — and the page size is
        // supplied HERE, where the payload limit actually lives. A caller that
        // names its own page is paged exactly as it asked; what it does NOT
        // get is a response outside the byte budget (D148), because a page is
        // a request about rows and the budget is about bytes.
        // The same pattern for the collection reader, and for the same
        // reason one relation over: `task.list` had no default bound at all,
        // and the escape hatch it did have truncated silently — `count` was
        // the number of rows RETURNED, with no total and no offset anywhere in
        // the answer. Since D110 the core itself clamps an explicit `limit` to
        // `MAX_TASK_LIST_LIMIT` rather than answering whole when asked; the
        // page for an OMITTED limit is still supplied HERE, where the payload
        // limit lives, and `total` / `next_offset` make what was left out both
        // visible and reachable.
        //
        // D152 narrows the ROW the same way and in the same place the page is
        // narrowed, and for the same reason: measured over 36 hours of
        // transcripts, `fields` was never passed, so every list call paid for
        // 22 keys per row to read nine of them. An explicit `fields` of any
        // kind is forwarded untouched — including `fields: []`, which the
        // engine reads as no restriction at all (#76.1) and which is therefore
        // how a caller asks this transport for the whole row. A JSON `null`
        // counts as absent, the D32 reading this server already applies to
        // `view` and `client`.
        let mut fields_defaulted_by_us = false;
        if let Some(ListPage::Tasks) = spec.prep.list_page {
            if let Some(obj) = args.as_object_mut() {
                if !obj.contains_key("limit") {
                    obj.insert("limit".to_string(), json!(LIST_PAGE));
                }
                if obj.get("fields").is_none_or(Value::is_null) {
                    obj.insert("fields".to_string(), json!(LIST_DEFAULT_FIELDS));
                    fields_defaulted_by_us = true;
                }
            }
        }
        // D154, the same two moves on the other browse tool. `memory.list`
        // reads an omitted `limit` as "every doc from `offset` on", which is a
        // page that grows with the store — 42.7 KB for 51 docs, measured — so
        // the page is supplied HERE, where the payload limit lives, exactly as
        // above. An explicit `limit` is forwarded untouched, `limit: 0`
        // included: zero is a page of nothing a caller can mean on purpose,
        // and the engine answers it with `total` intact. A JSON `null` counts
        // as absent, the D32 reading this server already applies to `fields` and
        // `view`. The ROW narrowing is not here but in `present`: `memory.list`
        // has no `fields` param to express it as, so the transport does it to
        // the answer instead.
        if let Some(ListPage::Docs) = spec.prep.list_page {
            if let Some(obj) = args.as_object_mut() {
                if obj.get("limit").is_none_or(Value::is_null) {
                    obj.insert("limit".to_string(), json!(MEMORY_LIST_PAGE));
                }
            }
        }
        fields_defaulted_by_us
    }

    /// The defaults filled in after the transport-only arguments are taken:
    /// the annotation page, the body cap, the add status, the self-report
    /// pins, the client stamp and the actor.
    pub(super) fn fill_identity_and_caps(&self, spec: &ToolSpec, args: &mut Value) {
        // D220: the brief's task half is `task.get`'s result and takes the
        // same page, so the bisection over it has a ceiling to start from.
        if spec.prep.annotation_page {
            if let Some(obj) = args.as_object_mut() {
                if !obj.contains_key("annotations_limit") {
                    obj.insert("annotations_limit".to_string(), json!(ANNOTATION_PAGE));
                }
            }
        }
        // D148: the per-body cap, on both reads that carry annotation prose.
        // Inserted here and not defaulted in the engine for D63's reason — the
        // bound belongs to the transport that has a payload limit, and
        // `tasqx api` and the CLI keep answering whole bodies.
        //
        // A JSON `null` counts as absent, the D32 reading this server already
        // applies to `view` and `client`: a client that serializes unset
        // optionals as null must get the default, not an uncapped answer.
        // D241 addendum: the same cut on note bodies, smaller on the page.
        if let (Some(cap), Some(obj)) = (spec.prep.body_cap, args.as_object_mut()) {
            if obj.get("max_body_bytes").is_none_or(Value::is_null) {
                obj.insert("max_body_bytes".to_string(), json!(cap));
            }
        }

        // #12, the expected_rev pattern again: lifecycle calls are stamped
        // with the tool captured at initialize, so the start/done events name
        // who did the work even when the agent passes nothing. A caller that
        // supplies its own `client` is respected as-is — but an explicit
        // `client: null` counts as absent, matching the engine's D32 read
        // (clients that serialize unset optionals as null must not lose
        // attribution).
        // D238: an add that names no status takes the session's
        // `mcp.add_status`, and every add names the tool that proposed it.
        if spec.prep.add_status {
            if let Some(obj) = args.as_object_mut() {
                if obj.get("status").is_none_or(Value::is_null) {
                    if let Some(status) = &self.add_status {
                        obj.insert("status".to_string(), json!(status));
                    }
                }
            }
        }
        // D167: `tasqx_add_tokens` records what `tasqx_complete_task`'s
        // self-report records and nothing an agent could raise; the pinned
        // `source` and `confidence` were refused from the caller by `refuse_pinned_args`.
        // `tool` falls back to the handshake client, as on `task.done`.
        if spec.prep.pin_self_report {
            if let Some(obj) = args.as_object_mut() {
                obj.insert(
                    "source".to_string(),
                    json!(crate::tokens::SOURCE_SELF_REPORT),
                );
                obj.insert(
                    "confidence".to_string(),
                    json!(crate::tokens::CONFIDENCE_MEDIUM),
                );
            }
        }
        if let (Some(key), Some(obj)) = (spec.prep.stamp_client, args.as_object_mut()) {
            if obj.get(key).is_none_or(Value::is_null) {
                if let Some(label) = self.client_label() {
                    obj.insert(key.to_string(), Value::String(label));
                }
            }
        }
        // D140, the same pattern one field over: a caller that names its own
        // `actor` is respected as-is (a fleet with stable agent ids has better
        // names than a connection), and one that names none is stamped with
        // this connection's. D236: the same key is a claim's holder — for the
        // claim calls, for the reads that choose work, and for every call that
        // stops or closes a task another holder may have claimed. A restarted
        // server mints a new id, so its old claims are another holder's; an
        // agent that may reconnect passes a stable `actor`, and `force_claim`
        // is the way past a claim a dead connection left.
        // Derived from the method table: every method that takes `actor`
        // is stamped, so a method gaining one cannot be missed here.
        let takes_actor = crate::dispatch::PARAMS
            .iter()
            .any(|(m, keys, _)| *m == spec.method && keys.contains(&"actor"));
        if takes_actor {
            if let Some(obj) = args.as_object_mut() {
                if obj.get("actor").is_none_or(Value::is_null) {
                    obj.insert(
                        "actor".to_string(),
                        Value::String(self.connection_id.clone()),
                    );
                }
            }
        }
    }

    /// The `actor` a caller passed itself, `None` when `args` carries this
    /// connection's stamp: what an answer that says "call this" must repeat.
    pub(super) fn named_actor<'a>(&self, args: &'a Value) -> Option<&'a str> {
        let actor = args.get("actor")?.as_str()?;
        (actor != self.connection_id).then_some(actor)
    }

    /// Who this call's events and step are by (D390): the actor it names, or
    /// this connection with its client's name. `mcp:` in front keeps an agent
    /// that calls itself `user` apart from the person.
    pub(super) fn caller(&self, args: &Value) -> String {
        if let Some(named) = self.named_actor(args) {
            return format!("mcp:{named}");
        }
        let info = self.client_info.borrow();
        let name = info.as_ref().and_then(|i| i.get("name")?.as_str());
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        match (name, self.connection_id.strip_prefix("mcp:")) {
            (Some(name), Some(session)) => format!("mcp:{name}:{session}"),
            _ => self.connection_id.clone(),
        }
    }

    /// The captured clientInfo as one display string, `"<name> <version>"`
    /// (or just the name when the version is absent/empty). `None` until a
    /// client introduces itself with a non-empty name — injecting an empty
    /// string would trip the engine's D35 empty-string refusal.
    fn client_label(&self) -> Option<String> {
        let info = self.client_info.borrow();
        let name = info.as_ref()?.get("name")?.as_str()?.trim().to_string();
        if name.is_empty() {
            return None;
        }
        match info.as_ref()?.get("version").and_then(Value::as_str) {
            Some(v) if !v.trim().is_empty() => Some(format!("{name} {v}")),
            _ => Some(name),
        }
    }

    /// Read a task's current `_rev` via `task.get` for the optimistic-concurrency
    /// guard. Returns `None` if the ref is missing or does not resolve — the
    /// subsequent `task.modify` then surfaces the real error (e.g. `not_found`).
    fn current_rev(&self, ref_val: Option<&Value>) -> Option<i64> {
        let ref_val = ref_val?;
        let got = dispatch(self.engine, "task.get", &json!({ "ref": ref_val })).ok()?;
        got.get("_rev").and_then(Value::as_i64)
    }

    /// `memory.update`'s counterpart to [`Self::current_rev`]: read a doc's
    /// current `rev` by id, for the same server-side auto-pin.
    fn current_memory_rev(&self, read: &str, id_val: Option<&Value>) -> Option<i64> {
        let id_val = id_val?;
        let got = dispatch(self.engine, read, &json!({ "id": id_val })).ok()?;
        got.get("_rev").and_then(Value::as_i64)
    }
}
