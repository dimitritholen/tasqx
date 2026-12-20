//! The shared mutation fixture for every source guard (task #95). Nothing
//! compiles this file: each guard reads it as text, as if it were the source it
//! guards (`engine.rs`, `lib.rs`, `log.rs`), and must report the offenders
//! marked REAL and nothing marked DECOY.
//!
//! The decoys are the ways line-prefix scanners have gone wrong: a signature in
//! a comment, a signature in a raw string, an item under a nested
//! `#[cfg(test)]`, and a `#[path]` that sends a module declaration elsewhere.
//! The real offender is a `pub async fn`, which a scan that expected `pub fn`
//! missed.

// DECOY, a signature in a comment:
// pub fn commented(&self, s: OtlpSample) { let tx = self.begin_mutation(); eprintln!("x"); thread::spawn(|| ()); }
/* DECOY, in a block comment: #[cfg(test)]
mod checks; */

// REAL: `tests.rs` is compiled through `#[path]`, so it is production code.
#[path = "tests.rs"]
pub(crate) mod checks;
// REAL: a standalone test module, test-only.
#[cfg(test)]
mod seed;

impl Engine {
    pub fn doc(&self) -> &'static str {
        // DECOY, a signature and a `#[path]` in a raw string:
        r#"
#[path = "seed.rs"]
    pub fn raw_fake(&self, p: &Value, s: OtlpSample) {
        self.resolve_ref(p);
        let tx = self.begin_mutation();
        eprintln!("raw");
        thread::spawn(|| ());
        insert_event(tx, Entity::Task, id, "raw.op", p);
        let _ = p.get("raw_key").and_then(Value::as_str);
    }
"#
    }

    // DECOY: a test-only parameter is not an item that runs to the file's end.
    fn with_test_param(&self, #[cfg(test)] _extra: usize) {}

    // REAL: every guard's offender, declared `pub async fn`.
    pub async fn offender(&self, p: &Value, s: OtlpSample) -> usize {
        let task = self.resolve_ref(p);
        let tx = self.begin_mutation();
        eprintln!("real");
        std::thread::spawn(|| ());
        let _ = p.get("real_key").and_then(Value::as_str);
        let _ = "fn string_fake() { eprintln!(\"str\") }";
        let n = 0;
        let n = n + 1;
        let n = n + 1;
        let n = n + 1;
        let n = n + 1;
        let n = n + 1;
        let n = n + 1;
        let n = n + 1;
        let n = n + 1;
        n
    }

    // REAL, production: writes an op the undo tables do not name.
    fn writes_event(&self, tx: &Transaction, id: &str, p: &Value) {
        insert_event(tx, Entity::Task, id, "fixture.op", p);
        // DECOY: brackets in an escaped char, a byte char, past a lifetime.
        let _: (&'static str, [char; 2], u8) = ("", ['\'','{'], b'}');
    }

    // DECOY, a nested test-only method.
    #[cfg(test)]
    pub async fn test_only(&self, p: &Value, s: OtlpSample) {
        self.resolve_ref(p);
        let tx = self.begin_mutation();
        eprintln!("test only");
        thread::spawn(|| ());
        insert_event(tx, Entity::Task, id, "test.op", p);
        let _ = p.get("test_key").and_then(Value::as_str);
    }
}

// DECOY: a test-only const ends at its `;`, not at its first brace.
#[cfg(test)]
const CALL: fn() = if false { || () } else { || eprintln!("test const") };

// REAL: a public item of this module.
pub async fn exported() {}

mod inner {
    // DECOY, a test module nested one level down.
    #[cfg(test)]
    mod tests {
        pub fn nested_test(&self, p: &Value, s: OtlpSample) {
            self.resolve_ref(p);
            let tx = self.begin_mutation();
            eprintln!("nested test");
            thread::spawn(|| ());
            insert_event(tx, Entity::Task, id, "nested.op", p);
            let _ = p.get("nested_key").and_then(Value::as_str);
        }
    }
}

// DECOY: a test-support-only public item.
#[cfg(feature = "test-support")]
pub fn support_only(s: OtlpSample) {
    eprintln!("support");
}
