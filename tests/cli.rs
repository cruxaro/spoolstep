use std::io::Write;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_spoolstep");
const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/intervals.spool");

#[test]
fn the_cli_runs_original_source_and_displays_the_compiled_program() {
    let run = Command::new(BIN)
        .args(["run", EXAMPLE, "--input", "3,0,5,1,7,0,4"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        String::from_utf8(run.stdout).unwrap(),
        "5\n7\n9\nResult 9\n"
    );

    let disassembly = Command::new(BIN)
        .args(["compile", EXAMPLE])
        .output()
        .unwrap();
    assert!(disassembly.status.success());
    let text = String::from_utf8(disassembly.stdout).unwrap();
    assert!(text.contains("post / 3 parameters"));
    assert!(text.contains("JumpIfZero"));
    assert!(text.contains("Call(0)"));
}

#[test]
fn terminal_debugger_breaks_inspects_and_replays_the_program() {
    let mut child = Command::new(BIN)
        .args(["debug", EXAMPLE, "--input", "3,0,5,1,7,0,4"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "break 13\ncontinue\nstate\nsource\nheap @0\ndelete 13\ncontinue\nio\nback 500\nio\ncontinue\nio\nquit").unwrap();
    drop(input);
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("Breakpoint at line 13."));
    assert!(text.contains("buckets = @0"));
    assert!(text.contains("emit(post(buckets, bucket, change))"));
    assert!(text.contains("Cells [0, 0]"));
    assert!(text.contains("Transcript []"));
    assert_eq!(text.matches("Transcript [5, 7, 9]").count(), 2);
}

#[test]
fn same_line_loop_stops_again_and_rewind_has_its_own_limit() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/one-line.spool");
    let mut child = Command::new(BIN)
        .args(["debug", fixture, "--steps", "40"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "break 1\ncontinue\ncontinue\nstate\nback 100\nquit").unwrap();
    drop(input);
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    let text = String::from_utf8(result.stdout).unwrap();
    assert_eq!(text.matches("Breakpoint at line 1.").count(), 2);
    assert!(text.contains("n = 1"));
    assert!(text.contains("of 100 instructions."));
    assert!(text.contains("Step 0 | main +0"));
}
