use spoolstep::{MAX_SOURCE, Machine, Program, Step, Value, compile};
use std::collections::BTreeSet;
use std::env;
use std::fs::File;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::Path;
use std::process::ExitCode;

const DEFAULT_STEPS: usize = 100_000;
const DEFAULT_HISTORY: usize = 4096;
const MAX_COMMAND: usize = 1024;

const USAGE: &str = "spoolstep <run|debug|compile> SOURCE [--input N,N,...] [--steps N]\n\
Use --help for debugger help and --version for the package version.";
const HELP: &str = "\
step [N]       Execute N instructions, default 1
back [N]       Restore N previous states, default 1
continue [N]   Resume until a breakpoint, halt, or instruction limit
break LINE     Pause before executing a source line
delete LINE    Remove a breakpoint
breaks         Show the active breakpoints
state          Inspect frames and local slots
stack          Inspect operands, oldest first
heap [ID]      List objects or inspect one object
io             Show the input cursor, transcript, and result
source [LINE]  Show one source line
list           Disassemble the compiled program
help           Show debugger commands
quit           Leave the debugger";

fn main() -> ExitCode {
    match entry() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("spoolstep: {error}");
            ExitCode::FAILURE
        }
    }
}

fn entry() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let Some(command) = args.first().and_then(|arg| arg.to_str()) else {
        return Err(USAGE.into());
    };
    if command == "--help" {
        println!("{USAGE}\n\n{HELP}");
        return Ok(());
    }
    if command == "--version" {
        println!("spoolstep {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if !matches!(command, "run" | "debug" | "compile") || args.len() < 2 {
        return Err(USAGE.into());
    }
    let path = Path::new(&args[1]);
    if !path.metadata()?.is_file() {
        return Err("source must be a regular file".into());
    }
    let mut input = None;
    let mut steps = None;
    for option in args[2..].chunks(2) {
        let key = option[0].to_str().ok_or("option name must be UTF-8")?;
        let value = option
            .get(1)
            .and_then(|arg| arg.to_str())
            .ok_or("option requires a value")?;
        match (command, key) {
            ("run" | "debug", "--input") if input.is_none() => input = Some(input_tape(value)?),
            ("run" | "debug", "--steps") if steps.is_none() => {
                steps = Some(positive(value, 1_000_000)?)
            }
            _ => return Err(format!("unknown or repeated option '{key}'").into()),
        }
    }
    let mut source = String::new();
    File::open(path)?
        .take((MAX_SOURCE + 1) as u64)
        .read_to_string(&mut source)?;
    let program = compile(&source)?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    if command == "compile" {
        disassemble(&program, &mut out)?;
        return Ok(());
    }

    let mut vm = Machine::new(
        &program,
        input.unwrap_or_default(),
        if command == "debug" {
            DEFAULT_HISTORY
        } else {
            0
        },
    )?;
    let budget = steps.unwrap_or(DEFAULT_STEPS);
    if command == "run" {
        for _ in 0..budget {
            if let Step::Finished(value) = vm.step()? {
                for value in &vm.state().transcript {
                    writeln!(out, "{value}")?;
                }
                writeln!(out, "Result {value}")?;
                return Ok(());
            }
        }
        return Err(format!("program still running after {budget} instructions").into());
    }

    let stdin = io::stdin();
    Debugger {
        machine: vm,
        program: &program,
        source: &source,
        breakpoints: BTreeSet::new(),
        stopped_on: None,
        budget,
    }
    .session(stdin.lock(), &mut out, stdin.is_terminal())?;
    Ok(())
}

fn input_tape(text: &str) -> Result<Vec<i64>, &'static str> {
    if text.len() > 90_112 {
        return Err("input tape is too large");
    }
    if text.is_empty() {
        return Ok(Vec::new());
    }
    text.split(',')
        .take(4097)
        .map(|item| {
            item.trim()
                .parse()
                .map_err(|_| "input requires comma-separated i64 integers")
        })
        .collect()
}

fn positive(text: &str, max: usize) -> Result<usize, &'static str> {
    text.parse()
        .ok()
        .filter(|value| (1..=max).contains(value))
        .ok_or("expected a positive integer within the limit")
}

fn disassemble(program: &Program, out: &mut impl Write) -> io::Result<()> {
    for function in program.functions() {
        writeln!(
            out,
            "{} / {} parameters / {} slots",
            function.name,
            function.arity,
            function.locals.len()
        )?;
        for (index, instruction) in function.code.iter().enumerate() {
            writeln!(
                out,
                "  {index:04}   line {:3}   {:?}",
                instruction.line, instruction.operation
            )?;
        }
    }
    Ok(())
}

struct Debugger<'a> {
    machine: Machine<'a>,
    program: &'a Program,
    source: &'a str,
    breakpoints: BTreeSet<usize>,
    stopped_on: Option<Site>,
    budget: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Site {
    depth: usize,
    function: usize,
    instruction: usize,
    line: usize,
}

impl Debugger<'_> {
    fn session(
        &mut self,
        mut input: impl BufRead,
        out: &mut impl Write,
        interactive: bool,
    ) -> io::Result<()> {
        if interactive {
            writeln!(out, "Spoolstep. Enter help for commands.")?;
        }
        self.location(out)?;
        loop {
            if interactive {
                write!(out, "spoolstep> ")?;
                out.flush()?;
            }
            let mut bytes = Vec::new();
            let count = (&mut input)
                .take(MAX_COMMAND as u64 + 1)
                .read_until(b'\n', &mut bytes)?;
            if count == 0 {
                return Ok(());
            }
            if count > MAX_COMMAND {
                writeln!(out, "Command exceeds {MAX_COMMAND} bytes.")?;
                return Ok(());
            }
            let Ok(command) = String::from_utf8(bytes) else {
                writeln!(out, "Command must be UTF-8.")?;
                continue;
            };
            if !self.command(&command, out)? {
                return Ok(());
            }
        }
    }

    fn command(&mut self, text: &str, out: &mut impl Write) -> io::Result<bool> {
        let mut fields = text.split_whitespace();
        let Some(command) = fields.next() else {
            return Ok(true);
        };
        let argument = fields.next();
        if fields.next().is_some() {
            writeln!(out, "Enter one argument at most.")?;
            return Ok(true);
        }
        match command {
            "quit" if argument.is_none() => return Ok(false),
            "help" if argument.is_none() => writeln!(out, "{HELP}")?,
            "step" | "back" | "continue" => {
                let fallback = if command == "continue" {
                    self.budget
                } else {
                    1
                };
                let limit = if command == "back" {
                    DEFAULT_HISTORY
                } else {
                    self.budget
                };
                let count = argument.map_or(Ok(fallback), |value| positive(value, limit));
                match count {
                    Ok(count) if command == "back" => {
                        self.stopped_on = None;
                        let mut actual = 0;
                        while actual < count && self.machine.reverse() {
                            actual += 1;
                        }
                        writeln!(out, "Reversed {actual} of {count} instructions.")?;
                        self.location(out)?;
                    }
                    Ok(count) => self.advance(count, command == "continue", out)?,
                    Err(error) => writeln!(out, "{error}.")?,
                }
            }
            "break" | "delete" => self.set_breakpoint(command, argument, out)?,
            "breaks" if argument.is_none() => writeln!(out, "Breakpoints {:?}", self.breakpoints)?,
            "state" if argument.is_none() => self.frames(out)?,
            "stack" if argument.is_none() => {
                show_values("Operands", &self.machine.state().operands, out)?
            }
            "heap" => self.heap(argument, out)?,
            "io" if argument.is_none() => {
                let state = self.machine.state();
                writeln!(out, "Consumed input: {}", state.consumed_input)?;
                show_values("Transcript", &state.transcript, out)?;
                if let Some(value) = state.result {
                    writeln!(out, "Result {value}")?;
                }
            }
            "source" => self.source_line(argument, out)?,
            "list" if argument.is_none() => disassemble(self.program, out)?,
            _ => writeln!(out, "Unknown command or argument. Enter help for commands.")?,
        }
        Ok(true)
    }

    fn advance(
        &mut self,
        limit: usize,
        check_breakpoints: bool,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let mut bypass = self.stopped_on.take();
        for _ in 0..limit {
            if let Some(site) = self.site() {
                if check_breakpoints
                    && bypass != Some(site)
                    && self.breakpoints.contains(&site.line)
                {
                    self.stopped_on = Some(site);
                    writeln!(out, "Breakpoint at line {}.", site.line)?;
                    return self.location(out);
                }
                // Resume only within the current straight-line visit. A jump or
                // a different frame can enter the same source line again.
                bypass = (check_breakpoints && bypass == Some(site)).then_some(Site {
                    instruction: site.instruction + 1,
                    ..site
                });
            }
            match self.machine.step() {
                Ok(Step::Advanced) => {}
                Ok(Step::Finished(_)) => return self.location(out),
                Err(error) => {
                    writeln!(out, "Trap at {error}")?;
                    return self.location(out);
                }
            }
        }
        if check_breakpoints {
            self.stopped_on = bypass;
            writeln!(out, "Instruction limit reached.")?;
        }
        self.location(out)
    }

    fn site(&self) -> Option<Site> {
        let frames = &self.machine.state().frames;
        let frame = frames.last()?;
        Some(Site {
            depth: frames.len(),
            function: frame.function,
            instruction: frame.instruction,
            line: self.machine.next_instruction()?.line,
        })
    }

    fn location(&self, out: &mut impl Write) -> io::Result<()> {
        let state = self.machine.state();
        if let Some(result) = state.result {
            writeln!(
                out,
                "Step {} | halted | result {} | undo {}",
                state.steps,
                result,
                self.machine.history_len()
            )
        } else {
            let Some(frame) = state.frames.last() else {
                return Ok(());
            };
            let Some(instruction) = self.machine.next_instruction() else {
                return Ok(());
            };
            writeln!(
                out,
                "Step {} | {} +{} | line {} | {:?} | undo {}",
                state.steps,
                self.program.functions()[frame.function].name,
                frame.instruction,
                instruction.line,
                instruction.operation,
                self.machine.history_len()
            )
        }
    }

    fn frames(&self, out: &mut impl Write) -> io::Result<()> {
        self.location(out)?;
        for (depth, frame) in self.machine.state().frames.iter().enumerate().rev() {
            let function = &self.program.functions()[frame.function];
            writeln!(
                out,
                "Frame {depth} {} +{}",
                function.name, frame.instruction
            )?;
            for (slot, value) in frame.locals.iter().enumerate() {
                if let Some(value) = value {
                    writeln!(out, "  {slot} {} = {value}", function.locals[slot])?;
                }
            }
        }
        Ok(())
    }

    fn heap(&self, argument: Option<&str>, out: &mut impl Write) -> io::Result<()> {
        let heap = &self.machine.state().heap;
        if let Some(argument) = argument {
            match argument
                .trim_start_matches('@')
                .parse::<usize>()
                .ok()
                .and_then(|index| heap.get(index))
            {
                Some(values) => show_values("Cells", values, out),
                None => writeln!(out, "Unknown heap object."),
            }
        } else {
            writeln!(out, "{} heap objects", heap.len())?;
            for (index, object) in heap.iter().enumerate() {
                writeln!(out, "  @{index} ({} cells)", object.len())?;
            }
            Ok(())
        }
    }

    fn set_breakpoint(
        &mut self,
        command: &str,
        argument: Option<&str>,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let line = argument.and_then(|value| value.parse::<usize>().ok());
        match line {
            Some(line) if command == "delete" && self.breakpoints.remove(&line) => {
                writeln!(out, "Removed breakpoint at line {line}.")
            }
            Some(line)
                if command == "break"
                    && self
                        .program
                        .functions()
                        .iter()
                        .any(|f| f.code.iter().any(|instruction| instruction.line == line)) =>
            {
                self.breakpoints.insert(line);
                writeln!(out, "Breakpoint set at line {line}.")
            }
            _ => writeln!(out, "No matching executable source line or breakpoint."),
        }
    }

    fn source_line(&self, argument: Option<&str>, out: &mut impl Write) -> io::Result<()> {
        let line = match argument {
            Some(value) => value.parse().ok(),
            None => self
                .machine
                .next_instruction()
                .map(|instruction| instruction.line),
        };
        if let Some((line, text)) = line.and_then(|n: usize| {
            n.checked_sub(1)
                .and_then(|i| self.source.lines().nth(i))
                .map(|text| (n, text))
        }) {
            let mut safe = String::new();
            for ch in text.chars() {
                if ch.is_control() {
                    safe.extend(ch.escape_default());
                } else {
                    safe.push(ch);
                }
            }
            writeln!(out, "{line:4}  {safe}")
        } else {
            writeln!(out, "No matching source line.")
        }
    }
}

fn show_values(name: &str, values: &[Value], out: &mut impl Write) -> io::Result<()> {
    write!(out, "{name} [")?;
    for (index, value) in values.iter().enumerate() {
        if index != 0 {
            write!(out, ", ")?;
        }
        write!(out, "{value}")?;
    }
    writeln!(out, "]")
}
