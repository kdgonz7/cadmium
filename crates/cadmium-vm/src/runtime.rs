//! The shared runtime: loaded program, standard library, scheduler, workers, output.

use crate::interp::Interp;
use crate::perf::Perf;
use crate::stdlib::{Builtin, Stdlib};
use crate::value::{Closure, NamespaceObj, Value, VmChannel, VmError, VmResult};
use cadmium_chan::{Exec, Scheduler, TaskHandle};
use cadmium_ir::{Const, Instr, Module};
use std::collections::HashSet;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct RuntimeConfig {
    /// Lanes in the pool used by `round_robin` / `lottery` channels.
    pub lanes: usize,
    /// How long `read_incoming` waits for a message before returning `null`.
    pub poll: Duration,
    /// Capture `print`/`println` output in memory instead of writing to stdout.
    pub capture_output: bool,
    pub max_frames: usize,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        RuntimeConfig { lanes: cpus.max(4), poll: Duration::from_millis(5), capture_output: false, max_frames: 50_000 }
    }
}

/// Book-keeping for one worker bound to a channel.
pub struct WorkerState {
    pub channel: Arc<VmChannel>,
    /// True while the worker is parked waiting for input.
    pub idle: AtomicBool,
    pub done: AtomicBool,
    pub error: Mutex<Option<String>>,
    pub task: Mutex<Option<TaskHandle>>,
}

pub struct CodeUnit {
    pub module: Module,
    pub consts: Vec<Value>,
    pub resolved: Vec<Option<Builtin>>,
}

pub struct Runtime {
    pub module: Module,
    pub main_unit: Arc<CodeUnit>,
    pub stdlib: Stdlib,
    pub root: Arc<NamespaceObj>,
    pub cfg: RuntimeConfig,
    pub sched: Scheduler,
    pub perf: Perf,
    workers: Mutex<Vec<Arc<WorkerState>>>,
    /// Bumped on every successful send/receive; used by `converge` to detect quiescence.
    activity: AtomicU64,
    stdout: Mutex<()>,
    captured: Mutex<Vec<u8>>,
}

impl Runtime {
    pub fn compile_unit(stdlib: &Stdlib, module: Module) -> VmResult<Arc<CodeUnit>> {
        module.verify().map_err(|e| VmError::Load(e.to_string()))?;
        let mut used = HashSet::new();
        for f in &module.functions {
            for i in &f.code {
                if let Instr::CallBuiltin { name, argc } = i {
                    used.insert((*name, *argc));
                }
            }
        }
        let mut resolved: Vec<Option<Builtin>> = vec![None; module.names.len()];
        for (idx, argc) in used {
            let name = &module.names[idx as usize];
            if let Some(b) = stdlib.get(name) {
                if !b.arity.accepts(argc as usize) {
                    return Err(VmError::Load(format!("builtin `{name}` takes {}, called with {argc}", b.arity)));
                }
                resolved[idx as usize] = Some(b.clone());
            }
        }
        let consts = module
            .consts
            .iter()
            .map(|c| match c {
                Const::Null => Value::Null,
                Const::Bool(b) => Value::Bool(*b),
                Const::Int(i) => Value::Int(*i),
                Const::Float(f) => Value::Float(*f),
                Const::Str(s) => Value::str(s),
                Const::Bytes(b) => Value::bytes(b.clone()),
            })
            .collect();
        Ok(Arc::new(CodeUnit { module, consts, resolved }))
    }

    /// Verifies the module and materializes the `cadm` root namespace.
    pub fn new(module: Module, stdlib: Stdlib, cfg: RuntimeConfig) -> VmResult<Arc<Runtime>> {
        let main_unit = Self::compile_unit(&stdlib, module.clone())?;
        let root = stdlib.root.materialize("cadm");
        Ok(Arc::new(Runtime {
            sched: Scheduler::new(cfg.lanes),
            module,
            main_unit,
            stdlib,
            root,
            cfg,
            perf: Perf::new(),
            workers: Mutex::new(vec![]),
            activity: AtomicU64::new(0),
            stdout: Mutex::new(()),
            captured: Mutex::new(vec![]),
        }))
    }

    /// Runs the entry function of the primary module on the calling thread.
    pub fn run(self: &Arc<Self>) -> VmResult<Value> {
        let mut it = Interp::new(self.clone(), None, None);
        it.run_function_in(self.main_unit.clone(), self.main_unit.module.entry, vec![], &[])
    }

    /// Compiles and runs an additional module (e.g. a bootstrap stdlib script) against this live runtime.
    pub fn run_module(self: &Arc<Self>, module: Module) -> VmResult<Value> {
        let unit = Self::compile_unit(&self.stdlib, module)?;
        let entry = unit.module.entry;
        let mut it = Interp::new(self.clone(), None, None);
        it.run_function_in(unit, entry, vec![], &[])
    }

    pub fn closure_arity(&self, c: &Closure) -> u32 {
        let unit = c.unit.as_ref().unwrap_or(&self.main_unit);
        unit.module.functions[c.func as usize].arity
    }

    /// Invokes a named top-level function on the calling thread.
    pub fn call_function(self: &Arc<Self>, name: &str, args: Vec<Value>) -> VmResult<Value> {
        let idx = self
            .main_unit
            .module
            .functions
            .iter()
            .position(|f| f.name == name)
            .ok_or_else(|| VmError::rt(format!("unknown function `{name}`")))? as u32;
        let mut it = Interp::new(self.clone(), None, None);
        it.run_function_in(self.main_unit.clone(), idx, args, &[])
    }

    // ---- output ---------------------------------------------------------------------

    pub fn write_out(&self, s: &str) {
        if self.cfg.capture_output {
            self.captured.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(s.as_bytes());
        } else {
            let _g = self.stdout.lock().unwrap_or_else(|e| e.into_inner());
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(s.as_bytes());
            let _ = out.flush();
        }
    }

    pub fn captured_output(&self) -> String {
        String::from_utf8_lossy(&self.captured.lock().unwrap_or_else(|e| e.into_inner())).into_owned()
    }

    // ---- activity / workers --------------------------------------------------------------

    pub fn bump_activity(&self) {
        self.activity.fetch_add(1, Ordering::SeqCst);
    }

    pub fn spawn_worker(self: &Arc<Self>, chan: Arc<VmChannel>, closure: Arc<Closure>) -> Arc<WorkerState> {
        self.spawn_native_worker(chan, move |rt, st| {
            let mut it = Interp::new(rt, Some(st.channel.clone()), Some(st));
            it.run_closure(&closure, vec![]).map(|_| ())
        })
    }

    pub fn spawn_native_worker<F>(self: &Arc<Self>, chan: Arc<VmChannel>, f: F) -> Arc<WorkerState>
    where
        F: FnOnce(Arc<Runtime>, Arc<WorkerState>) -> VmResult<()> + Send + 'static,
    {
        let state = Arc::new(WorkerState {
            channel: chan.clone(),
            idle: AtomicBool::new(false),
            done: AtomicBool::new(false),
            error: Mutex::new(None),
            task: Mutex::new(None),
        });
        self.workers.lock().unwrap_or_else(|e| e.into_inner()).push(state.clone());
        let (rt, st) = (self.clone(), state.clone());
        let handle = self.sched.spawn(
            chan.exec,
            Box::new(move || {
                match f(rt.clone(), st.clone()) {
                    Ok(()) | Err(VmError::ChannelClosed) => {}
                    Err(e) => *st.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.to_string()),
                }
                st.done.store(true, Ordering::SeqCst);
                rt.bump_activity();
            }),
        );
        *state.task.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
        state
    }

    /// Errors reported by workers so far (for programs that never call `converge`).
    pub fn worker_errors(&self) -> Vec<String> {
        self.workers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(|w| w.error.lock().unwrap_or_else(|e| e.into_inner()).clone())
            .collect()
    }

    /// Waits until the workers of `chans` are quiescent (finished, or parked with every
    /// channel drained, and no sends/receives for several polls), then closes the channels
    /// and waits for those workers to wind down. Returns the first worker error, if any.
    pub fn converge(&self, chans: &[Arc<VmChannel>]) -> VmResult<()> {
        let ids: HashSet<u64> = chans.iter().map(|c| c.id).collect();
        let ws: Vec<Arc<WorkerState>> = self
            .workers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|w| ids.contains(&w.channel.id))
            .cloned()
            .collect();

        let mut stable = 0;
        let mut last = self.activity.load(Ordering::SeqCst);
        loop {
            let act = self.activity.load(Ordering::SeqCst);
            let workers_quiet = ws.iter().all(|w| w.done.load(Ordering::SeqCst) || w.idle.load(Ordering::SeqCst));
            let queues_quiet = chans.iter().all(|c| {
                c.chan.is_empty() || !ws.iter().any(|w| w.channel.id == c.id && !w.done.load(Ordering::SeqCst))
            });
            if workers_quiet && queues_quiet && act == last {
                stable += 1;
                if stable >= 3 {
                    break;
                }
            } else {
                stable = 0;
            }
            last = act;
            std::thread::sleep(Duration::from_millis(2));
        }
        for c in chans {
            c.chan.close();
        }
        for w in &ws {
            while !w.done.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        self.workers.lock().unwrap_or_else(|e| e.into_inner()).retain(|w| !ws.iter().any(|x| Arc::ptr_eq(x, w)));
        for w in &ws {
            if let Some(e) = w.error.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                return Err(VmError::rt(format!("worker on chan#{} failed: {e}", w.channel.id)));
            }
        }
        Ok(())
    }

    pub fn exec_for(&self, mode: &str) -> Option<Exec> {
        Exec::parse(mode)
    }

    pub fn stdlib_to_json(&self) -> String {
        self.root.to_json()
    }

    pub fn stdlib_entries(&self) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        self.root.collect_entries("", &mut out);
        out
    }

    /// Closes any still-open worker channels and waits briefly for background actor loops to exit.
    pub fn shutdown(&self) {
        let ws = std::mem::take(&mut *self.workers.lock().unwrap_or_else(|e| e.into_inner()));
        for w in &ws {
            w.channel.chan.close();
        }
        let deadline = std::time::Instant::now() + Duration::from_millis(500);
        while std::time::Instant::now() < deadline {
            if ws.iter().all(|w| w.done.load(Ordering::SeqCst)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
