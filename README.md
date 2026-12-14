# Spoolstep

Spoolstep compiles a small language to stack bytecode and runs it in a reversible terminal debugger. Step backward over a function return, a heap write, or an emitted value, then repeat the instruction against the same recorded input.

## Install and run

[Download a v0.1.0 binary and SHA-256 manifest](https://github.com/cruxaro/spoolstep/releases/tag/v0.1.0), or build from source below.

Use stable Rust 1.85 or later. The runtime has no third-party dependencies.


~~~sh
git clone https://github.com/cruxaro/spoolstep.git
cd spoolstep
cargo install --locked --path .
spoolstep run examples/intervals.spool --input 3,0,5,1,7,0,4
~~~

The example reads three adjustments against two buckets. It emits 5, 7, and 9, then returns 9. Use compile followed by the source path to see the bytecode and the instruction's source line.

~~~sh
spoolstep debug examples/intervals.spool --input 3,0,5,1,7,0,4
~~~

~~~text
break 13
continue
state
heap @0
delete 13
continue
io
back 500
continue
io
quit
~~~

The breakpoint pauses at the first adjustment. The state and heap commands show the current frame, locals and cells. After the program halts, io shows the transcript and input cursor. Rewinding then resuming yields the same result and transcript.

## Language

Programs start at a parameterless main function. Functions can call each other and recurse. Use lexical let declarations, assignment, while loops, if/else, and return. A function that reaches its end returns zero. Values are signed 64-bit integers or heap references. Arithmetic is checked. Zero is false and any other integer is true.

| Primitive | Behavior |
| --- | --- |
| read() | Consume one integer from the fixed input tape |
| emit(value) | Append a value to the transcript and return it |
| alloc(size) | Allocate an array of zero-filled cells and return its reference |
| load(array, index) | Read a zero-based array cell |
| store(array, index, value) | Replace a cell and return its new value |

Group expressions with parentheses. The infix operators are arithmetic, equality, and integer ordering. Line comments start with two slashes. Each expression statement, declaration, assignment, or return ends with a semicolon.

## Boundaries

The debugger keeps the most recent 4,096 undo records. The default instruction budget of run and continue is 100,000 and can be changed with the steps flag. Source files are capped at 64 KiB. The VM allows 64 frames, 4,096 operands, 32,768 heap cells, and 4,096 recorded values in each I/O direction.

Input and output belong to the VM state. The CLI prints from that state. Programs have no primitives for external files, clocks, network connections, or subprocesses.

~~~sh
cargo test --locked
~~~

Tests verify whole-state equality at every instruction through reverse execution and replay. They also exercise trap atomicity, bounded history, recursion, and the terminal interface. See the [design notes](docs/design.md) and [MIT license](LICENSE).
