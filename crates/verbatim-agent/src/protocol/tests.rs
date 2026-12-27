//! The lengths of time the messages carry, and how one is told.

use super::*;

/// Every length of time on the wire is in microseconds, named `_us`, and
/// a failure message shows one in milliseconds to a tenth.
#[test]
fn lengths_of_time_are_sent_in_microseconds() {
    let diagnostics = serde_json::to_string(&ProcessDiagnostics {
        state: ProcessState::Running,
        user_us: Some(31_250_125),
        kernel_us: Some(1_500),
        modules: Vec::new(),
        modules_error: None,
        dump_error: None,
        elapsed_us: 12_480_250,
    })
    .expect("serializes");
    for field in [
        r#""user_us":31250125"#,
        r#""kernel_us":1500"#,
        r#""elapsed_us":12480250"#,
    ] {
        assert!(diagnostics.contains(field), "{field} in {diagnostics}");
    }
    let process = ProcessLoad {
        name: "dwm.exe".to_owned(),
        pid: 1180,
        processor_tenths: 123,
        processor_us: 48_200_350,
        working_set_kb: 91_340,
        threads: 22,
    };
    let load = serde_json::to_string(&RunnerLoad {
        memory: Err("not read".to_owned()),
        processor: Ok(ProcessorLoad {
            interval_us: 1_003_250,
            busy_tenths: 974,
            processes: 141,
            top: vec![process.clone()],
            dwm: vec![process],
        }),
        disk: Err("not read".to_owned()),
        services: Ok(Vec::new()),
        elapsed_us: 5_002_125,
    })
    .expect("serializes");
    for field in [
        r#""processor_us":48200350"#,
        r#""interval_us":1003250"#,
        r#""elapsed_us":5002125"#,
    ] {
        assert!(load.contains(field), "{field} in {load}");
    }
    let repeat = serde_json::to_string(&Request::RepeatKey {
        key: "downArrow".to_owned(),
        delay_us: 500_000,
        interval_us: 33_000,
        repeats: 3,
    })
    .expect("serializes");
    for field in [r#""delay_us":500000"#, r#""interval_us":33000"#] {
        assert!(repeat.contains(field), "{field} in {repeat}");
    }
    assert_eq!(
        ForegroundOutcome::NotInFront {
            limit_us: 5_000_050
        }
        .describe(),
        "SetForegroundWindow accepted it, but it was not in front within 5000.1 ms"
    );
}
