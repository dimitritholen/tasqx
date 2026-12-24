//! One store read by a computer in some zone, at some moment.

#![allow(dead_code)]

use std::path::PathBuf;
use std::process::Stdio;

use serde_json::{json, Value};

/// One store, and the zone and instant its next command runs at.
pub struct At {
    pub dir: PathBuf,
    pub tz: String,
    pub now: String,
}

impl At {
    pub fn new(tag: &str, tz: &str, now: &str) -> At {
        At {
            dir: crate::common::scratch(&format!("local-day-{tag}")),
            tz: tz.to_string(),
            now: now.to_string(),
        }
    }

    pub fn command(&self) -> std::process::Command {
        let mut c = crate::common::bin(&self.dir, &self.dir.join("tasks.db"));
        c.env("TZ", &self.tz)
            .env("TASQX_NOW", &self.now)
            .env("NO_COLOR", "1")
            .env("COLUMNS", "120");
        c
    }

    pub fn run(&self, args: &[&str]) -> String {
        let out = self.command().args(args).output().expect("run tasqx");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?} in {}: {err}", self.tz);
        String::from_utf8(out.stdout).expect("UTF-8")
    }

    pub fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.run(args)).expect("JSON")
    }

    /// The titles `filter` lists, in order of the name.
    pub fn titles(&self, filter: &str) -> Vec<String> {
        let mut titles: Vec<String> = self.json(&["list", filter, "--json"])["tasks"]
            .as_array()
            .expect("tasks")
            .iter()
            .map(|t| t["title"].as_str().unwrap_or_default().to_string())
            .collect();
        titles.sort();
        titles
    }

    pub fn overdue(&self) -> i64 {
        self.json(&["report", "--json"])["groups"]
            .as_array()
            .expect("groups")
            .iter()
            .filter_map(|g| g["overdue"].as_i64())
            .sum()
    }

    /// The last line `args` answers `frames` with.
    pub fn feed(&self, args: &[&str], frames: &[Value]) -> Value {
        use std::io::Write;
        let mut child = self
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn tasqx");
        let mut stdin = child.stdin.take().expect("stdin");
        for frame in frames {
            writeln!(stdin, "{frame}").expect("write");
        }
        drop(stdin);
        let out = child.wait_with_output().expect("the output");
        let last = String::from_utf8(out.stdout).expect("UTF-8");
        serde_json::from_str(last.lines().last().expect("an answer")).expect("JSON")
    }

    pub fn mcp(&self, tool: &str, args: Value) -> Value {
        let frames = [
            json!({"jsonrpc":"2.0","id":0,"method":"initialize",
                   "params":{"protocolVersion":"2025-06-18","capabilities":{}}}),
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                   "params":{"name":tool,"arguments":args}}),
        ];
        self.feed(&["mcp", "serve", "--scope", "write"], &frames)
    }
}
