//! A file that does not answer, for a test: whoever looks at it waits until the
//! test lets go, as on a share that is away (D370).

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::Duration;

struct Gate {
    path: String,
    arrived: Sender<()>,
    opened: Receiver<()>,
}

static GATES: Mutex<Vec<Gate>> = Mutex::new(Vec::new());

/// A file held by a test. Dropped, it answers.
pub(crate) struct HeldFile {
    arrived: Receiver<()>,
    _open: Sender<()>,
}

/// Hold the next look at `path`.
pub(crate) fn hold(path: &str) -> HeldFile {
    let (arrived_tx, arrived) = channel();
    let (open, opened) = channel();
    GATES.lock().unwrap().push(Gate {
        path: path.to_string(),
        arrived: arrived_tx,
        opened,
    });
    HeldFile {
        arrived,
        _open: open,
    }
}

impl HeldFile {
    /// Wait until somebody is waiting for the file.
    pub(crate) fn is_waited_for(&self) {
        self.arrived
            .recv_timeout(Duration::from_secs(20))
            .expect("nobody looked at the file");
    }
}

/// What every look at a stored origin calls first.
pub(crate) fn look(path: &str) {
    let gate = {
        let mut gates = GATES.lock().unwrap();
        let held = gates.iter().position(|gate| gate.path == path);
        held.map(|at| gates.remove(at))
    };
    if let Some(gate) = gate {
        let _ = gate.arrived.send(());
        let _ = gate.opened.recv();
    }
}
