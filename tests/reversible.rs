use spoolstep::{Machine, Operation, Step, Value, compile};

const SAMPLE: &str = include_str!("../examples/intervals.spool");
const TAPE: &[i64] = &[3, 0, 5, 1, 7, 0, 4];

fn run(machine: &mut Machine<'_>, bound: usize) -> Value {
    for _ in 0..bound {
        if let Step::Finished(value) = machine.step().expect("program runs") {
            return value;
        }
    }
    panic!("program did not finish in {bound} steps");
}

#[test]
fn reverses_every_instruction_and_replays_each_complete_state() {
    let program = compile(SAMPLE).unwrap();
    let mut machine = Machine::new(&program, TAPE.to_vec(), 1000).unwrap();
    let mut checkpoints = vec![machine.state().clone()];
    loop {
        let step = machine.step().unwrap();
        checkpoints.push(machine.state().clone());
        if step == Step::Finished(Value::Integer(9)) {
            break;
        }
        assert!(checkpoints.len() < 500);
    }
    let final_state = machine.state().clone();
    assert_eq!(
        final_state.heap,
        vec![vec![Value::Integer(9), Value::Integer(7)]]
    );
    assert_eq!(final_state.consumed_input, TAPE.len());
    assert_eq!(
        final_state.transcript,
        vec![Value::Integer(5), Value::Integer(7), Value::Integer(9)]
    );
    assert!(final_state.frames.is_empty());
    for expected in checkpoints.iter().rev().skip(1) {
        assert!(machine.reverse());
        assert_eq!(machine.state(), expected);
    }
    assert!(!machine.reverse());
    for expected in checkpoints.iter().skip(1) {
        machine.step().unwrap();
        assert_eq!(machine.state(), expected);
    }
}

#[test]
fn traps_preserve_the_instruction_state_and_history() {
    for (source, message) in [
        (
            "fn main() { let a = alloc(2); store(a, 2, 5); return 0; }",
            "outside the object",
        ),
        ("fn main() { return read(); }", "input exhausted"),
        (
            "fn main() { return 9223372036854775807 + 1; }",
            "integer overflow",
        ),
        ("fn main() { return 2 / 0; }", "division by zero"),
        (
            "fn main() { return load(1, 0); }",
            "expected a heap reference",
        ),
    ] {
        let program = compile(source).unwrap();
        let mut machine = Machine::new(&program, vec![], 32).unwrap();
        let retained = (0..32)
            .find_map(|_| {
                let before = machine.state().clone();
                let history = machine.history_len();
                match machine.step() {
                    Ok(_) => None,
                    Err(error) => Some((before, history, error)),
                }
            })
            .expect("program traps");
        assert!(retained.2.message.contains(message));
        assert_eq!(machine.state(), &retained.0);
        assert_eq!(machine.history_len(), retained.1);
        assert_eq!(machine.step().unwrap_err(), retained.2);
        assert_eq!(machine.state(), &retained.0);
    }
}

#[test]
fn returned_frames_and_pending_operands_are_reversible() {
    let program = compile(include_str!("../examples/triangular.spool")).unwrap();
    let mut machine = Machine::new(&program, vec![6], 512).unwrap();
    let start = machine.state().clone();
    assert_eq!(run(&mut machine, 500), Value::Integer(21));
    assert!(machine.reverse());
    assert_eq!(machine.state().frames.len(), 1);
    assert_eq!(
        machine.next_instruction().unwrap().operation,
        Operation::Return
    );
    assert_eq!(machine.step().unwrap(), Step::Finished(Value::Integer(21)));
    while machine.reverse() {}
    assert_eq!(machine.state(), &start);
    assert_eq!(run(&mut machine, 500), Value::Integer(21));
}

#[test]
fn bounded_history_and_call_depth_remain_inspectable() {
    let program =
        compile("fn main() { let i = 0; while i < 20 { i = i + 1; } return i; }").unwrap();
    let mut machine = Machine::new(&program, vec![], 3).unwrap();
    assert_eq!(run(&mut machine, 500), Value::Integer(20));
    let last = machine.state().clone();
    assert_eq!(machine.history_len(), 3);
    assert!(machine.reverse());
    assert!(machine.reverse());
    assert!(machine.reverse());
    assert!(!machine.reverse());
    assert_eq!(run(&mut machine, 3), Value::Integer(20));
    assert_eq!(machine.state(), &last);

    let recursive = compile("fn main() { return main(); }").unwrap();
    let mut machine = Machine::new(&recursive, vec![], 100).unwrap();
    let error = (0..100).find_map(|_| machine.step().err()).unwrap();
    assert!(error.message.contains("call depth"));
    assert_eq!(machine.state().frames.len(), 64);
    assert!(machine.reverse());
    assert_eq!(machine.state().frames.len(), 63);
}

#[test]
fn compiler_checks_scopes_calls_and_bounded_syntax() {
    let program =
        compile("fn main() { let x = 1 + 2 * 3; if 1 { let x = 4; emit(x); } return x; }").unwrap();
    let mut vm = Machine::new(&program, vec![], 128).unwrap();
    assert_eq!(run(&mut vm, 64), Value::Integer(7));
    assert_eq!(vm.state().transcript, vec![Value::Integer(4)]);
    for (source, diagnostic) in [
        ("fn main() { return missing; }", "unknown local"),
        ("fn main() { return load(1); }", "requires 2 arguments"),
        ("fn main(n) { return n; }", "without parameters"),
        ("fn main() { let x = 1; let x = 2; }", "already declared"),
        ("fn main() { let n = 1;", "expected '}'"),
    ] {
        assert!(compile(source).unwrap_err().message.contains(diagnostic));
    }
    let flat = format!("fn main() {{ return {}1; }}", "1+".repeat(500));
    assert!(compile(&flat).unwrap_err().message.contains("token limit"));
    let nested = format!(
        "fn main() {{ return {}1{}; }}",
        "(".repeat(80),
        ")".repeat(80)
    );
    assert!(
        compile(&nested)
            .unwrap_err()
            .message
            .contains("nesting limit")
    );
}

#[test]
fn signed_literal_and_parenthesized_trap_keep_their_meaning() {
    let program = compile("fn main() { return -9223372036854775808; }").unwrap();
    let mut vm = Machine::new(&program, vec![], 8).unwrap();
    assert_eq!(run(&mut vm, 8), Value::Integer(i64::MIN));
    assert!(compile("fn main() { return 9223372036854775808; }").is_err());

    let program = compile("fn main() { return (\n  1 / 0\n); }").unwrap();
    let mut vm = Machine::new(&program, vec![], 8).unwrap();
    let failure = (0..8).find_map(|_| vm.step().err()).unwrap();
    assert_eq!(failure.line, 2);
}
