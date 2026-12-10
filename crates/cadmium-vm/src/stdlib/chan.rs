use super::*;
use cadmium_chan::{Config, Overflow, RecvStatus, SendOutcome};
use std::sync::atomic::Ordering;
use std::time::Instant;

pub struct ChanModule;

fn set_idle(ctx: &Ctx<'_>, v: bool) {
    if let Some(w) = ctx.worker {
        w.idle.store(v, Ordering::SeqCst);
    }
}

/// Non-blocking take, then a bounded wait (`cfg.poll`). Returns `null` when nothing arrived.
/// A closed and drained channel ends the worker via `ChannelClosed`.
fn poll_value(ctx: &Ctx<'_>, ch: &Arc<VmChannel>) -> VmResult<Value> {
    set_idle(ctx, false);
    if let Some(v) = ch.chan.try_recv() {
        ctx.rt.bump_activity();
        return Ok(v);
    }
    if ch.chan.is_closed() {
        return Err(VmError::ChannelClosed);
    }
    set_idle(ctx, true);
    match ch.chan.recv_timeout(ctx.rt.cfg.poll) {
        RecvStatus::Message(v) => {
            set_idle(ctx, false);
            ctx.rt.bump_activity();
            Ok(v)
        }
        RecvStatus::Empty => {
            // A worker ends once its own channel is closed and drained, even if it is
            // polling some other channel at the moment.
            match ctx.current {
                Some(cur) if cur.chan.is_closed() && cur.chan.is_empty() => Err(VmError::ChannelClosed),
                _ => Ok(Value::Null),
            }
        }
        RecvStatus::Closed => Err(VmError::ChannelClosed),
    }
}

fn poll_bit(ctx: &Ctx<'_>, ch: &Arc<VmChannel>) -> VmResult<Value> {
    set_idle(ctx, false);
    match ch.chan.try_recv_bit() {
        Ok(Some(b)) => {
            ctx.rt.bump_activity();
            return Ok(Value::Bool(b));
        }
        Ok(None) => {}
        Err(_) => return Err(VmError::ChannelClosed),
    }
    set_idle(ctx, true);
    match ch.chan.recv_bit_deadline(Some(Instant::now() + ctx.rt.cfg.poll)) {
        RecvStatus::Message(b) => {
            set_idle(ctx, false);
            ctx.rt.bump_activity();
            Ok(Value::Bool(b))
        }
        RecvStatus::Empty => Ok(Value::Null),
        RecvStatus::Closed => Err(VmError::ChannelClosed),
    }
}

fn await_value(ctx: &Ctx<'_>, ch: &Arc<VmChannel>) -> VmResult<Value> {
    set_idle(ctx, false);
    if let Some(v) = ch.chan.try_recv() {
        ctx.rt.bump_activity();
        return Ok(v);
    }
    if ch.chan.is_closed() {
        return Err(VmError::ChannelClosed);
    }
    set_idle(ctx, true);
    let r = ch.chan.recv();
    set_idle(ctx, false);
    match r {
        Ok(v) => {
            ctx.rt.bump_activity();
            Ok(v)
        }
        Err(_) => Err(VmError::ChannelClosed),
    }
}

fn make_recv_ok(ok: bool, val: Value) -> Value {
    let mut m = std::collections::BTreeMap::new();
    m.insert("ok".to_string(), Value::Bool(ok));
    m.insert("value".to_string(), val);
    Value::Map(Arc::new(m))
}

fn await_value_ok(ctx: &Ctx<'_>, ch: &Arc<VmChannel>) -> Value {
    set_idle(ctx, false);
    if let Some(v) = ch.chan.try_recv() {
        ctx.rt.bump_activity();
        return make_recv_ok(true, v);
    }
    if ch.chan.is_closed() {
        return make_recv_ok(false, Value::Null);
    }
    set_idle(ctx, true);
    let r = ch.chan.recv();
    set_idle(ctx, false);
    match r {
        Ok(v) => {
            ctx.rt.bump_activity();
            make_recv_ok(true, v)
        }
        Err(_) => make_recv_ok(false, Value::Null),
    }
}

fn await_bit(ctx: &Ctx<'_>, ch: &Arc<VmChannel>) -> VmResult<Value> {
    set_idle(ctx, false);
    match ch.chan.try_recv_bit() {
        Ok(Some(b)) => {
            ctx.rt.bump_activity();
            return Ok(Value::Bool(b));
        }
        Ok(None) => {}
        Err(_) => return Err(VmError::ChannelClosed),
    }
    set_idle(ctx, true);
    let r = ch.chan.recv_bit_deadline(None);
    set_idle(ctx, false);
    match r {
        RecvStatus::Message(b) => {
            ctx.rt.bump_activity();
            Ok(Value::Bool(b))
        }
        RecvStatus::Closed | RecvStatus::Empty => Err(VmError::ChannelClosed),
    }
}

fn current<'a>(ctx: &Ctx<'a>, what: &str) -> VmResult<&'a Arc<VmChannel>> {
    ctx.current.ok_or_else(|| VmError::rt(format!("{what}() can only be used inside a channel worker")))
}

impl StdModule for ChanModule {
    fn name(&self) -> &'static str {
        "chan"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.register(
            "channel",
            Arity::Range(0, 3),
            "channel([mode, capacity, exec]) -> chan",
            "Opens a channel. mode: \"queue\" (default, backpressure), \"drop_newest\", \"drop_oldest\", \"mutex\" (1 slot, newcomers dropped), \"latest\" (1 slot, newest wins). exec: \"thread\" (default, dedicated OS thread), \"round_robin\" or \"lottery\" (pooled).",
            |_ctx, a| {
                let mode = match opt(a, 0) {
                    None => "queue",
                    Some(_) => arg_str(a, 0, "channel mode")?,
                };
                let cap = match opt(a, 1) {
                    None => None,
                    Some(_) => {
                        let n = arg_int(a, 1, "channel capacity")?;
                        Some(usize::try_from(n).map_err(|_| VmError::rt("channel capacity must be positive"))?)
                    }
                };
                let exec = match opt(a, 2) {
                    None => cadmium_chan::Exec::Dedicated,
                    Some(_) => {
                        let s = arg_str(a, 2, "channel exec")?;
                        cadmium_chan::Exec::parse(s)
                            .ok_or_else(|| VmError::rt(format!("unknown exec mode {s:?} (thread, round_robin, lottery)")))?
                    }
                };
                let c = |o| Config::new(cap.unwrap_or(1024), o).map_err(|e| VmError::rt(e.to_string()));
                let cfg = match mode {
                    "queue" => c(Overflow::Block)?,
                    "drop_newest" => c(Overflow::DropNewest)?,
                    "drop_oldest" => c(Overflow::DropOldest)?,
                    "mutex" => Config::mutex(),
                    "latest" => Config::latest(),
                    other => return Err(VmError::rt(format!("unknown channel mode {other:?}"))),
                };
                Ok(Value::chan(VmChannel::new(cfg, exec)))
            },
        );
        lib.register("current_channel", Arity::Exactly(0), "current_channel() -> chan | null", "The channel the running worker is bound to (null on the main thread).", |ctx, _a| {
            Ok(ctx.current.map(|c| Value::chan(c.clone())).unwrap_or(Value::Null))
        });
        lib.register("buffer", Arity::Exactly(1), "buffer(bytes | str) -> bytes", "Creates a new byte buffer (copying the input).", |_c, a| match &a[0] {
            Value::Str(s) => Ok(Value::bytes(s.as_bytes().to_vec())),
            Value::Bytes(b) | Value::Shared(b) => Ok(Value::bytes((**b).clone())),
            other => Err(VmError::rt(format!("buffer(): cannot build a buffer from {}", other.type_name()))),
        });
        lib.register("converge", Arity::AtLeast(1), "converge(...chans)", "Waits for the channels' workers to go quiescent (queues drained, workers parked or finished), then closes the channels and joins the workers. Fails if a worker failed.", |ctx, a| {
            let mut chans = vec![];
            for i in 0..a.len() {
                chans.push(arg_chan(a, i, "converge")?.clone());
            }
            ctx.rt.converge(&chans)?;
            Ok(Value::Null)
        });
        lib.register("read_incoming", Arity::Exactly(0), "read_incoming() -> value | null", "Receives the next message on the current channel (waits briefly; null if none). Ends the worker when the channel is closed and drained.", |ctx, _a| {
            let ch = current(ctx, "read_incoming")?;
            poll_value(ctx, ch)
        });
        lib.register("await_incoming", Arity::Exactly(0), "await_incoming() -> value", "Parks the worker on the current channel's condvar until a message arrives (no polling). Ends the worker when closed and drained.", |ctx, _a| {
            let ch = current(ctx, "await_incoming")?;
            await_value(ctx, ch)
        });
        lib.register("read_bit", Arity::Exactly(0), "read_bit() -> bool | null", "Reads the next single bit (MSB first) from the current channel's messages.", |ctx, _a| {
            let ch = current(ctx, "read_bit")?;
            poll_bit(ctx, ch)
        });
        lib.register("await_bit", Arity::Exactly(0), "await_bit() -> bool", "Parks the worker until the next single bit (MSB first) arrives on the current channel.", |ctx, _a| {
            let ch = current(ctx, "await_bit")?;
            await_bit(ctx, ch)
        });

        lib.namespace("chan", "Channel operations and methods.", |ns| {
            ns.register("send", Arity::Exactly(2), "send(chan, value) -> bool", "Sends a value. Plain buffers are copied; shared buffers are reference counted. Returns false if the message was dropped by the channel's policy or the channel is closed.", |ctx, a| {
                let ch = arg_chan_send(a, 0, "send")?;
                let r = ch.chan.send(a[1].for_send());
                ctx.rt.bump_activity();
                Ok(Value::Bool(match r {
                    Ok(SendOutcome::Queued) | Ok(SendOutcome::EvictedOldest) => true,
                    Ok(SendOutcome::DroppedIncoming) | Err(_) => false,
                }))
            });
            ns.register("run_worker", Arity::Exactly(2), "run_worker(chan, fn) -> chan", "Binds a zero-argument function/closure to the channel and starts it per the channel's exec mode. Returns the channel.", |ctx, a| {
                let ch = arg_chan_recv(a, 0, "run_worker")?;
                match &a[1] {
                    Value::Closure(c) => {
                        let arity = ctx.rt.closure_arity(c);
                        if arity != 0 {
                            return Err(VmError::rt(format!("run_worker: worker functions take no arguments, this takes {arity}")));
                        }
                        ctx.rt.spawn_worker(ch.clone(), c.clone());
                        Ok(Value::chan(ch.clone()))
                    }
                    other => Err(VmError::rt(format!("run_worker: expected a function, got {}", other.type_name()))),
                }
            });
            ns.register("recv", Arity::Exactly(1), "recv(chan) -> value", "Blocks until a message arrives. Fails if the channel is closed and drained.", |ctx, a| {
                let ch = arg_chan_recv(a, 0, "recv")?;
                await_value(ctx, ch)
            });
            ns.register("await_recv", Arity::Exactly(1), "await_recv(chan) -> value", "Blocks on the channel's condvar until a message arrives. Ends worker if closed and drained.", |ctx, a| {
                let ch = arg_chan_recv(a, 0, "await_recv")?;
                await_value(ctx, ch)
            });
            ns.register("recv_ok", Arity::Exactly(1), "recv_ok(chan) -> map", "Blocks until a message arrives or the channel closes; returns {ok: true, value} or {ok: false, value: null}.", |ctx, a| {
                let ch = arg_chan_recv(a, 0, "recv_ok")?;
                Ok(await_value_ok(ctx, ch))
            });
            ns.register("try_recv", Arity::Exactly(1), "try_recv(chan) -> value | null", "Takes a message if one is queued, otherwise null; never waits.", |ctx, a| {
                let ch = arg_chan_recv(a, 0, "try_recv")?;
                Ok(match ch.chan.try_recv() {
                    Some(v) => {
                        ctx.rt.bump_activity();
                        v
                    }
                    None => Value::Null,
                })
            });
            ns.register("poll", Arity::Exactly(1), "poll(chan) -> value | null", "Like read_incoming but for any channel: waits briefly, null if nothing arrived.", |ctx, a| {
                poll_value(ctx, arg_chan_recv(a, 0, "poll")?)
            });
            ns.register("read_bit", Arity::Exactly(1), "read_bit(chan) -> bool | null", "Reads the next single bit from the channel's messages.", |ctx, a| {
                poll_bit(ctx, arg_chan_recv(a, 0, "read_bit")?)
            });
            ns.register("sender", Arity::Exactly(1), "sender(chan) -> chan", "Restricts the channel handle to send-only capability.", |_c, a| {
                super::pi::restrict_sender(a, 0, "chan.sender")
            });
            ns.register("receiver", Arity::Exactly(1), "receiver(chan) -> chan", "Restricts the channel handle to receive-only capability.", |_c, a| {
                super::pi::restrict_receiver(a, 0, "chan.receiver")
            });
            ns.register("close", Arity::Exactly(1), "close(chan)", "Closes the channel: no more sends; queued messages can still be received.", |_c, a| {
                arg_chan(a, 0, "close")?.chan.close();
                Ok(Value::Null)
            });
            ns.register("is_closed", Arity::Exactly(1), "is_closed(chan) -> bool", "Whether the channel has been closed.", |_c, a| {
                Ok(Value::Bool(arg_chan(a, 0, "is_closed")?.chan.is_closed()))
            });
            ns.register("len", Arity::Exactly(1), "len(chan) -> int", "Number of queued messages.", |_c, a| {
                Ok(Value::Int(arg_chan(a, 0, "len")?.chan.len() as i64))
            });
            ns.register("id", Arity::Exactly(1), "id(chan) -> int", "Unique channel id.", |_c, a| {
                Ok(Value::Int(arg_chan(a, 0, "id")?.id as i64))
            });
            ns.register("exec", Arity::Exactly(1), "exec(chan) -> str", "How this channel's worker is scheduled.", |_c, a| {
                Ok(Value::str(arg_chan(a, 0, "exec")?.exec.name()))
            });
            ns.register("stat", Arity::Exactly(2), "stat(chan, \"sent\"|\"received\"|\"dropped\") -> int", "Channel counters.", |_c, a| {
                let ch = arg_chan(a, 0, "stat")?;
                let s = ch.chan.stats();
                Ok(Value::Int(match arg_str(a, 1, "stat")? {
                    "sent" => s.sent,
                    "received" => s.received,
                    "dropped" => s.dropped,
                    other => return Err(VmError::rt(format!("unknown channel stat {other:?}"))),
                } as i64))
            });
        });
    }
}
