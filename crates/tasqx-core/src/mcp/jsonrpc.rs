//! JSON-RPC 2.0 framing: a message in, its reply out. Batches, malformed
//! messages and the routing of each MCP method are decided here; what a method
//! answers is in the file named after it.

use serde_json::{json, Value};

use super::{
    budget,
    instructions::{session_prompt_entry, SESSION_PROMPT},
    listing::tools_list,
    McpServer,
};

impl McpServer<'_> {
    /// Handle one JSON-RPC 2.0 message: a request object, a notification, or a
    /// batch array of them.
    ///
    /// Returns `Some(response)` for a request (a message with an `id`) and
    /// `None` for a notification (no `id`, e.g. `notifications/initialized`).
    /// A batch is answered with an array of its requests' responses, or `None`
    /// when it held only notifications (JSON-RPC 2.0 §6). Never panics:
    /// protocol problems become JSON-RPC error objects and tool-level problems
    /// become `tools/call` results with `isError: true`.
    pub fn handle_message(&self, msg: &Value) -> Option<Value> {
        match msg {
            Value::Array(_) if !self.has_batching() => Some(self.unaddressed_error(
                -32600,
                format!(
                    "Invalid Request: protocol revision {} has no JSON-RPC batching; \
                     send each message on its own line",
                    self.protocol.get()
                ),
            )),
            Value::Array(batch) => self.handle_batch(batch),
            Value::Object(_) => self.handle_request(msg, false),
            _ => Some(self.not_an_object()),
        }
    }

    /// D309: 2025-03-26 defines batching, and 2024-11-05 is plain JSON-RPC 2.0;
    /// 2025-06-18 removed it. A batch got silence before, because the array
    /// has no `id`. Revision strings are dates, so they compare as text.
    fn has_batching(&self) -> bool {
        self.protocol.get() < "2025-06-18"
    }

    fn handle_batch(&self, batch: &[Value]) -> Option<Value> {
        if batch.is_empty() {
            return Some(self.unaddressed_error(-32600, "Invalid Request: empty batch"));
        }
        self.handle_batch_with(batch, |m| self.handle_request(m, true))
    }

    /// Answer each member of a batch through `member`, each contained on its
    /// own: a panicking member costs its own `-32603`, while the replies of the
    /// members before it (whose writes may have committed) are kept and the
    /// members after it still run. `member` is the test seam.
    pub(super) fn handle_batch_with(
        &self,
        batch: &[Value],
        member: impl Fn(&Value) -> Option<Value>,
    ) -> Option<Value> {
        let replies: Vec<Value> = batch
            .iter()
            .filter_map(|m| match m {
                // `AssertUnwindSafe` for the reason the stdio loop gives: the
                // `MutationContext` rolls its transaction back while unwinding.
                Value::Object(_) => {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| member(m)))
                        .unwrap_or_else(|_| {
                            readable_id(m).map(|id| rpc_error(id, -32603, "internal error"))
                        })
                }
                _ => Some(self.not_an_object()),
            })
            .collect();
        (!replies.is_empty()).then_some(Value::Array(replies))
    }

    /// The JSON-RPC error for a message whose `id` could not be read, spelt as
    /// the negotiated revision's schema accepts it (D309): 2025-11-25 makes the
    /// `id` optional and never `null`, so it is left out; earlier revisions
    /// follow JSON-RPC 2.0 §5, `"id": null`. The stdio loop answers unreadable
    /// lines through this too.
    pub fn unaddressed_error(&self, code: i64, message: impl Into<String>) -> Value {
        let error = json!({ "code": code, "message": message.into() });
        if self.protocol.get() >= "2025-11-25" {
            json!({ "jsonrpc": "2.0", "error": error })
        } else {
            json!({ "jsonrpc": "2.0", "id": Value::Null, "error": error })
        }
    }

    /// A message that is JSON but neither an object nor a batch has no `id` to
    /// read.
    fn not_an_object(&self) -> Value {
        self.unaddressed_error(
            -32600,
            "Invalid Request: a message is a JSON object, or a batch array of them",
        )
    }

    fn handle_request(&self, msg: &Value, in_batch: bool) -> Option<Value> {
        // D309: `{}` and a `ping` with no `jsonrpc` were taken for a
        // notification and a request. A notification is a well-formed message
        // that only lacks an `id`; anything else malformed is an Invalid
        // Request, answered at its `id` when that `id` can be read.
        let id = readable_id(msg);
        let method = msg.get("method").and_then(Value::as_str);
        // D314: a reply to a request this server sent is never answered.
        if is_response(msg) {
            self.take_response(msg);
            return None;
        }
        // MCP's base messages narrow JSON-RPC: a request `id` is a string or
        // an integer, and `params`, when present, an object.
        let valid_id = msg
            .get("id")
            .is_none_or(|i| i.is_string() || i.is_i64() || i.is_u64());
        let well_formed = msg.get("jsonrpc") == Some(&json!("2.0"))
            && method.is_some()
            && valid_id
            && msg.get("params").is_none_or(Value::is_object);
        let method = match (method, well_formed) {
            (Some(m), true) => m,
            _ => {
                let msg = "Invalid Request: a message carries \"jsonrpc\": \"2.0\", a \
                           string `method`, an `id` that is a string or an integer \
                           unless it is a notification, and `params`, if any, as an \
                           object";
                return Some(match id {
                    Some(id) => rpc_error(id, -32600, msg),
                    None => self.unaddressed_error(-32600, msg),
                });
            }
        };
        // A message with no `id` member is a notification: we act on it (or
        // ignore it) and emit nothing, per JSON-RPC 2.0.
        let Some(id) = id else {
            self.notification(method);
            return None;
        };
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        if in_batch && method == "initialize" {
            return Some(rpc_error(
                id,
                -32600,
                "Invalid Request: initialize must not be part of a batch",
            ));
        }
        // Refused before any session state changes: the revision, the
        // client's identity and the refresh line all stay the first one's.
        if method == "initialize" && self.initialized.get() {
            return Some(rpc_error(
                id,
                -32600,
                format!(
                    "Invalid Request: this session is already initialized at \
                     protocol revision {}; initialize is sent once per connection",
                    self.protocol.get()
                ),
            ));
        }

        match method {
            "initialize" => Some(rpc_result(id, self.initialize_result(&params))),
            "ping" => Some(rpc_result(id, json!({}))),
            "tools/list" => Some(rpc_result(
                id,
                json!({ "tools": tools_list(self.scope, self.profile, self.legacy_tools) }),
            )),
            "tools/call" => Some(match self.swept_first().tools_call(&params) {
                Ok(result) => rpc_result(id, result),
                Err(msg) => rpc_error(id, -32602, msg),
            }),
            "prompts/list" => Some(rpc_result(
                id,
                json!({ "prompts": [session_prompt_entry()] }),
            )),
            "prompts/get" => Some(match params.get("name").and_then(Value::as_str) {
                Some(SESSION_PROMPT) => rpc_result(id, self.swept_first().session_prompt()),
                Some(other) => rpc_error(id, -32602, format!("Unknown prompt: {other}")),
                None => rpc_error(id, -32602, "Invalid params: missing prompt name"),
            }),
            other => Some(rpc_error(id, -32601, format!("Method not found: {other}"))),
        }
    }
}

pub(super) fn rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// A message's `id` when it is one JSON-RPC lets a reply echo: a string or a
/// number. `null` and anything else cannot be answered at.
fn readable_id(msg: &Value) -> Option<Value> {
    msg.get("id")
        .filter(|id| id.is_string() || id.is_number())
        .cloned()
}

fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    // D332: some quote what the client sent, an unknown tool's name for one.
    let message = budget::cut_middle(&message.into(), 2_048);
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// D314: a JSON-RPC response — no `method`, and either an `id` with exactly
/// one of `result` and `error`, or an `error` alone, which 2025-11-25 lets a
/// peer send for a request it could not read — which a server receives only
/// as a reply to its own request.
fn is_response(msg: &Value) -> bool {
    let (result, error) = (msg.get("result").is_some(), msg.get("error").is_some());
    msg.get("jsonrpc") == Some(&json!("2.0"))
        && msg.get("method").is_none()
        && if msg.get("id").is_some() {
            result != error
        } else {
            error && !result
        }
}
