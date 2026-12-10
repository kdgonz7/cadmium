use cadmium::{default_runtime_stdlib_entries, default_runtime_stdlib_json, run_source};
use cadmium_vm::RuntimeConfig;

fn cap_cfg() -> RuntimeConfig {
    RuntimeConfig { capture_output: true, ..RuntimeConfig::default() }
}

fn run(src: &str) -> String {
    match run_source(src, cap_cfg()) {
        Ok(rt) => rt.captured_output(),
        Err(e) => panic!("cadmium program failed: {e}\n--- SOURCE ---\n{src}"),
    }
}

#[test]
fn flow_fan_in_multiplexes_and_closes_when_all_sources_finish() {
    let out = run(r#"
        // Empty fan-in closes immediately
        let empty_fi = cadm.flow.fan_in(cadm.list.new());
        cadm.assert(empty_fi.collect().len() == 0, "empty fan_in should yield []");

        // Multi-producer channel fan-in
        let p1 = cadm.channel("queue", 8);
        let p2 = cadm.channel("queue", 8);
        let p3 = cadm.channel("queue", 8);

        let w1 = cadm.channel("queue", 1);
        let w2 = cadm.channel("queue", 1);
        let w3 = cadm.channel("queue", 1);

        w1.run_worker(|| -> { p1.send(10); p1.send(11); p1.close(); return null; });
        w2.run_worker(|| -> { cadm.sleep(5); p2.send(20); p2.send(21); p2.close(); return null; });
        w3.run_worker(|| -> { p3.send(30); p3.send(31); p3.close(); return null; });

        let fi = cadm.flow.fan_in(cadm.list.of(p1, p2, p3));
        let items = cadm.iter.sort(fi.collect());
        println(items, " sum=", cadm.iter.sum(items));
    "#);
    assert_eq!(out, "[10, 11, 20, 21, 30, 31] sum=123\n");
}

#[test]
fn flow_fan_out_and_distribute() {
    let out = run(r#"
        // Fan-out broadcasts cloned maps safely to 3 independent receivers
        let src = cadm.flow.from_list(cadm.list.of(
            cadm.map.new().set("id", 1),
            cadm.map.new().set("id", 2),
            cadm.map.new().set("id", 3)
        ));
        let fo = cadm.flow.fan_out(src, 3);
        let c0 = cadm.flow.collect(fo.get(0));
        let c1 = cadm.flow.collect(fo.get(1));
        let c2 = cadm.flow.collect(fo.get(2));
        cadm.assert(c0.len() == 3 && c1.len() == 3 && c2.len() == 3);
        println("fan_out=", c0.get(2).id, ",", c1.get(1).id, ",", c2.get(0).id);

        // Distribute balances items round-robin across 3 channels
        let src2 = cadm.flow.from_list(cadm.iter.range(0, 9));
        let dist = cadm.flow.distribute_cap(src2, 3, 16);
        let d0 = cadm.flow.collect(dist.get(0));
        let d1 = cadm.flow.collect(dist.get(1));
        let d2 = cadm.flow.collect(dist.get(2));
        println("dist=", d0, "|", d1, "|", d2);
    "#);
    assert_eq!(
        out,
        "fan_out=3,2,1\ndist=[0, 3, 6]|[1, 4, 7]|[2, 5, 8]\n"
    );
}

#[test]
fn flow_worker_pool_pipeline_filter_batch() {
    let out = run(r#"
        // Pipeline + filter + batch
        let raw = cadm.flow.from_list(cadm.iter.range(1, 10));
        let piped = cadm.flow.pipeline(raw, cadm.list.of(
            |x| -> x * 2,
            |x| -> x + 1
        ));
        let filtered = cadm.flow.filter_chan(piped, |x| -> x > 10);
        // values > 10: 11, 13, 15, 17, 19 -> batched in groups of 2 => [11,13], [15,17], [19]
        let batched = cadm.flow.batch(filtered, 2);
        let batches = cadm.flow.collect(batched);
        println("batches=", batches);

        // WorkerPool processes 8 jobs concurrently across 4 workers
        let pool = cadm.flow.worker_pool(4, |n| -> n * n);
        pool.submit_all(cadm.iter.range(1, 9));
        let res = cadm.iter.sort(pool.close_and_collect());
        println("pool=", res, " sum=", cadm.iter.sum(res));
    "#);
    assert_eq!(
        out,
        "batches=[[11, 13], [15, 17], [19]]\npool=[1, 4, 9, 16, 25, 36, 49, 64] sum=204\n"
    );
}

#[test]
fn flow_pubsub_broadcasts_and_prunes_closed_subscribers() {
    let out = run(r#"
        let bus = cadm.flow.pubsub();
        let s1 = bus.subscribe();
        let s2 = bus.subscribe_cap(8);
        cadm.assert(bus.subscriber_count() == 2);

        let d1 = bus.publish("alpha");
        cadm.assert(d1 == 2);
        s2.close();
        let d2 = bus.publish("beta");
        cadm.assert(d2 == 1);
        cadm.assert(bus.subscriber_count() == 1);

        bus.close();
        println("s1=", cadm.flow.collect(s1), " s2=", cadm.flow.collect(s2));
    "#);
    assert_eq!(out, "s1=[\"alpha\", \"beta\"] s2=[\"alpha\"]\n");
}

#[test]
fn sync_mutex_semaphore_wait_group_once_atomic() {
    let out = run(r#"
        // Atomic + WaitGroup + Mutex + Semaphore + Once
        let counter = cadm.sync.atomic(0);
        let once = cadm.sync.once();
        let mtx = cadm.sync.mutex();
        let sem = cadm.sync.semaphore(2);
        let max_active = cadm.sync.atomic(0);
        let active = cadm.sync.atomic(0);
        let wg = cadm.sync.wait_group();

        let shared_box = cadm.channel("queue", 1);
        shared_box.send(cadm.list.new());

        let init_runs = cadm.sync.atomic(0);
        wg.add(6);

        let i = 0;
        while i < 6 {
            let idx = i;
            let w = cadm.channel("queue", 1);
            w.run_worker(|| -> {
                let tag = once.do(|| -> {
                    init_runs.add(1);
                    return "initialized";
                });
                cadm.assert(tag == "initialized");

                sem.with_permit(|| -> {
                    let cur = active.add(1);
                    max_active.update(|m| -> cadm.math.max(m, cur));
                    cadm.sleep(3);
                    active.add(-1);
                    return null;
                });

                mtx.with_lock(|| -> {
                    let xs = shared_box.await_recv();
                    xs = cadm.list.push(xs, idx);
                    shared_box.send(xs);
                    return null;
                });

                counter.add(1);
                wg.done();
                return null;
            });
            i += 1;
        }

        wg.wait();
        cadm.assert(init_runs.get() == 1, "once.do must execute initializer exactly once");
        cadm.assert(max_active.get() <= 2, "semaphore(2) must bound concurrent active count <= 2");
        cadm.assert(counter.compare_and_swap(6, 42));
        cadm.assert(!counter.compare_and_swap(6, 99));

        let seen = cadm.iter.sort(shared_box.await_recv());
        println("seen=", seen, " counter=", counter.get(), " once=", once.is_done());

        wg.close();
        once.close();
        counter.close();
        active.close();
        max_active.close();
        init_runs.close();
    "#);
    assert_eq!(out, "seen=[0, 1, 2, 3, 4, 5] counter=42 once=true\n");
}

#[test]
fn context_cancel_propagation_timeout_and_values() {
    let out = run(r#"
        let bg = cadm.context.background();
        cadm.assert(!bg.is_cancelled() && bg.err() == null);

        let root = cadm.context.with_cancel();
        let req_ctx = cadm.context.with_value(root, "trace_id", "abc-123");
        let child = cadm.context.with_parent_cancel(req_ctx);
        let child_val = cadm.context.with_value(child, "user", "alice");

        cadm.assert(child_val.value("trace_id") == "abc-123");
        cadm.assert(child_val.value("user") == "alice");
        cadm.assert(child_val.value("missing") == null);

        // Cancel root and verify propagation to child via wait()
        let w = cadm.channel("queue", 1);
        w.run_worker(|| -> {
            cadm.sleep(10);
            root.cancel("shutting down");
            return null;
        });
        child_val.wait();
        cadm.assert(child_val.is_cancelled());

        // Timeout context cancels automatically
        let timed = cadm.context.with_timeout(20);
        timed.wait();
        println("root=", root.err(), " child=", child.err(), " timed=", timed.err());
    "#);
    assert_eq!(
        out,
        "root=shutting down child=shutting down timed=context deadline exceeded\n"
    );
}

#[test]
fn iter_algorithms_sort_group_chunk_zip_reduce() {
    let out = run(r#"
        let nums = cadm.iter.range(1, 7);
        let evens = cadm.iter.filter(nums, |x| -> x % 2 == 0);
        let sq = cadm.iter.map(evens, |x| -> x * x);
        let prod = cadm.iter.reduce(evens, 1, |a, b| -> a * b);
        cadm.assert(cadm.iter.any(nums, |x| -> x == 5));
        cadm.assert(cadm.iter.all(evens, |x| -> x % 2 == 0));
        cadm.assert(cadm.iter.find(nums, |x| -> x > 4) == 5);

        let zipped = cadm.iter.zip(cadm.list.of("a", "b"), cadm.list.of(1, 2, 3));
        let chunks = cadm.iter.chunk(cadm.iter.range(0, 5), 2);
        let flat = cadm.iter.flatten(chunks);
        let uniq = cadm.iter.unique(cadm.list.of(3, 1, 2, 1, 3, 4));
        let sorted = cadm.iter.sort(cadm.list.of(5, 1, 4, 2, 3));
        let grouped = cadm.iter.group_by(cadm.iter.range(1, 6), |x| -> {
            if x % 2 == 0 { return "even"; }
            return "odd";
        });
        let desc = cadm.iter.sort_by(cadm.list.of(1, 4, 2), |a, b| -> b - a);
        let down = cadm.iter.range_step(10, 0, -3);

        println("sq=", sq, " prod=", prod, " sum=", cadm.iter.sum(sq));
        println("zip=", zipped, " flat=", flat, " uniq=", uniq);
        println("sorted=", sorted, " desc=", desc, " down=", down);
        println("even=", grouped.even, " odd=", grouped.odd);
    "#);
    assert_eq!(
        out,
        "sq=[4, 16, 36] prod=48 sum=56\n\
         zip=[[\"a\", 1], [\"b\", 2]] flat=[0, 1, 2, 3, 4] uniq=[3, 1, 2, 4]\n\
         sorted=[1, 2, 3, 4, 5] desc=[4, 2, 1] down=[10, 7, 4, 1]\n\
         even=[2, 4] odd=[1, 3, 5]\n"
    );
}

#[test]
fn result_monadic_combinators_and_retry() {
    let out = run(r#"
        let r1 = cadm.result.ok(21)
            .map(|x| -> x * 2)
            .and_then(|x| -> cadm.result.ok(x + 8));
        cadm.assert(r1.is_ok() && !r1.is_err() && r1.unwrap() == 50);

        let r2 = cadm.result.err("bad input").map(|x| -> x + 1);
        cadm.assert(r2.is_err() && r2.error == "bad input" && r2.unwrap_or(99) == 99);

        let attempts = cadm.sync.atomic(0);
        let recovered = cadm.result.retry(4, 1, |n| -> {
            attempts.set(n);
            if n < 3 {
                return cadm.result.err("transient");
            }
            return cadm.result.ok("ready on " + cadm.to_str(n));
        });
        let exhausted = cadm.result.retry(2, 0, |n| -> {
            return cadm.result.err("fail-" + cadm.to_str(n));
        });
        println(recovered.unwrap(), " | ", exhausted.error, " | tries=", attempts.get());
        attempts.close();
    "#);
    assert_eq!(out, "ready on 3 | fail-2 | tries=3\n");
}

#[test]
fn strings_utilities_work_end_to_end() {
    let out = run(r#"
        println(
            cadm.strings.pad_left("42", 5, "0"), "|",
            cadm.strings.pad_right("go", 5, "."), "|",
            cadm.strings.reverse("cadmium"), "|",
            cadm.strings.truncate("hello world", 8, "..."), "|",
            cadm.strings.count("banana", "ana"), "|",
            cadm.strings.words("  hello\tworld\n cadmium  "), "|",
            cadm.strings.join_map(cadm.iter.range(1, 4), "-", |x| -> x * 10), "|",
            cadm.strings.lines("a\r\nb\nc")
        );
    "#);
    assert_eq!(
        out,
        "00042|go...|muimdac|hello...|1|[\"hello\", \"world\", \"cadmium\"]|10-20-30|[\"a\", \"b\", \"c\"]\n"
    );
}

#[test]
fn real_world_concurrent_etl_pipeline() {
    let out = run(r#"
        let ctx = cadm.context.with_timeout(2000);
        let processed = cadm.sync.atomic(0);

        // Two independent shard channels feeding a fan_in multiplexer
        let shard_a = cadm.flow.from_list(cadm.list.of("  auth:12  ", "billing:40", "ignore_bad"));
        let shard_b = cadm.flow.from_list(cadm.list.of("auth:8", "  search:25 ", "billing:10"));
        let merged = cadm.flow.fan_in(cadm.list.of(shard_a, shard_b));

        // Trim + filter valid "dept:cost" records in concurrent channel stages
        let trimmed = cadm.flow.map_chan(merged.out, |line| -> line.trim());
        let valid = cadm.flow.filter_chan(trimmed, |line| -> line.contains(":"));

        // Fan out records into a 3-worker parsing pool
        let pool = cadm.flow.worker_pool(3, |rec| -> {
            cadm.assert(!ctx.is_cancelled(), "pipeline timed out");
            let parts = rec.split(":");
            processed.add(1);
            return cadm.map.new()
                .set("dept", parts.get(0))
                .set("cost", cadm.to_int(parts.get(1)));
        });

        let pumper = cadm.channel("queue", 1);
        pumper.run_worker(|| -> {
            while true {
                let r = valid.recv_ok();
                if !r.ok {
                    break;
                }
                pool.submit(r.value);
            }
            pool.close();
            return null;
        });

        let rows = pool.collect();
        let by_dept = cadm.iter.group_by(rows, |row| -> row.dept);
        let depts = cadm.iter.sort(by_dept.keys());
        let summary = cadm.strings.join_map(depts, ", ", |dept| -> {
            let entries = by_dept.get(dept);
            let total = cadm.iter.reduce(entries, 0, |acc, item| -> acc + item.cost);
            return dept + "=" + cadm.to_str(total);
        });

        println("count=", processed.get(), " ", summary);
    "#);
    assert_eq!(out, "count=5 auth=20, billing=50, search=25\n");
}

#[test]
fn runtime_stdlib_json_exports_all_20_namespaces() {
    let json = default_runtime_stdlib_json();
    for expected in [
        "\"bytes\"",
        "\"chan\"",
        "\"context\"",
        "\"env\"",
        "\"flow\"",
        "\"fs\"",
        "\"ini\"",
        "\"iter\"",
        "\"json\"",
        "\"list\"",
        "\"map\"",
        "\"math\"",
        "\"obj\"",
        "\"path\"",
        "\"perf\"",
        "\"pi\"",
        "\"result\"",
        "\"str\"",
        "\"strings\"",
        "\"sync\"",
        "\"fan_in\"",
        "\"worker_pool\"",
        "\"wait_group\"",
        "\"with_timeout\"",
        "flow.fan_in(sources) -> FlowFanIn",
        "sync.wait_group() -> WaitGroup",
    ] {
        assert!(json.contains(expected), "missing {expected} in runtime stdlib json");
    }

    let entries = default_runtime_stdlib_entries();
    assert!(
        entries.iter().any(|(path, sig, _)| path == "flow.fan_in" && sig.contains("FlowFanIn")),
        "default_runtime_stdlib_entries should expose flow.fan_in metadata"
    );
}
