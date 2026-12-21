//! What is off until somebody asks for it.

use super::*;

/// Opt-in default-off (DESIGN §10): with no explicit `otlp_port`, the serve
/// loop's `if let Some(port)` guard spawns no receiver thread. Encoding the
/// default here pins "disabled config => no listener" at the one seam the CLI
/// wires (`config_is_enabled("otlp.enabled").then(config_otlp_port)` yields `None`).
#[test]
fn otlp_receiver_is_off_by_default() {
    assert!(
        DaemonOptions::default().otlp_port.is_none(),
        "a default daemon must not open a telemetry port"
    );
}

#[test]
fn attribution_is_off_by_default_in_daemon_options() {
    assert!(
        !DaemonOptions::default().tokens_enabled,
        "token attribution must be opt-in (DESIGN §10)"
    );
}
