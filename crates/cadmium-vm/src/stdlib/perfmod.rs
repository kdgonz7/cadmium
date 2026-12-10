use super::*;

pub struct PerfModule;

impl StdModule for PerfModule {
    fn name(&self) -> &'static str {
        "perf"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.namespace("perf", "Monotonic clock and named stopwatches.", |ns| {
            ns.register("now", Arity::Exactly(0), "perf.now() -> int", "Monotonic nanoseconds since the runtime started.", |ctx, _a| {
                Ok(Value::Int(ctx.rt.perf.now_ns() as i64))
            });
            ns.register("start", Arity::Exactly(1), "perf.start(label)", "Starts the named stopwatch.", |ctx, a| {
                ctx.rt.perf.start(arg_str(a, 0, "perf.start")?);
                Ok(Value::Null)
            });
            ns.register("stop", Arity::Exactly(1), "perf.stop(label) -> int", "Stops the stopwatch, records the lap, returns elapsed nanoseconds.", |ctx, a| {
                ctx.rt.perf.stop(arg_str(a, 0, "perf.stop")?).map(|n| Value::Int(n as i64)).map_err(VmError::rt)
            });
            ns.register("count", Arity::Exactly(1), "perf.count(label) -> int", "Laps recorded for a stopwatch.", |ctx, a| {
                Ok(Value::Int(ctx.rt.perf.stat(arg_str(a, 0, "perf.count")?).map(|s| s.count).unwrap_or(0) as i64))
            });
            ns.register("total", Arity::Exactly(1), "perf.total(label) -> int", "Total nanoseconds over all laps.", |ctx, a| {
                Ok(Value::Int(ctx.rt.perf.stat(arg_str(a, 0, "perf.total")?).map(|s| s.total_ns).unwrap_or(0) as i64))
            });
            ns.register("report", Arity::Exactly(0), "perf.report() -> str", "Table of all stopwatches.", |ctx, _a| Ok(Value::str(ctx.rt.perf.report())));
            ns.register("reset", Arity::Exactly(0), "perf.reset()", "Clears all stopwatches.", |ctx, _a| {
                ctx.rt.perf.reset();
                Ok(Value::Null)
            });
        });
    }
}
