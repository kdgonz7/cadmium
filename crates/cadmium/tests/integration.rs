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
    assert!(dis.contains("ini.parse"));
}

#[test]
fn default_stdlib_json_exports_all_families() {
    let json = default_stdlib().to_json();
    for expected in ["channel", "converge", "perf.start", "ini.parse", "ini.parse_file", "str.to", "math.sqrt"] {
        assert!(json.contains(&format!("\"{expected}\"")), "missing {expected} in stdlib json");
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
