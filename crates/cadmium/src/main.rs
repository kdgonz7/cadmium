use cadmium::{
    compile_to_bytecode, default_runtime_stdlib_entries, default_runtime_stdlib_json,
    run_bytecode, run_source,
};
use cadmium_chan::Exec;
use cadmium_ir::{bytecode, Backend, TextBackend};
use cadmium_vm::RuntimeConfig;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

fn usage() {
    eprintln!(
        "\
Cadmium CLI

Usage:
  cadmium run <file.cadm | file.cdmv> [--lanes N]
  cadmium compile <file.cadm> [-o <out.cdmv>]
  cadmium disasm <file.cadm | file.cdmv>
  cadmium ini <file.ini> [--workers N] [--exec thread|round_robin|lottery] [--bench]
  cadmium stdlib [--json] [-o <out>]
  cadmium help"
    );
}

fn is_bytecode_path(path: &Path, bytes: &[u8]) -> bool {
    path.extension().and_then(|s| s.to_str()) == Some("cdmv") || bytes.starts_with(bytecode::MAGIC)
}

fn parse_usize(val: &str, flag: &str) -> Result<usize, String> {
    val.parse::<usize>()
        .ok()
        .filter(|&n| n > 0)
        .ok_or_else(|| format!("{flag} expects a positive integer, got {val:?}"))
}

fn cmd_run(args: &[String]) -> Result<(), String> {
    let mut file: Option<&str> = None;
    let mut cfg = RuntimeConfig::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--lanes" => {
                i += 1;
                let val = args.get(i).ok_or("--lanes requires a value")?;
                cfg.lanes = parse_usize(val, "--lanes")?;
            }
            arg if arg.starts_with('-') => return Err(format!("unknown flag {arg:?}")),
            arg => {
                if file.is_some() {
                    return Err(format!("unexpected extra argument {arg:?}"));
                }
                file = Some(arg);
            }
        }
        i += 1;
    }
    let path_str = file.ok_or("run requires a <file.cadm | file.cdmv> argument")?;
    let path = Path::new(path_str);
    let bytes = std::fs::read(path).map_err(|e| format!("failed to read {path_str}: {e}"))?;
    if is_bytecode_path(path, &bytes) {
        run_bytecode(&bytes, cfg)?;
    } else {
        let src = String::from_utf8(bytes).map_err(|e| format!("{path_str} is not valid UTF-8: {e}"))?;
        run_source(&src, cfg)?;
    }
    Ok(())
}

fn cmd_compile(args: &[String]) -> Result<(), String> {
    let mut file: Option<&str> = None;
    let mut out: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => {
                i += 1;
                let val = args.get(i).ok_or("-o requires an output path")?;
                out = Some(PathBuf::from(val));
            }
            arg if arg.starts_with('-') => return Err(format!("unknown flag {arg:?}")),
            arg => {
                if file.is_some() {
                    return Err(format!("unexpected extra argument {arg:?}"));
                }
                file = Some(arg);
            }
        }
        i += 1;
    }
    let path_str = file.ok_or("compile requires a <file.cadm> argument")?;
    let src = std::fs::read_to_string(path_str).map_err(|e| format!("failed to read {path_str}: {e}"))?;
    let bytecode = compile_to_bytecode(&src)?;
    let out_path = out.unwrap_or_else(|| Path::new(path_str).with_extension("cdmv"));
    std::fs::write(&out_path, &bytecode)
        .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;
    println!("wrote {} ({} bytes)", out_path.display(), bytecode.len());
    Ok(())
}

fn cmd_disasm(args: &[String]) -> Result<(), String> {
    let path_str = args.first().ok_or("disasm requires a <file.cadm | file.cdmv> argument")?;
    if args.len() > 1 {
        return Err(format!("unexpected argument {:?}", args[1]));
    }
    let path = Path::new(path_str);
    let bytes = std::fs::read(path).map_err(|e| format!("failed to read {path_str}: {e}"))?;
    let module = if is_bytecode_path(path, &bytes) {
        bytecode::decode(&bytes).map_err(|e| e.to_string())?
    } else {
        let src = String::from_utf8(bytes).map_err(|e| format!("{path_str} is not valid UTF-8: {e}"))?;
        cadmium::compile(&src)?
    };
    let text = TextBackend.emit(&module).map_err(|e| e.to_string())?;
    print!("{}", String::from_utf8_lossy(&text));
    Ok(())
}

fn cmd_ini(args: &[String]) -> Result<(), String> {
    let mut file: Option<&str> = None;
    let mut workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let mut exec = Exec::RoundRobin;
    let mut bench = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--workers" => {
                i += 1;
                let val = args.get(i).ok_or("--workers requires a value")?;
                workers = parse_usize(val, "--workers")?;
            }
            "--exec" => {
                i += 1;
                let val = args.get(i).ok_or("--exec requires a value")?;
                exec = Exec::parse(val)
                    .ok_or_else(|| format!("unknown exec mode {val:?} (expected thread, round_robin, lottery)"))?;
            }
            "--bench" => bench = true,
            arg if arg.starts_with('-') => return Err(format!("unknown flag {arg:?}")),
            arg => {
                if file.is_some() {
                    return Err(format!("unexpected extra argument {arg:?}"));
                }
                file = Some(arg);
            }
        }
        i += 1;
    }
    let path_str = file.ok_or("ini requires a <file.ini> argument")?;
    let text = std::fs::read_to_string(path_str).map_err(|e| format!("failed to read {path_str}: {e}"))?;
    let start = Instant::now();
    let doc = cadmium_ini::parse_parallel(&text, workers, exec).map_err(|e| format!("ini parse error: {e}"))?;
    let elapsed = start.elapsed();

    for sec in doc.sections() {
        if sec.is_empty() {
            println!("[<global>]");
        } else {
            println!("[{sec}]");
        }
        if let Some(entries) = doc.section(sec) {
            for (k, v) in entries {
                println!("  {k} = {v}");
            }
        }
    }
    if bench {
        eprintln!(
            "parsed {} section(s), {} entries with {} worker(s) ({}) in {:.3}ms",
            doc.sections().len(),
            doc.entry_count(),
            workers,
            exec.name(),
            elapsed.as_secs_f64() * 1000.0
        );
    }
    Ok(())
}

fn cmd_stdlib(args: &[String]) -> Result<(), String> {
    let mut json = false;
    let mut out: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "-o" | "--output" => {
                i += 1;
                let val = args.get(i).ok_or("-o requires an output path")?;
                out = Some(PathBuf::from(val));
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
        i += 1;
    }
    let content = if json {
        default_runtime_stdlib_json()
    } else {
        let mut s = String::new();
        for (path, sig, doc) in default_runtime_stdlib_entries() {
            s.push_str(&format!("{:<24} {:<36} {}\n", path, sig, doc));
        }
        s
    };
    if let Some(path) = out {
        std::fs::write(&path, content.as_bytes())
            .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    } else {
        print!("{content}");
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
        return ExitCode::from(1);
    }
    let res = match args[0].as_str() {
        "run" => cmd_run(&args[1..]),
        "compile" => cmd_compile(&args[1..]),
        "disasm" => cmd_disasm(&args[1..]),
        "ini" => cmd_ini(&args[1..]),
        "stdlib" => cmd_stdlib(&args[1..]),
        "help" | "--help" | "-h" => {
            usage();
            return ExitCode::SUCCESS;
        }
        other => Err(format!("unknown subcommand {other:?}")),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}
