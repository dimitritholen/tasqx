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
// REAL: a `#[path]` spelled with a comment, a raw string and a space.
#[path = /* the file */ r"with space.rs"]
pub(crate) mod spaced;
// REAL: a Windows `#[path]`, its backslash escaped.
#[path = "sub\\module.rs"]
pub(crate) mod backslashed;
// REAL: an inline crate-private module, whose type `offender` names.
pub(crate) mod inline_types {
    pub struct InlineType;
}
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
    pub async fn offender(&self, p: &Value, s: OtlpSample, t: InlineType) -> usize {
        let task = self.resolve_ref(p);
        let tx = self.begin_mutation();
        eprintln!("real");
        std::thread::spawn(|| ());
        let _ = p.get("real_key").and_then(Value::as_str);
        // REAL: keys spelled with an escape, with a space, and as a raw string.
        let _ = p.get("review\u{5f}key").and_then(Value::as_str);
        let _ = p.get("spaced key").and_then(Value::as_str);
        let _ = p.get(r"raw_one_line").and_then(Value::as_str);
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

    // REAL: a raw read after a literal that spells an attribute.
    fn after_attr_literal(&self, p: &Value) -> usize {
        // REAL: a key whose decoded text holds the call's own delimiter.
        let _ = p.get("paren\u{29}key").and_then(Value::as_str);
        "#[cfg(test)]".len() + p.get("after_literal").and_then(Value::as_u64).unwrap_or_default() as usize
    }

    // REAL, production: writes an op the undo tables do not name.
    fn writes_event(&self, tx: &Transaction, id: &str, p: &Value) {
        insert_event(tx, Entity::Task, id, "fixture.op", p);
        // DECOY: brackets in an escaped char, a byte char, past a lifetime.
        let _: (&'static str, [char; 2], u8) = ("", ['\'','{'], b'}');
    }

    // REAL: it locks, and its only event is a test-only statement.
    pub fn test_event_only(&self, id: &str, p: &Value) {
        let tx = self.begin_mutation();
        #[cfg(test)]
        let _ = insert_event(tx, Entity::Task, id, "test_stmt.op", p);
    }

    // REAL: it delegates the lock, and reads in the call's arguments first.
    pub fn delegating(&self, p: &Value) {
        self.delegating_within({ self.resolve_ref(p); p }, None)
    }

    fn delegating_within(&self, p: &Value, outer: Option<&Transaction>) {
        let tx = self.begin_mutation();
    }

    // DECOY: the only key reads are in a nested test-only fn and a gated
    // statement whose turbofish holds a comma.
    fn outer_reader(&self, p: &Value) {
        #[cfg(test)]
        let _ = make::<A, B>(p.get("turbofish_key"));
        #[cfg(test)]
        fn inner(p: &Value) {
            let _ = p.get("inner_key");
        }
    }

    // DECOY: a gated match arm whose turbofish holds a comma.
    fn arms(&self, x: u8) -> u8 {
        match x {
            #[cfg(test)]
            0 => make::<A, B>(eprintln!("test arm")),
            _ => 1,
        }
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

// DECOY: a test-only const whose literal holds a brace.
#[cfg(test)]
const BRACE: &str = "{";

// REAL: a where clause whose comma once stalled the top-level scan.
pub fn bounded<T>()
where
    T: Copy,
{
}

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
