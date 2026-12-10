//! Language-level tests: source → IR → VM, asserting on captured output.

use cadmium_vm::{Runtime, RuntimeConfig, Stdlib, VmError};

fn run_with(src: &str, lib: Stdlib) -> Result<String, String> {
    let module = cadmium_lang::compile(src).map_err(|e| format!("compile: {e}"))?;
    let cfg = RuntimeConfig { capture_output: true, ..RuntimeConfig::default() };
    let rt = Runtime::new(module, lib, cfg).map_err(|e| e.to_string())?;
    rt.run().map_err(|e| e.to_string())?;
    Ok(rt.captured_output())
}

fn run(src: &str) -> String {
    match run_with(src, Stdlib::with_defaults()) {
        Ok(o) => o,
        Err(e) => panic!("program failed: {e}\n{src}"),
    }
}

fn fails(src: &str) -> String {
    run_with(src, Stdlib::with_defaults()).expect_err("program should fail")
}

#[test]
fn math_and_printing() {
    assert_eq!(run("println(1 + 2 * 3, \" \", 2 ** 10, \" \", 7 / 2, \" \", 7.0 / 2, \" \", -7 % 3);"), "7 1024 3 3.5 -1\n");
    let x = "let a = 6; let b = 7; println(a * b, \" \", a ** 2 + b ** 2, \" \", (a + b) * (a - b));";
    assert_eq!(run(x), "42 85 -13\n");
    assert_eq!(run("print(\"a\"); print(1); println();"), "a1\n");
}

#[test]
fn strings_comparisons_and_logic() {
    assert_eq!(run("println(\"n=\" + 3, \" \", \"a\" < \"b\", \" \", 1 == 1.0, \" \", !null);"), "n=3 true true true\n");
    assert_eq!(run("let x = null; println(x || \"dflt\", \" \", 0 && \"yes\", \" \", false && boom());"), "dflt yes false\n");
}

#[test]
fn variables_are_channels_and_assignment_sends() {
    assert_eq!(run("let x = 1; x = x + 1; x += 10; println(x);"), "12\n");
    assert_eq!(run("let x = 1; let x = x + 1; println(x);"), "2\n");
}

#[test]
fn closures_share_captured_cells() {
    let src = r#"
        let n = 0;
        let inc = || -> { n += 1; };
        inc(); inc(); inc();
        println(n);
        let add = |a, b| -> a + b;
        println(add(2, 3));
        let outer = || -> { let inner = || -> { n = n * 10; }; inner(); };
        outer();
        println(n);
    "#;
    assert_eq!(run(src), "3\n5\n30\n");
}

#[test]
fn functions_and_recursion() {
    let src = r#"
        fn fib(n) { if n < 2 { return n; } return fib(n - 1) + fib(n - 2); }
        fn apply(f, x) { return f(x); }
        println(fib(20));
        println(apply(fib, 10));
        println(apply(|v| -> v * 2, 21));
    "#;
    assert_eq!(run(src), "6765\n55\n42\n");
}

#[test]
fn loops_break_continue() {
    let src = r#"
        let i = 0; let sum = 0;
        while true {
            i += 1;
            if i > 10 { break; }
            if i % 2 == 0 { continue; }
            sum += i;
        }
        println(sum);
    "#;
    assert_eq!(run(src), "25\n");
}

#[test]
fn if_capture_binds_non_null() {
    let src = r#"
        fn maybe(x) { if x { return x * 2; } return null; }
        if (maybe(4)) | v | { println("got ", v); } else { println("none"); }
        if (maybe(false)) | v | { println("got ", v); } else { println("none"); }
    "#;
    assert_eq!(run(src), "got 8\nnone\n");
}

#[test]
fn loop_cells_are_fresh_per_iteration() {
    let src = r#"
        let fs = cadm.list.of();
        let i = 0;
        let last = null;
        while i < 3 { let j = i * 10; if i == 1 { last = || -> j; } i += 1; }
        println(last());
    "#;
    assert_eq!(run(src), "10\n");
}

#[test]
fn runtime_errors_carry_context() {
    let e = fails("let a = 1 / (1 - 1);");
    assert!(e.contains("division by zero") && e.contains("<main>"), "{e}");
    assert!(fails("println(1 - \"a\");").contains("cannot apply"));
    assert!(fails("let x = 5; x();").contains("cannot call"));
    assert!(fails("let x = 5; x.nope();").contains("no method `nope`"));
    assert!(fails("cadm.assert(1 == 2, \"math is broken\");").contains("math is broken"));
    assert!(fails("fn f() { return f(); } f();").contains("stack overflow"));
    assert!(fails("let f = |a| -> a; f();").contains("expects 1"));
    assert!(fails("cadm.read_incoming();").contains("inside a channel worker"));
}

#[test]
fn unknown_builtins_and_bad_arity_fail_at_load() {
    assert!(fails("cadm.nope();").contains("unknown builtin `nope`"));
    assert!(fails("cadm.channel(1, 2, 3, 4);").contains("takes 0 to 3 arguments"));
}

#[test]
fn shared_buffers_are_reference_counted_plain_buffers_move_or_clone() {
    let src = r#"
        #[cadm_enable(shared_channel_state)]
        let c = cadm.channel();
        let shared m = cadm.buffer(b"data");
        let plain = cadm.buffer(b"data");
        let before = cadm.refs(m);
        c.send(m); c.send(m);
        let after = cadm.refs(m);
        println("shared: ", after - before);
        let pb = cadm.refs(plain);
        c.send(cadm.clone(plain));
        println("cloned: ", cadm.refs(plain) - pb);
        println(cadm.type_of(c.try_recv()), " ", c.len());
        c.try_recv(); c.try_recv();
        println("released: ", cadm.refs(m) == before);
    "#;
    assert_eq!(run(src), "shared: 2\ncloned: 0\nbytes 2\nreleased: true\n");
}

#[test]
fn channel_policies_from_the_language() {
    let src = r#"
        let q = cadm.channel("queue", 4);
        let mx = cadm.channel("mutex");
        let lt = cadm.channel("latest");
        let dn = cadm.channel("drop_newest", 2);
        let i = 0;
        while i < 5 { q.send(i); mx.send(i); lt.send(i); dn.send(i); i += 1; }
        // mutex keeps the first, latest keeps the last, drop_newest keeps the first two
        println(q.len(), " ", mx.try_recv(), " ", lt.try_recv(), " ", dn.len());
        println(mx.stat("dropped"), " ", lt.stat("dropped"), " ", dn.stat("dropped"), " ", dn.stat("sent"));
    "#;
    // q has cap 4 with blocking policy, so only send 4 to it
    let src = src.replace("q.send(i);", "if i < 4 { q.send(i); }");
    assert_eq!(run(&src), "4 0 4 2\n4 4 3 5\n");
}

#[test]
fn bits_are_read_one_at_a_time() {
    let src = r#"
        let c = cadm.channel();
        c.send(b"\xa0");
        let out = "";
        let i = 0;
        while i < 8 { if c.read_bit() { out += "1"; } else { out += "0"; } i += 1; }
        println(out);
    "#;
    assert_eq!(run(src), "10100000\n");
}

#[test]
fn spec_example_runs_end_to_end() {
    let src = r#"
        #[cadm_enable(shared_channel_state)]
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
        cadm.converge(x, y);
        println("done");
    "#;
    let out = run(src);
    assert!(out.contains("Received bytes: hello, world!\n"), "{out}");
    assert_eq!(out.matches("Received bytes").count(), 1, "{out}");
    assert!(out.contains("Hello, waiting for useful responses!"));
    assert!(out.ends_with("done\n"));
}

#[test]
fn workers_on_all_exec_modes_process_messages() {
    for exec in ["thread", "round_robin", "lottery"] {
        let src = format!(
            r#"
            let inbox = cadm.channel("queue", 64, "{exec}");
            let results = cadm.channel("queue", 64);
            inbox.run_worker(|| -> {{
                while true {{
                    if (cadm.read_incoming()) | n | {{ results.send(n * n); }}
                }}
            }});
            let i = 1;
            while i <= 5 {{ inbox.send(i); i += 1; }}
            cadm.converge(inbox);
            let total = 0;
            while (results.try_recv()) | r | {{ total += r; }}
            println(total);
            "#
        );
        // `while (...) | r |` is not a language form; use a manual drain loop instead.
        let src = src.replace(
            "while (results.try_recv()) | r | { total += r; }",
            "let going = true; while going { if (results.try_recv()) | r | { total += r; } else { going = false; } }",
        );
        assert_eq!(run(&src), "55\n", "exec mode {exec}");
    }
}

#[test]
fn worker_errors_surface_through_converge() {
    let src = r#"
        let c = cadm.channel();
        c.run_worker(|| -> { let z = 1 / 0; });
        cadm.converge(c);
    "#;
    let e = fails(src);
    assert!(e.contains("division by zero") && e.contains("worker"), "{e}");
}

#[test]
fn converge_closes_channels_so_late_sends_report_false() {
    let src = r#"
        let c = cadm.channel();
        c.run_worker(|| -> { while true { cadm.read_incoming(); } });
        c.send(1);
        cadm.converge(c);
        println(c.is_closed(), " ", c.send(2), " ", c.stat("received"));
    "#;
    assert_eq!(run(src), "true false 1\n");
}

#[test]
fn many_workers_fan_in_through_one_channel() {
    let src = r#"
        let sink = cadm.channel("queue", 1024);
        let total = 0;
        let consumer = cadm.channel();
        consumer.run_worker(|| -> {
            while true { if (sink.poll()) | v | { total += v; } }
        });
        let i = 0;
        while i < 4 {
            let p = cadm.channel("queue", 8, "round_robin");
            let base = i * 100;
            p.run_worker(|| -> { let k = 0; while k < 10 { sink.send(base + k); k += 1; } });
            cadm.converge(p);
            i += 1;
        }
        cadm.converge(consumer);
        println(total, " ", sink.len(), " ", sink.stat("sent"), " ", sink.stat("received"));
    "#;
    assert_eq!(run(src), "6180 0 40 40\n");
}

#[test]
fn perf_builtins_measure_time() {
    let src = r#"
        let t0 = cadm.perf.now();
        cadm.perf.start("nap");
        cadm.sleep(5);
        let ns = cadm.perf.stop("nap");
        println(ns >= 5000000, " ", cadm.perf.now() > t0, " ", cadm.perf.count("nap"), " ", cadm.perf.total("nap") == ns);
        println(cadm.str.contains(cadm.perf.report(), "nap"));
        cadm.perf.reset();
        println(cadm.perf.count("nap"));
    "#;
    assert_eq!(run(src), "true true 1 true\ntrue\n0\n");
    assert!(fails("cadm.perf.stop(\"never\");").contains("was not started"));
}

#[test]
fn text_and_collection_builtins() {
    let src = r#"
        let b = cadm.str.from("héllo", "utf-8");
        println(cadm.len(b), " ", cadm.str.to(b, "utf-8"), " ", cadm.str.upper("abc"), " ", cadm.str.trim("  x "));
        let parts = cadm.str.split("a,b,c", ",");
        println(parts, " ", parts.get(1), " ", parts.get(9), " ", cadm.len(parts));
        println(cadm.math.sqrt(16), " ", cadm.math.floor(2.7), " ", cadm.math.max(3, 9), " ", cadm.math.abs(-4));
        println(cadm.to_int("42") + 1, " ", cadm.to_float("1.5"), " ", cadm.type_of(1.5));
    "#;
    assert_eq!(run(src), "6 héllo ABC x\n[\"a\", \"b\", \"c\"] b null 3\n4.0 2 9 4\n43 1.5 float\n");
    assert!(fails("cadm.str.to(b\"\\xff\", \"utf-8\");").contains("invalid utf-8"));
    assert!(fails("cadm.str.to(b\"a\", \"klingon\");").contains("unsupported encoding"));
}

#[test]
fn stdlib_is_extensible() {
    use cadmium_vm::{Arity, StdModule, Value};
    struct Shout;
    impl StdModule for Shout {
        fn name(&self) -> &'static str {
            "shout"
        }
        fn install(&self, lib: &mut Stdlib) {
            lib.register("shout.loud", Arity::Exactly(1), "loud(s) -> str", "Uppercases with !", |_c, a| {
                Ok(Value::str(format!("{}!", a[0].to_string().to_uppercase())))
            });
            lib.register("str.shout", Arity::Exactly(1), "shout()", "method form", |_c, a| {
                Ok(Value::str(format!("{}!!", a[0])))
            });
        }
    }
    let mut lib = Stdlib::with_defaults();
    lib.install(&Shout);
    assert_eq!(run_with("println(cadm.shout.loud(\"hi\"));", lib.clone()), Ok("HI!\n".to_string()));
    assert_eq!(run_with("let s = \"yo\"; println(cadm.shout.loud(\"hi\"), \" \", s.shout());", lib), Ok("HI! yo!!\n".to_string()));
}

#[test]
fn bytecode_roundtrip_executes_identically() {
    let src = "let x = 3; fn sq(n) { return n * n; } println(sq(x) + 1);";
    let module = cadmium_lang::compile(src).unwrap();
    let bytes = {
        use cadmium_ir::Backend;
        cadmium_ir::CadmiumVmBackend.emit(&module).unwrap()
    };
    let decoded = cadmium_ir::bytecode::decode(&bytes).unwrap();
    let cfg = RuntimeConfig { capture_output: true, ..RuntimeConfig::default() };
    let rt = Runtime::new(decoded, Stdlib::with_defaults(), cfg).unwrap();
    rt.run().unwrap();
    assert_eq!(rt.captured_output(), "10\n");
}

#[test]
fn vm_error_variants_display() {
    assert!(VmError::ChannelClosed.to_string().contains("closed"));
    assert!(VmError::Load("x".into()).to_string().starts_with("load error"));
}

#[test]
fn await_incoming_and_await_bit_park_until_messages_arrive() {
    let src = r#"
        let c = cadm.channel("queue", 32);
        let out = cadm.channel("queue", 32);
        c.run_worker(|| -> {
            while true {
                let v = cadm.await_incoming();
                out.send(v * 3);
            }
        });
        c.send(4);
        c.send(7);
        cadm.converge(c);
        println(out.await_recv() + out.await_recv());

        let bc = cadm.channel("queue", 8);
        let bits = "";
        bc.run_worker(|| -> {
            while true {
                if cadm.await_bit() { bits += "1"; } else { bits += "0"; }
            }
        });
        bc.send(b"\xc0");
        cadm.converge(bc);
        println(bits);
    "#;
    assert_eq!(run(src), "33\n11000000\n");
}

#[test]
fn many_await_incoming_workers_converge_cleanly() {
    let src = r#"
        let sink = cadm.channel("queue", 512);
        let sum = 0;
        let agg = cadm.channel("queue", 64);
        agg.run_worker(|| -> {
            while true {
                if (cadm.read_incoming()) | v | { sum += v; }
            }
        });
        let workers = cadm.channel("queue", 32);
        let i = 0;
        while i < 8 {
            let w = cadm.channel("queue", 16, "round_robin");
            w.run_worker(|| -> {
                while true {
                    let n = cadm.await_incoming();
                    agg.send(n + 1);
                }
            });
            w.send(i);
            w.send(i);
            workers.send(w);
            i += 1;
        }
        let j = 0;
        while j < 8 {
            let w = workers.await_recv();
            cadm.converge(w);
            j += 1;
        }
        cadm.converge(agg);
        println(sum);
    "#;
    // 2 * sum(i+1 for i in 0..8) = 2 * 36 = 72
    assert_eq!(run(src), "72\n");
}

#[test]
fn pi_calculus_capabilities_are_enforced() {
    let src = r#"
        let ch = cadm.channel();
        let tx = cadm.pi.sender(ch);
        let rx = ch.receiver();
        tx.send(42);
        println(rx.try_recv());
    "#;
    assert_eq!(run(src), "42\n");

    assert!(fails("let c = cadm.channel(); let tx = c.sender(); tx.try_recv();").contains("send-only"));
    assert!(fails("let c = cadm.channel(); let tx = c.sender(); tx.recv();").contains("send-only"));
    assert!(fails("let c = cadm.channel(); let tx = c.sender(); tx.run_worker(|| -> {});").contains("send-only"));
    assert!(fails("let c = cadm.channel(); let rx = c.receiver(); rx.send(1);").contains("receive-only"));
    assert!(fails("let c = cadm.channel(); let tx = c.sender(); tx.receiver();").contains("send-only"));
    assert!(fails("let c = cadm.channel(); let rx = c.receiver(); rx.sender();").contains("receive-only"));
}

#[test]
fn pi_calculus_request_reply_and_async() {
    let src = r#"
        let srv = cadm.channel("queue", 16);
        srv.run_worker(|| -> {
            while true {
                let req = cadm.await_incoming();
                let n = cadm.pi.payload(req);
                cadm.pi.reply(req, n * n);
            }
        });
        let r1 = cadm.pi.request(srv.sender(), 6);
        let fut = cadm.pi.request_async(srv.sender(), 9);
        let r2 = fut.await_recv();
        cadm.converge(srv);
        println(r1, " ", r2);
    "#;
    assert_eq!(run(src), "36 81\n");
    assert!(fails("let srv = cadm.channel(); let r = cadm.pi.request_async(srv, 1); r.send(2);").contains("receive-only"));
    assert!(fails("let srv = cadm.channel(); srv.close(); cadm.pi.request(srv, 1);").contains("closed"));
}

#[test]
fn pi_calculus_fan_in_fan_out_and_select() {
    let src = r#"
        // fan_in from 3 sources into 1 sink
        let s1 = cadm.channel("queue", 8);
        let s2 = cadm.channel("queue", 8);
        let s3 = cadm.channel("queue", 8);
        let sink = cadm.channel("queue", 32);
        cadm.pi.fan_in(cadm.list.of(s1.receiver(), s2.receiver(), s3.receiver()), sink.sender());

        let total = 0;
        sink.run_worker(|| -> {
            while true {
                if (cadm.read_incoming()) | v | { total += v; }
            }
        });
        s1.send(10); s2.send(20); s3.send(30);
        cadm.converge(s1, s2, s3, sink);
        println("fan_in=", total);

        // fan_out round_robin
        let src = cadm.channel("queue", 16);
        let t1 = cadm.channel("queue", 16);
        let t2 = cadm.channel("queue", 16);
        cadm.pi.fan_out(src.receiver(), cadm.list.of(t1.sender(), t2.sender()), "round_robin");
        src.send(1); src.send(2); src.send(3); src.send(4);
        cadm.converge(src);
        println("rr=", t1.await_recv() + t1.await_recv(), ",", t2.await_recv() + t2.await_recv());

        // fan_out broadcast
        let bsrc = cadm.channel("queue", 16);
        let b1 = cadm.channel("queue", 16);
        let b2 = cadm.channel("queue", 16);
        cadm.pi.fan_out(bsrc, cadm.list.of(b1, b2), "broadcast");
        bsrc.send("hi");
        cadm.converge(bsrc);
        println("bc=", b1.await_recv(), ",", b2.await_recv());

        // pi.select
        let a = cadm.channel();
        let b = cadm.channel();
        b.send(99);
        let picked = cadm.pi.select(cadm.list.of(a.receiver(), b.receiver()));
        println("sel=", picked.get(0), ":", picked.get(1));
    "#;
    assert_eq!(run(src), "fan_in=60\nrr=4,6\nbc=hi,hi\nsel=1:99\n");
}

#[test]
fn move_semantics_enforce_single_ownership_on_data_structures() {
    // 1. Moving Bytes, List, Map via send, let, assignment, and pi.request invalidates source.
    assert!(fails("let ch = cadm.channel(); let buf = cadm.buffer(b\"x\"); ch.send(buf); println(buf);")
        .contains("use of moved value"));
    assert!(fails("let xs = cadm.list.of(1, 2); let ys = xs; println(xs);")
        .contains("use of moved value"));
    assert!(fails("let xs = cadm.list.of(1, 2); let ys = null; ys = xs; println(xs.len());")
        .contains("use of moved value"));
    assert!(fails("let doc = cadm.str.split(\"a,b\", \",\"); let ch = cadm.channel(); ch.send(doc); doc.get(0);")
        .contains("use of moved value"));
    assert!(fails("let srv = cadm.channel(); srv.run_worker(|| -> { while true { let r = cadm.await_incoming(); cadm.pi.reply(r, 1); } }); let m = cadm.list.of(1); cadm.pi.request(srv, m); cadm.converge(srv); println(m);")
        .contains("use of moved value"));

    // Map move check (INI produces a Map)
    let map_move = r#"
        let srv = cadm.channel();
        srv.run_worker(|| -> { while true { let r = cadm.await_incoming(); cadm.pi.reply(r, cadm.pi.payload(r)); } });
        let cfg = cadm.list.of("k", "v");
        let back = cadm.pi.request(srv, cfg);
        cadm.converge(srv);
        println(back);
    "#;
    assert_eq!(run(map_move), "[\"k\", \"v\"]\n");

    // 2. Re-assigning after a move restores the variable; cadm.clone preserves the original.
    let src = r#"
        let ch = cadm.channel();
        let xs = cadm.list.of(1, 2, 3);
        ch.send(cadm.clone(xs));
        println("kept=", xs.len());
        ch.send(xs);
        xs = cadm.list.of(9);
        println("restored=", xs.get(0), " recv=", ch.await_recv().len(), " ", ch.await_recv().len());
    "#;
    assert_eq!(run(src), "kept=3\nrestored=9 recv=3 3\n");

    // 3. Copy types (int, str, chan) and `let shared` buffers remain usable after send/assign.
    let copy_ok = r#"
        #[cadm_enable(shared_channel_state)]
        let ch = cadm.channel();
        let n = 42;
        let s = "ok";
        let shared sh = cadm.buffer(b"shared");
        let n2 = n;
        ch.send(n); ch.send(s); ch.send(sh);
        println(n, " ", n2, " ", s, " ", cadm.str.to(sh, "utf-8"));
    "#;
    assert_eq!(run(copy_ok), "42 42 ok shared\n");
}

#[test]
fn extended_string_and_collection_builtins() {
    let src = r#"
        let s = "  hello world  ";
        println("|", s.trim_start(), "|", s.trim_end(), "|");
        println(s.trim().starts_with("hel"), " ", s.trim().ends_with("rld"));
        println(cadm.str.index_of("abc=def", "="), " ", cadm.str.index_of("abc", "="));
        println(cadm.str.slice("héllo", 1, 4), " ", cadm.str.char_at("héllo", 1), " ", cadm.str.char_at("x", 5));
        println(cadm.str.lines("a\r\nb\nc"));

        let l = cadm.list.new();
        l = l.push(10);
        l = l.push(20);
        l = l.set(1, 99);
        println(l);

        let m1 = cadm.map.new();
        m1 = m1.set("a", 1);
        m1 = m1.set("b", 2);
        let m2 = cadm.map.new().set("b", 20).set("c", 3);
        let merged = cadm.map.merge(m1, m2);
        println(merged.entries());
    "#;
    assert_eq!(
        run(src),
        "|hello world  |  hello world|\ntrue true\n3 -1\néll é null\n[\"a\", \"b\", \"c\"]\n[10, 99]\n[[\"a\", 1], [\"b\", 20], [\"c\", 3]]\n"
    );
}

#[test]
fn obj_module_supports_typed_objects_and_methods() {
    let src = r#"
        fn make_counter(start) {
            let o = cadm.obj.from("Counter", cadm.map.new().set("val", start));
            o = cadm.obj.set(o, "inc", |self, by| -> cadm.obj.set(self, "val", cadm.obj.get(self, "val") + by));
            o = cadm.obj.set(o, "get_val", |self| -> cadm.obj.get(self, "val", 0));
            return o;
        }
        let c = make_counter(10);
        println(cadm.obj.type(c), " ", cadm.obj.is(c, "Counter"), " ", cadm.obj.is(c, "Other"));
        println(cadm.obj.get(c, "missing", 99), " ", cadm.obj.fields(c));
        c = cadm.obj.call(c, "inc", 5);
        c = cadm.obj.call(c, "inc", 7);
        println(cadm.obj.call(c, "get_val"));
        let c2 = cadm.obj.with(c, cadm.map.new().set("tag", "v1").set("__type__", "Hijack"));
        println(cadm.obj.type(c2), " ", cadm.obj.get(c2, "tag"));
        let c3 = cadm.obj.remove(c2, "tag");
        println(cadm.obj.get(c3, "tag"));
    "#;
    assert_eq!(
        run(src),
        "Counter true false\n99 [\"get_val\", \"inc\", \"val\"]\n22\nCounter v1\nnull\n"
    );
    assert!(fails("let o = cadm.obj.new(\"A\"); cadm.obj.set(o, \"__type__\", \"B\");").contains("__type__"));
    assert!(fails("let o = cadm.obj.new(\"A\"); cadm.obj.remove(o, \"__type__\");").contains("__type__"));
    assert!(fails("let o = cadm.obj.new(\"A\"); cadm.obj.call(o, \"nope\");").contains("not found"));
}

#[test]
fn fs_and_path_modules_manage_files_and_dirs() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let src = format!(
        r#"
        let base = cadm.path.join(cadm.fs.temp_dir(), "cadm_fs_test_{uniq}");
        let sub = cadm.path.join(base, "sub");
        cadm.fs.mkdir(sub);
        println(cadm.fs.exists(sub), " ", cadm.fs.is_dir(sub));

        let f1 = cadm.path.join(sub, "hello.txt");
        cadm.fs.write(f1, "hello");
        cadm.fs.append(f1, " world");
        println(cadm.fs.is_file(f1), " ", cadm.fs.read(f1));
        println(cadm.bytes.len(cadm.fs.read_bytes(f1)), " ", cadm.fs.stat(f1).get("size"));

        let f2 = cadm.path.join(sub, "copy.txt");
        let copied = cadm.fs.copy(f1, f2);
        let f3 = cadm.path.join(sub, "moved.txt");
        cadm.fs.rename(f2, f3);
        println(copied, " ", cadm.fs.list_dir(sub));
        println(cadm.path.basename(f3), " ", cadm.path.ext(f3), " ", cadm.path.basename(cadm.path.dirname(f3)));

        cadm.fs.remove(f1);
        cadm.fs.remove_dir(base);
        println(cadm.fs.exists(base));
    "#
    );
    assert_eq!(
        run(&src),
        "true true\ntrue hello world\n11 11\n11 [\"hello.txt\", \"moved.txt\"]\nmoved.txt txt sub\nfalse\n"
    );
}

#[test]
fn env_json_and_extended_collection_builtins() {
    let src = r#"
        println(cadm.len(cadm.env.os()) > 0, " ", cadm.env.cpus() >= 1, " ", cadm.len(cadm.env.cwd()) > 0);
        println(cadm.env.get("CADMIUM_DEFINITELY_UNSET_VAR_XYZ", "fallback"));

        let obj = cadm.obj.from("Job", cadm.map.new().set("id", 7).set("tags", cadm.list.of("fast", "safe")));
        let encoded = cadm.json.stringify(obj);
        let decoded = cadm.json.parse(encoded);
        println(cadm.obj.is(decoded, "Job"), " ", decoded.get("id"), " ", decoded.get("tags").get(1));

        let uni = cadm.json.parse("{\"s\":\"a\\n\\u00e9\\ud83d\\ude00\",\"n\":-3.5,\"ok\":true,\"z\":null}");
        println(uni.get("n"), " ", uni.get("ok"), " ", uni.get("z") == null, " ", cadm.str.contains(uni.get("s"), "é"));

        let xs = cadm.list.of(1, 2, 3, 4);
        println(xs.slice(1, 3), " ", xs.reverse(), " ", xs.contains(3), " ", xs.join("-"));
        println(cadm.list.concat(cadm.list.of(1), cadm.list.of(2, 3)));

        let m = cadm.map.new().set("b", 2).set("a", 1).remove("b");
        println(m.values());
    "#;
    assert_eq!(
        run(src),
        "true true true\nfallback\ntrue 7 safe\n-3.5 true true true\n[2, 3] [4, 3, 2, 1] true 1-2-3-4\n[1, 2, 3]\n[1]\n"
    );
    assert!(fails("cadm.json.parse(\"{bad}\");").contains("json.parse"));
    assert!(fails("cadm.json.stringify(cadm.channel());").contains("json.stringify"));
}

#[test]
fn rigorous_multi_stage_concurrent_pipeline() {
    let src = r#"
        let ingress = cadm.channel("queue", 64);
        let w0 = cadm.channel("queue", 32);
        let w1 = cadm.channel("queue", 32);
        let w2 = cadm.channel("queue", 32);
        let w3 = cadm.channel("queue", 32);
        let t0 = cadm.channel("queue", 32);
        let t1 = cadm.channel("queue", 32);
        let t2 = cadm.channel("queue", 32);
        let t3 = cadm.channel("queue", 32);
        let filtered = cadm.channel("queue", 64);
        let sink = cadm.channel("queue", 64);

        cadm.pi.fan_out(ingress.receiver(), cadm.list.of(w0.sender(), w1.sender(), w2.sender(), w3.sender()), "round_robin");
        w0.run_worker(|| -> { while true { let x = cadm.await_incoming(); t0.send(x * x); } });
        w1.run_worker(|| -> { while true { let x = cadm.await_incoming(); t1.send(x * x); } });
        w2.run_worker(|| -> { while true { let x = cadm.await_incoming(); t2.send(x * x); } });
        w3.run_worker(|| -> { while true { let x = cadm.await_incoming(); t3.send(x * x); } });
        cadm.pi.fan_in(cadm.list.of(t0.receiver(), t1.receiver(), t2.receiver(), t3.receiver()), filtered.sender());

        filtered.run_worker(|| -> {
            while true {
                let v = cadm.await_incoming();
                if v % 2 == 0 {
                    sink.send(v);
                }
            }
        });

        let sum = 0;
        let count = 0;
        sink.run_worker(|| -> {
            while true {
                if (cadm.read_incoming()) | v | {
                    sum += v;
                    count += 1;
                }
            }
        });

        let i = 1;
        while i <= 20 {
            ingress.send(i);
            i += 1;
        }
        cadm.converge(ingress);
        cadm.converge(w0, w1, w2, w3);
        cadm.converge(t0, t1, t2, t3);
        cadm.converge(filtered);
        cadm.converge(sink);
        println("sum=", sum, " count=", count);
    "#;
    assert_eq!(run(src), "sum=1540 count=10\n");
}

#[test]
fn rigorous_concurrent_rpc_pool() {
    let src = r#"
        let bus = cadm.channel("queue", 64);
        let r1 = cadm.channel("queue", 32);
        let r2 = cadm.channel("queue", 32);
        cadm.pi.fan_out(bus.receiver(), cadm.list.of(r1.sender(), r2.sender()), "round_robin");

        fn rpc_loop() {
            while true {
                let req = cadm.await_incoming();
                let x = cadm.pi.payload(req);
                cadm.pi.reply(req, x * 10 + 1);
            }
        }
        r1.run_worker(rpc_loop);
        r2.run_worker(rpc_loop);

        let futures = cadm.list.new();
        let i = 0;
        while i < 20 {
            futures = futures.push(cadm.pi.request_async(bus.sender(), i));
            i += 1;
        }
        let total = 0;
        let j = 0;
        while j < futures.len() {
            total += futures.get(j).await_recv();
            j += 1;
        }
        cadm.converge(bus);
        cadm.converge(r1, r2);
        println("rpc_total=", total);
    "#;
    assert_eq!(run(src), "rpc_total=1920\n");
}

#[test]
fn rigorous_bit_level_protocol_framing() {
    let src = r#"
        let wire = cadm.channel("queue", 8);
        let decoded = cadm.channel("queue", 4);
        wire.run_worker(|| -> {
            while true {
                let hdr = "";
                let i = 0;
                while i < 4 {
                    if cadm.await_bit() { hdr += "1"; } else { hdr += "0"; }
                    i += 1;
                }
                let body = "";
                let j = 0;
                while j < 12 {
                    if cadm.await_bit() { body += "1"; } else { body += "0"; }
                    j += 1;
                }
                decoded.send(cadm.obj.from("Frame", cadm.map.new().set("hdr", hdr).set("body", body)));
            }
        });
        wire.send(b"\xb4\x5f");
        cadm.converge(wire);
        let frame = decoded.await_recv();
        println(cadm.obj.type(frame), " hdr=", frame.get("hdr"), " body=", frame.get("body"));
    "#;
    assert_eq!(run(src), "Frame hdr=1011 body=010001011111\n");
}

#[test]
fn rigorous_algorithms_quicksort_hof_and_mutual_recursion() {
    let src = r#"
        fn is_even(n) { if n == 0 { return true; } return is_odd(n - 1); }
        fn is_odd(n) { if n == 0 { return false; } return is_even(n - 1); }

        fn list_map(xs, f) {
            let out = cadm.list.new();
            let i = 0;
            while i < xs.len() { out = out.push(f(xs.get(i))); i += 1; }
            return out;
        }
        fn list_filter(xs, pred) {
            let out = cadm.list.new();
            let i = 0;
            while i < xs.len() {
                let v = xs.get(i);
                if pred(v) { out = out.push(v); }
                i += 1;
            }
            return out;
        }
        fn list_reduce(xs, init, f) {
            let acc = init;
            let i = 0;
            while i < xs.len() { acc = f(acc, xs.get(i)); i += 1; }
            return acc;
        }
        fn qsort(xs) {
            if xs.len() <= 1 { return xs; }
            let pivot = xs.get(0);
            let rest = xs.slice(1, xs.len());
            let lo = list_filter(rest, |x| -> x < pivot);
            let hi = list_filter(rest, |x| -> x >= pivot);
            return cadm.list.concat(qsort(lo), cadm.list.concat(cadm.list.of(pivot), qsort(hi)));
        }

        let sorted = qsort(cadm.list.of(9, 3, 7, 1, 8, 2, 6, 5, 4));
        let evens = list_filter(sorted, is_even);
        let doubled = list_map(evens, |x| -> x * 2);
        let sum = list_reduce(doubled, 0, |a, b| -> a + b);
        println(sorted.join(","), " | ", doubled.join(","), " | sum=", sum);
    "#;
    assert_eq!(run(src), "1,2,3,4,5,6,7,8,9 | 4,8,12,16 | sum=40\n");
}

#[test]
fn rigorous_three_hop_move_and_concurrent_shared_refcounts() {
    let src = r#"
        #[cadm_enable(shared_channel_state)]
        let c1 = cadm.channel("queue", 8);
        let c2 = cadm.channel("queue", 8);
        let c3 = cadm.channel("queue", 8);
        let out = cadm.channel("queue", 8);

        c1.run_worker(|| -> { while true { let v = cadm.await_incoming(); c2.send(v); } });
        c2.run_worker(|| -> { while true { let v = cadm.await_incoming(); c3.send(v); } });
        c3.run_worker(|| -> { while true { let v = cadm.await_incoming(); out.send(v); } });

        let packet = cadm.obj.from("Packet", cadm.map.new().set("seq", 77));
        c1.send(packet);
        cadm.converge(c1);
        cadm.converge(c2);
        cadm.converge(c3);
        let arrived = out.await_recv();
        println(cadm.obj.type(arrived), " seq=", arrived.get("seq"));

        let shared blob = cadm.buffer(b"shared-concurrent");
        let base_refs = cadm.refs(blob);
        let w1 = cadm.channel("queue", 8);
        let w2 = cadm.channel("queue", 8);
        let lengths = cadm.channel("queue", 8);
        w1.run_worker(|| -> { while true { let b = cadm.await_incoming(); lengths.send(b.len()); } });
        w2.run_worker(|| -> { while true { let b = cadm.await_incoming(); lengths.send(b.len()); } });
        w1.send(blob);
        w2.send(blob);
        cadm.converge(w1, w2);
        println("lens=", lengths.await_recv(), ",", lengths.await_recv(), " refs_restored=", cadm.refs(blob) == base_refs);
    "#;
    assert_eq!(run(src), "Packet seq=77\nlens=17,17 refs_restored=true\n");
}

#[test]
fn first_class_namespaces_object_fields_and_methods() {
    let src = r#"
        // First-class namespace objects and builtin function values
        let j = cadm.json;
        let parse_fn = j.parse;
        let parsed = parse_fn("{\"user\":{\"name\":\"ada\",\"role\":\"admin\"},\"score\":99}");
        println(cadm.type_of(j), " ", cadm.type_of(parse_fn));
        println(parsed.user.name, " ", parsed.user.role, " ", parsed.score);

        // Direct method calls on objects without obj.call
        fn make_acc(init) {
            let o = cadm.obj.from("Acc", cadm.map.new().set("total", init));
            o = o.set("add", |self, x| -> self.set("total", self.total + x));
            return o;
        }
        let a = make_acc(10);
        a = a.add(5);
        a = a.add(20);
        println(a.total);
    "#;
    assert_eq!(run(src), "namespace fn\nada admin 99\n35\n");
}

#[test]
fn bootstrapped_nested_namespaces_and_builtins() {
    let src = r#"
        let stats = cadm.namespace("math.stats", "Statistics helpers");
        stats.define("sum", |xs| -> {
            let acc = 0;
            let i = 0;
            while i < xs.len() { acc += xs.get(i); i += 1; }
            return acc;
        });
        cadm.define("math.stats.mean", |xs| -> cadm.math.stats.sum(xs) / xs.len());
        cadm.define("iter.map", |xs, f| -> {
            let out = cadm.list.new();
            let i = 0;
            while i < xs.len() { out = out.push(f(xs.get(i))); i += 1; }
            return out;
        });

        println(stats.doc(), " | has_sum=", stats.has("sum"), " | keys=", stats.keys());
        let data = cadm.iter.map(cadm.list.of(1, 2, 3, 4), |x| -> x * 10);
        println("sum=", cadm.math.stats.sum(data), " mean=", cadm.math.stats.mean(data));

        // Bootstrapped builtins are also callable from channel workers.
        let ch = cadm.channel("queue", 8);
        let out = cadm.channel("queue", 8);
        ch.run_worker(|| -> {
            while true {
                let xs = cadm.await_incoming();
                out.send(cadm.math.stats.mean(xs));
            }
        });
        ch.send(cadm.list.of(10, 20, 30));
        cadm.converge(ch);
        println("worker_mean=", out.await_recv());
    "#;
    assert_eq!(
        run(src),
        "Statistics helpers | has_sum=true | keys=[\"mean\", \"sum\"]\nsum=100 mean=25\nworker_mean=20\n"
    );
    assert!(fails("cadm.define(\"json.parse.bad\", 1);").contains("member already exists"));
}
