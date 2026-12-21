use super::*;
use serde_json::json;

static NEVER: AtomicBool = AtomicBool::new(false);
static PRESSED: AtomicBool = AtomicBool::new(true);

const STUB: &str = "TASQX_SELFTEST_STUB";

/// Not a test but the child of the tests below: this test binary, started
/// again with [`STUB`] set to how it should misbehave.
#[test]
fn stub() {
    match std::env::var(STUB).as_deref() {
        Ok("dies") => {
            eprintln!("the disk is full");
            std::process::exit(3);
        }
        Ok("hangs") => thread::sleep(Duration::from_secs(60)),
        Ok("floods") => {
            print!("{}", "x".repeat(MAX_LINE + 1));
            println!();
        }
        _ => {}
    }
}

fn start(how: &str, dir: &Scratch, limit: Duration, interrupted: &'static AtomicBool) -> Served {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["selftest::served::tests::stub", "--exact", "--nocapture"])
        .env(STUB, how);
    Served::start(c, dir.path(), limit, interrupted).unwrap()
}

/// The first error that is not about the test harness's own lines.
fn error_of(served: &mut Served) -> String {
    loop {
        match served.recv() {
            Err(e) if e.contains("not JSON") => {}
            other => return other.unwrap_err(),
        }
    }
}

const LONG: Duration = Duration::from_secs(30);
const SHORT: Duration = Duration::from_millis(300);

#[test]
fn a_child_that_dies_is_reported_in_its_own_last_words() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let said = error_of(&mut start("dies", &dir, LONG, &NEVER));
    assert_eq!(said, "the server stopped: the disk is full");
}

#[test]
fn the_deadline_ends_a_write_nobody_reads_and_a_read_nobody_answers() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let began = Instant::now();
    let mut served = start("hangs", &dir, SHORT, &NEVER);
    let big = json!("x".repeat(64 * 1024));
    let stuck = std::iter::from_fn(|| Some(served.send(&big))).find_map(Result::err);
    assert_eq!(stuck.unwrap(), "the server did not finish in time");
    assert_eq!(error_of(&mut served), "the server did not finish in time");
    drop(served);
    assert!(began.elapsed() < Duration::from_secs(20));
}

#[test]
fn an_interrupt_ends_the_child_and_leaves_no_directory() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let path = dir.path().to_path_buf();
    let said = error_of(&mut start("hangs", &dir, LONG, &PRESSED));
    assert_eq!(said, "interrupted");
    drop(dir);
    assert!(!path.exists());
}

#[test]
fn a_line_without_an_end_is_not_kept() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let said = error_of(&mut start("floods", &dir, LONG, &NEVER));
    assert!(said.contains("a line over"), "{said}");
}

#[test]
fn a_relative_temporary_directory_is_made_absolute() {
    let base = PathBuf::from("target");
    std::fs::create_dir_all(&base).unwrap();
    let dir = Scratch::new(&base).unwrap();
    assert!(dir.path().is_absolute() && dir.path().is_dir());
}

/// The server would not see such a path and would open the user's own store.
#[test]
fn a_temporary_directory_that_is_not_unicode_is_refused() {
    #[cfg(windows)]
    let odd: std::ffi::OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0xD800]);
    #[cfg(unix)]
    let odd: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![0xFF]);
    let why = Scratch::new(&std::env::temp_dir().join(odd)).err().unwrap();
    assert!(why.contains("not valid Unicode"), "{why}");
}
