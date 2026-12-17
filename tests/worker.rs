use std::process::Command;

#[test]
fn worker_flow() {
    assert!(Command::new("python3")
        .args(["tests/flow.py", env!("CARGO_BIN_EXE_orchestrator")])
        .status()
        .unwrap()
        .success());
}
