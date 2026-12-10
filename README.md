# Cadmium

Cadmium is a Rust-backed, channel-only programming language. There are no variable storage slots—every `let` binding opens a one-slot "latest" channel, closures capture channel references, and concurrency is built directly into channels and their configurable worker scheduling (`thread`, `round_robin`, `lottery`).

## Workspace Crates

- [`crates/cadmium-chan`](crates/cadmium-chan): Channel runtime (`Channel<T>`, `Overflow::{Block, DropNewest, DropOldest}`, bit-level `Encode` reads, and `Scheduler` with `Dedicated`, `RoundRobin`, and `Lottery` lanes).
- [`crates/cadmium-ir`](crates/cadmium-ir): Stack- and cell-based IR, `ModuleBuilder` / `FunctionBuilder` (`InstructionSink`), structural `Module::verify()`, `Backend` trait, `CadmiumVmBackend` (`CDMV` binary bytecode), and `TextBackend` disassembler.
- [`crates/cadmium-lang`](crates/cadmium-lang): Lexer, recursive-descent / precedence-climbing parser, constant-folding optimizer, and IR codegen.
- [`crates/cadmium-vm`](crates/cadmium-vm): Stack VM, reference-counted `Shared` buffers vs copy-on-send `Bytes`, `Perf` stopwatches, and an extensible `Stdlib` (`StdModule` trait).
- [`crates/cadmium-ini`](crates/cadmium-ini): Channel-backed multithreaded INI parser (`parse_parallel`) and the `ini.*` standard library module.
- [`crates/cadmium`](crates/cadmium): Umbrella library crate and `cadmium` CLI binary.
- [`editors/vscode-cadmium`](editors/vscode-cadmium): VS Code extension with syntax highlighting, hover docs, and autocomplete generated from the Rust `Stdlib`.

## Quick Start

Run the workspace tests:

```sh
cargo test --workspace
```

Run example programs with the CLI:

```sh
cargo run -p cadmium -- run examples/hello.cadm
cargo run -p cadmium -- run examples/channels.cadm
cargo run -p cadmium -- run examples/ini_bench.cadm
cargo run -p cadmium -- disasm examples/hello.cadm
cargo run -p cadmium -- compile examples/hello.cadm -o hello.cdmv
cargo run -p cadmium -- ini examples/sample.ini --workers 4 --exec round_robin --bench
```

## Channel Model & Example

```cadmium
#[cadm_enable(shared_channel_state)] // allows a shared safe version of channel x to be in channel y.

let x = cadm.channel();
let y = cadm.channel();

let shared msg = cadm.buffer(b"hello, world!");
fn func_worker() {
    while true {
        println("Channel ", cadm.current_channel(), ": Hello, waiting for useful responses!");
        if (cadm.read_incoming()) | bytes | {
            println("Received bytes: ", cadm.str.to(bytes, "utf-8"));
        }
    }
}
x.run_worker(func_worker);
y.run_worker(|| -> { x.send(msg); });
cadm.converge(x, y); // the .join() in other languages
```

### Channel Modes, Scheduling, Pi-Calculus & Move Semantics

- `cadm.channel([mode, capacity, exec])`
  - `mode`: `"queue"` (blocking backpressure), `"drop_newest"`, `"drop_oldest"`, `"mutex"` (capacity 1, drop newest), `"latest"` (capacity 1, drop oldest).
  - `exec`: `"thread"` (dedicated OS thread), `"round_robin"` (pooled lanes), `"lottery"` (load-weighted pooled lanes).
- **Blocking & Polling**: `cadm.await_incoming()` and `cadm.await_bit()` park the worker on the channel's condvar with zero polling; pure `while true { if (cadm.read_incoming()) |x| { ... } }` loops are automatically optimized to `await_incoming()` at compile time.
- **Pi-Calculus Primitives (`cadm.pi.*`)**:
  - Directional capabilities: `ch.sender()` / `cadm.pi.sender(ch)` (send-only) and `ch.receiver()` / `cadm.pi.receiver(ch)` (receive-only).
  - Topology & choice: `cadm.pi.fan_in(sources, target)`, `cadm.pi.fan_out(source, targets, [mode])` (`"round_robin"` or `"broadcast"`), `cadm.pi.select(chans)`.
  - Private one-shot request/reply (`ν r`): `cadm.pi.request(target, payload)`, `cadm.pi.request_async(target, payload)`, `cadm.pi.payload(req)`, `cadm.pi.reply(req, value)`.
- **Move Semantics & Shared State**:
  - Data structures (`Bytes`, `List`, `Map`) move on `let`, assignment, `send`, and `pi.request`/`pi.reply`—using the source after a move raises `"use of moved value"` unless reassigned or explicitly duplicated via `cadm.clone(val)`.
  - `let shared name = ...` requires `#[cadm_enable(shared_channel_state)]`; sends share an `Arc` buffer instead of copying, measurable with `cadm.refs(val)`.

## Extending the Standard Library in Rust

Implement `cadmium_vm::StdModule` and install it on `cadmium_vm::Stdlib`:

```rust
use cadmium_vm::{Arity, StdModule, Stdlib, Value};

pub struct MyModule;

impl StdModule for MyModule {
    fn name(&self) -> &'static str { "my" }
    fn install(&self, lib: &mut Stdlib) {
        lib.register(
            "my.greet",
            Arity::Exactly(1),
            "my.greet(name) -> str",
            "Greets the caller.",
            |_ctx, args| Ok(Value::str(format!("hello, {}", args[0]))),
        );
    }
}
```

Then regenerate VS Code autocomplete metadata with:

```sh
cargo run -p cadmium -- stdlib --json > editors/vscode-cadmium/stdlib.json
```
