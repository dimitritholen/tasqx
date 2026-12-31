//! D394: every kind of step that `undo` takes back, undone and done again.
//!
//! Each row runs for a person, for an agent that only the envelope names, and for one that the call
//! names too.

mod common;

use common::{engine, ok};
use serde_json::{json, Value};
use tasqx_core::engine::UNDOABLE_OPS;
use tasqx_core::{handle_envelope, Engine};

/// The operation, the call (after the calls that it needs), and what comes of it.
/// `back`: it comes back as it was, and goes and comes once more. `refused`:
/// `redo` says so in these words and changes nothing. `no undo`: `undo` does not
/// take it back, so there is nothing to redo. `<note>` and `<check>` are on #1.
const ROWS: &str = r#"
add | task.add {"title":"new"} | back
add | task.add {"title":"new","wait":"2031-01-01"} | back
add | task.add {"title":"new","scheduled":"2031-01-01"} | back
add | task.add {"title":"new","status":"triage"} | back
add | task.add {"title":"new","tags":["x"],"checks":["c"],"annotation":"n","due":"tomorrow"} | back
add | task.add {"title":"new","depends_on":[2],"discovered_from":6} | back
annotation.add | annotation.add {"ref":1,"body":"more"} | back
annotation.update | annotation.update {"ref":1,"annotation_id":"<note>","body":"new"} | back
annotation.move | annotation.move {"ref":1,"annotation_id":"<note>","to":2} | back
annotation.remove | annotation.remove {"ref":1,"annotation_id":"<note>"} | no undo
start | task.start {"ref":6} | back
start | task.start {"ref":6,"keep":true} | back
start | task.start {"ref":6,"holder":"me","session_id":"s"} | back
start | task.start {"ref":6,"claim":true} | no undo
stop | task.stop {"ref":3} | back
done | task.done {"ref":6} | back
done | task.done {"ref":3} | back
done | task.done {"ref":6,"annotation":"why","session_id":"s"} | back
done | task.done {"ref":1,"force":true} | back
done | task.start {"ref":1} ; task.done {"ref":1,"force":true,"annotation":"why"} | back
done | task.done {"ref":1,"force":true,"checks_passed":["<check>"]} | refused: passed checks
done | task.done {"ref":6,"input_tokens":9,"tool":"t","model":"m"} | no undo
cancel | task.cancel {"ref":6} | back
cancel | task.cancel {"ref":5} | back
cancel | task.cancel {"ref":3} | back
cancel | task.cancel {"ref":4} | back
cancel | task.claim {"ref":6,"actor":"bot","lease":"12h"} ; task.cancel {"ref":6,"actor":"bot"} | refused: changes no claim
cancel | task.claim {"ref":6,"actor":"bot","lease":"40m"} ; task.cancel {"ref":6,"actor":"bot"} | back
cancel | task.triage {"ref":4,"action":"decline","reason":"no"} | back
cancel | task.triage {"ref":4,"action":"decline"} | back
accept | task.triage {"ref":4,"action":"accept"} | back
duplicate | task.triage {"ref":4,"action":"duplicate","of":6} | no undo
reopen | task.done {"ref":6} ; task.reopen {"ref":6} | no undo
adjust_tracked | task.adjust_tracked {"ref":1,"delta":"-10m","reason":"tea"} | back
adjust_tracked | task.adjust_tracked {"ref":3,"delta":"30m","reason":"forgot"} | back
modify | task.modify {"ref":1,"set":{"title":"other"}} | back
modify | task.modify {"ref":1,"set":{"priority":"H"}} | back
modify | task.modify {"ref":1,"set":{"priority":null}} | back
modify | task.modify {"ref":1,"set":{"project":"q"}} | back
modify | task.modify {"ref":1,"set":{"project":null}} | back
modify | task.modify {"ref":1,"set":{"due":"tomorrow"}} | back
modify | task.modify {"ref":1,"set":{"due":null,"remind":null}} | back
modify | task.modify {"ref":1,"set":{"scheduled":"friday"}} | back
modify | task.modify {"ref":1,"set":{"scheduled":null}} | back
modify | task.modify {"ref":1,"set":{"wait":"2030-01-05"}} | back
modify | task.modify {"ref":5,"set":{"wait":null}} | back
modify | task.modify {"ref":1,"set":{"estimate":"90m"}} | back
modify | task.modify {"ref":1,"set":{"estimate":null}} | back
modify | task.modify {"ref":1,"set":{"recurrence":"monthly"}} | back
modify | task.modify {"ref":1,"set":{"recurrence":null}} | back
modify | task.modify {"ref":1,"set":{"remind":"-1d"}} | back
modify | task.modify {"ref":1,"set":{"remind":null}} | back
modify | task.modify {"ref":1,"set":{"budget_tokens":9}} | back
modify | task.modify {"ref":1,"set":{"budget_tokens":null}} | back
modify | task.modify {"ref":1,"set":{"tracked":"2h"}} | back
modify | task.modify {"ref":3,"set":{"tracked":"2h"}} | back
modify | task.modify {"ref":1,"set":{"due":"2030-02-01","priority":"L","tracked":"5m"}} | back
modify | task.modify {"ref":1,"set":{"status":"cancelled"}} | back
modify | task.modify {"ref":3,"set":{"status":"cancelled"}} | back
modify | task.modify {"ref":3,"set":{"status":"cancelled","tracked":"2h"}} | back
modify | task.modify {"ref":4,"set":{"status":"cancelled"}} | back
modify | task.modify {"ref":5,"set":{"status":"cancelled"}} | back
tag.add | tag.add {"ref":1,"tags":["x","old"]} | back
tag.add | tag.add {"ref":1,"tags":["old"]} | back
tag.remove | tag.remove {"ref":1,"tags":["old"]} | back
dependency.add | dependency.add {"ref":1,"depends_on":6} | no undo
dependency.remove | dependency.remove {"ref":1,"depends_on":2} | back
token.add | token.add {"ref":1,"input_tokens":9,"tool":"t","source":"self-report","confidence":"low"} | no undo
token.correct | token.add {"ref":1,"input_tokens":9,"tool":"t","source":"self-report","confidence":"low"} ; token.add {"ref":1,"input_tokens":9,"tool":"t","source":"self-report","confidence":"low","correct":true} | refused: give the correction again
modify | task.bulk {"tasks":[{"ref":3},{"ref":6}],"changes":[{"method":"task.modify","params":{"set":{"due":"tomorrow","tracked":"1h"}}}]} | back
modify | task.bulk {"tasks":[{"ref":3},{"ref":5},{"ref":6}],"changes":[{"method":"task.modify","params":{"set":{"status":"cancelled"}}}]} | back
cancel | task.bulk {"tasks":[{"ref":3},{"ref":4},{"ref":5},{"ref":6}],"changes":[{"method":"task.cancel","params":{}}]} | back
done | task.bulk {"tasks":[{"ref":1},{"ref":3},{"ref":2}],"changes":[{"method":"task.done","params":{"force":true}}]} | back
tag.add | task.bulk {"tasks":[{"ref":1},{"ref":2}],"changes":[{"method":"task.modify","params":{"set":{"priority":"L"}}},{"method":"tag.add","params":{"tags":["many"]}}]} | back
tag.add | task.bulk {"tasks":[{"ref":1},{"ref":7}],"changes":[{"method":"tag.add","params":{"tags":["old"]}}]} | back
tag.add | task.bulk {"tasks":[{"ref":1},{"ref":6}],"changes":[{"method":"tag.add","params":{"tags":["old"]}}]} | back
tag.add | task.bulk {"tasks":[{"ref":1},{"ref":6}],"changes":[{"method":"tag.add","params":{"tags":["old","new"]}},{"method":"tag.remove","params":{"tags":["old"]}},{"method":"tag.add","params":{"tags":["x"]}}]} | back
modify | task.bulk {"tasks":[{"ref":1},{"ref":8}],"changes":[{"method":"task.modify","params":{"set":{"move_due":"1mo"}}}]} | back
modify | task.bulk {"tasks":[{"ref":1},{"ref":8}],"changes":[{"method":"task.modify","params":{"set":{"move_due":"1d"}}},{"method":"task.modify","params":{"set":{"move_due":"1d"}}}]} | back
modify | task.bulk {"tasks":[{"ref":1},{"ref":8}],"changes":[{"method":"task.modify","params":{"set":{"due":"2030-02-01"}}},{"method":"task.modify","params":{"set":{"move_due":"1d"}}}]} | back
modify | task.bulk {"tasks":[{"ref":1},{"ref":8}],"changes":[{"method":"task.modify","params":{"set":{"move_due":"1d"}}},{"method":"task.modify","params":{"set":{"due":"2030-02-01"}}},{"method":"task.modify","params":{"set":{"move_due":"1d"}}}]} | back
modify | task.bulk {"tasks":[{"ref":1},{"ref":8}],"changes":[{"method":"task.modify","params":{"set":{"move_due":"1d"}}},{"method":"task.modify","params":{"set":{"due":null,"remind":null}}}]} | back
modify | task.bulk {"tasks":[{"ref":1},{"ref":8}],"changes":[{"method":"task.modify","params":{"set":{"move_due":"1d"}}},{"method":"tag.add","params":{"tags":["many"]}}]} | back
modify | task.bulk {"tasks":[{"ref":1},{"ref":8}],"changes":[{"method":"tag.add","params":{"tags":["old"]}},{"method":"task.modify","params":{"set":{"move_due":"1w"}}}]} | back
tag.remove | task.bulk {"tasks":[{"ref":1},{"ref":7}],"changes":[{"method":"tag.remove","params":{"tags":["old"]}}]} | back
"#;

/// One of each: #1 has everything on it and waits on #2, #3 runs, #4 is a
/// proposal, #5 waits for a day, #6 has nothing, #7 a tag and #8 a due date.
fn stocked() -> Engine {
    clock(0);
    let e = engine();
    for project in ["p", "q"] {
        ok(&e, "project.create", json!({ "name": project }));
    }
    for task in [
        json!({ "title": "work", "tags": ["old"], "checks": ["c"], "annotation": "first",
                "due": "2030-01-08", "scheduled": "2030-01-01", "recurrence": "weekly", "remind": "-2h",
                "priority": "M", "project": "p", "estimate": "1h", "budget_tokens": 5 }),
        json!({ "title": "blocker" }),
        json!({ "title": "running" }),
        json!({ "title": "proposal", "status": "triage" }),
        json!({ "title": "waiting", "wait": "2031-01-01" }),
        json!({ "title": "plain" }),
        json!({ "title": "tagged", "tags": ["old"] }),
        json!({ "title": "dated", "due": "2030-03-31" }),
    ] {
        ok(&e, "task.add", task);
    }
    // Scheduled in the past, so that it can be done.
    let past = json!({ "ref": 1, "set": { "scheduled": "2029-12-01", "tracked": "20m" } });
    ok(&e, "task.modify", past);
    ok(&e, "dependency.add", json!({ "ref": 1, "depends_on": 2 }));
    ok(&e, "task.start", json!({ "ref": 3 }));
    e
}

/// This binary has one test, so nobody else reads the pin.
fn clock(minutes: i64) {
    let at = format!("2030-01-02T{:02}:{:02}:00Z", 8 + minutes / 60, minutes % 60);
    std::env::set_var("TASQX_NOW", at);
}

/// What the store says of one task. The clock is apart, because it goes on.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    says: String,
    tracked: i64,
    since: Option<String>,
}

/// Every task, without ids and times: a next occurrence and a note that come
/// back are new ones, and a claim that runs out during the row is none. A task that waits is stored as pending or as backlog.
fn seen(e: &Engine) -> Vec<Seen> {
    let sql = "SELECT tracked_seconds, active_since, json_array(title, \
         replace(status, 'backlog', 'pending'), priority, project, due, scheduled, wait, estimate, \
         recurrence, remind, budget_tokens, tracked_adjustment_seconds, iif(claim_expires > '2030-01-02T10:00', claimed_by, NULL), \
         completed IS NULL, (SELECT short_id FROM tasks f WHERE f.id = t.spawned_from), \
         (SELECT body FROM annotations WHERE id = t.delivered_annotation_id), \
         (SELECT json_group_array(body ORDER BY id) FROM annotations WHERE task_id = t.id AND removed IS NULL), \
         (SELECT json_group_array(body || state || ifnull(evidence, '') ORDER BY id) FROM checks WHERE task_id = t.id), \
         (SELECT json_group_array(name ORDER BY name) FROM task_tags JOIN tags g ON g.id = tag_id WHERE task_id = t.id), \
         (SELECT json_group_array(depends_on_id ORDER BY depends_on_id) FROM dependencies WHERE task_id = t.id), \
         (SELECT json_group_array(input_tokens ORDER BY id) FROM token_usage WHERE task_id = t.id)) \
         FROM tasks t ORDER BY short_id";
    let mut all = e.conn().prepare(sql).unwrap();
    let one = |r: &rusqlite::Row| {
        Ok(Seen {
            tracked: r.get(0)?,
            since: r.get(1)?,
            says: r.get(2)?,
        })
    };
    all.query_map([], one)
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// `after`, when it happens `later` seconds after the first time: a timer that it
/// stops ran on until then, and one that it starts begins then.
fn moved(before: &[Seen], after: &[Seen], later: i64) -> Vec<Seen> {
    let mut out = after.to_vec();
    for (i, task) in out.iter_mut().enumerate() {
        let ran = before.get(i).is_some_and(|b| b.since.is_some());
        if ran && task.since.is_none() {
            task.tracked += later;
        } else if !ran && task.since.is_some() {
            task.since = Some(tasqx_core::clock::now().to_string());
        }
    }
    out
}

#[derive(Clone, Copy, Debug)]
enum Who {
    Person,
    Envelope,
    Param,
}

fn run(e: &Engine, who: Who, method: &str, params: &Value) -> Result<Value, String> {
    let mut asked = json!({ "tasqx": "1", "method": method, "params": params });
    if !matches!(who, Who::Person) {
        asked["actor"] = json!("bot");
    }
    let mut answer = handle_envelope(e, &asked.to_string());
    match answer["ok"] == true {
        true => Ok(answer["result"].take()),
        false => Err(answer["error"]["message"]
            .as_str()
            .unwrap_or("")
            .to_string()),
    }
}

/// The params with the ids that #1 has now, and with the actor when the method
/// takes one.
fn filled(e: &Engine, who: Who, method: &str, params: &str) -> Value {
    let work = ok(e, "task.get", json!({ "ref": 1 }));
    let id = |rows: &str| work[rows][0]["id"].as_str().unwrap().to_string();
    let text = params.replace("<note>", &id("annotations"));
    let mut params: Value = serde_json::from_str(&text.replace("<check>", &id("checks"))).unwrap();
    let takes = |method: &Value| {
        let known = ["start", "stop", "done", "cancel", "modify", "triage"];
        known.iter().any(|m| method == &json!(format!("task.{m}")))
    };
    if matches!(who, Who::Param) {
        if takes(&json!(method)) {
            params["actor"] = json!("bot");
        }
        for change in params
            .get_mut("changes")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if takes(&change["method"]) {
                change["params"]["actor"] = json!("bot");
            }
        }
    }
    params
}

fn events(e: &Engine) -> i64 {
    let sql = "SELECT COUNT(*) FROM events";
    e.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// What is wrong with the row, if anything.
fn try_row(row: &str, who: Who) -> Result<(), String> {
    let parts: Vec<&str> = row.split(" | ").collect();
    let [op, calls, then] = parts[..] else {
        return Err("not a row".to_string());
    };
    let e = stocked();
    let (mut before, mut after) = (vec![], vec![]);
    for (minute, call) in calls.split(" ; ").enumerate() {
        clock(30 + minute as i64);
        before = seen(&e);
        let (method, params) = call.split_once(' ').ok_or("no params")?;
        run(&e, who, method, &filled(&e, who, method, params))?;
        after = seen(&e);
    }
    let wrote = "SELECT 1 FROM events WHERE op = ?1 AND step = (SELECT MAX(id) FROM steps)";
    let wrote = e.conn().query_row(wrote, [op], |_| Ok(()));
    wrote.map_err(|_| "it wrote another operation")?;
    let took_back = run(&e, who, "event.revert", &json!({}));
    if then == "no undo" {
        return took_back.map_or(Ok(()), |_| Err("undo took it back".to_string()));
    }
    took_back?;
    if let Some(why) = then.strip_prefix("refused: ") {
        return refuses(&e, who, why);
    }
    comes_back(&e, who, &before, &after)
}

fn refuses(e: &Engine, who: Who, why: &str) -> Result<(), String> {
    clock(90);
    let undone = (events(e), seen(e));
    let listed = run(e, who, "event.steps", &json!({}))?;
    let refused = run(e, who, "event.redo", &json!({}));
    let error = refused.err().ok_or("it was redone")?;
    let same = (events(e), seen(e)) == undone && listed["redo"].is_null();
    let good = same && error.contains(why);
    good.then_some(()).ok_or(format!("refused with: {error}"))
}

/// Twice, an hour apart, with the undo of it in between.
fn comes_back(e: &Engine, who: Who, before: &[Seen], after: &[Seen]) -> Result<(), String> {
    let began = tasqx_core::clock::now();
    let undone = seen(e);
    for hour in 1..=2 {
        clock(30 + hour * 60);
        let later = tasqx_core::clock::now().duration_since(began).as_secs();
        let listed = run(e, who, "event.steps", &json!({}))?;
        run(e, who, "event.redo", &json!({}))?;
        if listed["redo"].is_null() {
            return Err("`undo --list` did not say so".to_string());
        }
        same("redone", &seen(e), &moved(before, after, later))?;
        run(e, who, "event.revert", &json!({}))?;
        same("undone again", &seen(e), &undone)?;
    }
    Ok(())
}

fn same(what: &str, now: &[Seen], expected: &[Seen]) -> Result<(), String> {
    let good = now == expected;
    good.then_some(())
        .ok_or_else(|| format!("{what}:\n{now:?}\nexpected:\n{expected:?}"))
}

#[test]
fn every_step_that_undo_takes_back_can_be_redone_or_says_why_not() {
    let rows: Vec<&str> = ROWS.trim().lines().collect();
    let mut wrong = Vec::new();
    for row in &rows {
        for who in [Who::Person, Who::Envelope, Who::Param] {
            if let Err(why) = try_row(row, who) {
                wrong.push(format!("{who:?} {row}: {why}"));
            }
        }
    }
    let count = wrong.len();
    assert!(count == 0, "{count} wrong:\n{}", wrong.join("\n"));
    let tried = |op: &&&str| {
        let of_it = |row: &&str| row.split(" | ").next() == Some(**op);
        !rows.iter().any(of_it)
    };
    let missing: Vec<_> = UNDOABLE_OPS.iter().filter(tried).collect();
    assert_eq!(missing, Vec::<&&str>::new());
}
