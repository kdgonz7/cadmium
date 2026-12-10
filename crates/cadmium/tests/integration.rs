use cadmium::{compile_to_bytecode, default_stdlib, disassemble, run_bytecode, run_source};
use cadmium_vm::RuntimeConfig;

fn cap_cfg() -> RuntimeConfig {
    RuntimeConfig { capture_output: true, ..RuntimeConfig::default() }
}

#[test]
fn ini_and_perf_builtins_work_in_cadmium_scripts() {
    let src = r#"
        let raw = "root = ok\n[server]\nhost = 0.0.0.0\nport : 9090\n[db]\nurl = \"sqlite://app.db\"\n";
        cadm.perf.start("ini_parse");
        let doc = cadm.ini.parse(raw, 2, "round_robin");
        let elapsed = cadm.perf.stop("ini_parse");
        println(cadm.ini.get(doc, "", "root"));
        println(cadm.ini.get(doc, "server", "port"));
        println(cadm.ini.get(doc, "db", "url"));
        println(cadm.ini.sections(doc));
        println(elapsed >= 0, " ", cadm.perf.count("ini_parse"));
    "#;
    let rt = run_source(src, cap_cfg()).unwrap();
    let out = rt.captured_output();
    assert_eq!(
        out,
        "ok\n9090\nsqlite://app.db\n[\"\", \"db\", \"server\"]\ntrue 1\n"
    );
}

#[test]
fn bytecode_roundtrip_with_default_stdlib() {
    let src = r#"
        let doc = cadm.ini.parse("[app]\nname = cadmium\n");
        println(cadm.ini.get(doc, "app", "name"));
    "#;
    let bytes = compile_to_bytecode(src).unwrap();
    let rt = run_bytecode(&bytes, cap_cfg()).unwrap();
    assert_eq!(rt.captured_output(), "cadmium\n");
    let dis = disassemble(src).unwrap();
    assert!(dis.contains("ini") && dis.contains("parse"));
}

#[test]
fn default_stdlib_json_exports_all_families() {
    let json = default_stdlib().to_json();
    for expected in [
        "\"namespaces\"",
        "\"channel\"",
        "\"converge\"",
        "\"perf\"",
        "\"ini\"",
        "\"parse_file\"",
        "\"str\"",
        "\"math\"",
        "\"sqrt\"",
        "\"json\"",
        "\"obj\"",
        "\"fs\"",
        "\"pi\"",
    ] {
        assert!(json.contains(expected), "missing {expected} in stdlib json");
    }
}

#[test]
fn example_hello_runs_via_umbrella() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/hello.cadm")).unwrap();
    let rt = run_source(&src, cap_cfg()).unwrap();
    let out = rt.captured_output();
    assert!(out.contains("Received bytes: hello, world!"), "{out}");
}

#[test]
fn example_ini_bench_runs_via_umbrella() {
    let sample_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/sample.ini")
        .replace('\\', "/");
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/ini_bench.cadm"))
        .unwrap()
        .replace("examples/sample.ini", &sample_path);
    let rt = run_source(&src, cap_cfg()).unwrap();
    let out = rt.captured_output();
    assert!(out.contains("Sections:"), "{out}");
    assert!(out.contains("ini_parse_file"), "{out}");
}

#[test]
fn example_channels_runs_via_umbrella() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/channels.cadm")).unwrap();
    let rt = run_source(&src, cap_cfg()).unwrap();
    let out = rt.captured_output();
    assert!(out.contains("mutex kept="), "{out}");
    assert!(out.contains("shared refs"), "{out}");
}

#[test]
fn example_pi_calculus_runs_via_umbrella() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/pi_calculus.cadm")).unwrap();
    let rt = run_source(&src, cap_cfg()).unwrap();
    let out = rt.captured_output();
    assert_eq!(out, "fan_out/fan_in sum=100\nrpc reply len=4\n");
}

#[test]
fn map_move_semantics_enforced_with_ini_doc() {
    let src = r#"
        let doc = cadm.ini.parse("[s]\nk = v\n");
        let ch = cadm.channel();
        ch.send(doc);
        println(cadm.ini.get(doc, "s", "k"));
    "#;
    let err = match run_source(src, cap_cfg()) {
        Err(e) => e,
        Ok(_) => panic!("expected move error"),
    };
    assert!(err.contains("use of moved value"), "{err}");
}

#[test]
fn real_world_concurrent_directory_ini_and_json_pipeline() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let src = format!(
        r#"
        let root = cadm.path.join(cadm.fs.temp_dir(), "cadm_realworld_{uniq}");
        let manifests = cadm.path.join(root, "manifests");
        cadm.fs.mkdir(manifests);

        // Seed mixed INI and JSON service manifests using Cadmium's fs & json stdlib.
        cadm.fs.write(cadm.path.join(manifests, "auth.ini"), "[service]\nname = auth\nport = 7001\n");
        cadm.fs.write(cadm.path.join(manifests, "billing.ini"), "[service]\nname = billing\nport = 7002\n");
        cadm.fs.write(
            cadm.path.join(manifests, "gateway.json"),
            cadm.json.stringify(cadm.map.new().set("name", "gateway").set("port", 8080))
        );

        let files = cadm.fs.list_dir(manifests);
        let jobs = cadm.channel("queue", 16);
        let w1 = cadm.channel("queue", 16);
        let w2 = cadm.channel("queue", 16);
        let reports = cadm.channel("queue", 16);

        cadm.pi.fan_out(jobs.receiver(), cadm.list.of(w1.sender(), w2.sender()), "round_robin");

        fn parse_worker(dir, out_tx) {{
            while true {{
                let fname = cadm.await_incoming();
                let full = cadm.path.join(dir, fname);
                let ext = cadm.path.ext(fname);
                let rep = cadm.obj.new("ServiceReport");
                if ext == "ini" {{
                    let doc = cadm.ini.parse_file(full, 2, "round_robin");
                    rep = cadm.obj.set(rep, "name", cadm.ini.get(doc, "service", "name"));
                    rep = cadm.obj.set(rep, "port", cadm.to_int(cadm.ini.get(doc, "service", "port")));
                }} else {{
                    let data = cadm.json.parse(cadm.fs.read(full));
                    rep = cadm.obj.set(rep, "name", data.get("name"));
                    rep = cadm.obj.set(rep, "port", data.get("port"));
                }}
                rep = cadm.obj.set(rep, "bytes", cadm.fs.stat(full).get("size"));
                out_tx.send(rep);
            }}
        }}

        let rtx = reports.sender();
        w1.run_worker(|| -> {{ parse_worker(manifests, rtx); }});
        w2.run_worker(|| -> {{ parse_worker(manifests, rtx); }});

        cadm.perf.start("scan");
        let i = 0;
        while i < files.len() {{
            jobs.send(files.get(i));
            i += 1;
        }}
        cadm.converge(jobs);
        cadm.converge(w1, w2);
        let elapsed_ns = cadm.perf.stop("scan");

        let by_name = cadm.map.new();
        let port_sum = 0;
        let k = 0;
        while k < files.len() {{
            let rep = reports.await_recv();
            port_sum += rep.get("port");
            by_name = by_name.set(rep.get("name"), rep);
            k += 1;
        }}

        let summary_path = cadm.path.join(root, "summary.json");
        let summary = cadm.obj.from("Summary", cadm.map.new()
            .set("count", by_name.len())
            .set("port_sum", port_sum)
            .set("services", by_name));
        cadm.fs.write(summary_path, cadm.json.stringify(summary));

        let roundtrip = cadm.json.parse(cadm.fs.read(summary_path));
        println(
            cadm.obj.is(roundtrip, "Summary"), " ",
            roundtrip.get("count"), " ",
            roundtrip.get("port_sum"), " ",
            roundtrip.get("services").get("gateway").get("port"), " ",
            elapsed_ns >= 0
        );

        cadm.fs.remove_dir(root);
        println("cleaned=", !cadm.fs.exists(root));
    "#
    );
    let rt = run_source(&src, cap_cfg()).unwrap();
    assert_eq!(rt.captured_output(), "true 3 22083 8080 true\ncleaned=true\n");
}

#[test]
fn bootstrap_cadm_stdlib_module_into_user_program() {
    let std_lib_src = r#"
        cadm.namespace("algos.seq", "Sequence algorithms written in Cadmium");
        cadm.define("algos.seq.range", |start, end| -> {
            let out = cadm.list.new();
            let i = start;
            while i < end { out = out.push(i); i += 1; }
            return out;
        });
        cadm.define("algos.seq.reduce", |xs, init, f| -> {
            let acc = init;
            let i = 0;
            while i < xs.len() { acc = f(acc, xs.get(i)); i += 1; }
            return acc;
        });
    "#;
    let user_src = r#"
        let nums = cadm.algos.seq.range(1, 11);
        let total = cadm.algos.seq.reduce(nums, 0, |a, b| -> a + b);
        let ch = cadm.channel("queue", 4);
        let out = cadm.channel("queue", 4);
        ch.run_worker(|| -> {
            while true {
                let l = cadm.await_incoming();
                out.send(cadm.algos.seq.reduce(l, 1, |a, b| -> a * b));
            }
        });
        ch.send(cadm.algos.seq.range(1, 6));
        cadm.converge(ch);
        println("sum=", total, " fact5=", out.await_recv());
    "#;
    let rt = cadmium::bootstrap_and_run(&[std_lib_src], user_src, cap_cfg()).unwrap();
    assert_eq!(rt.captured_output(), "sum=55 fact5=120\n");
}
