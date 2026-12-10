use super::*;
use cadmium_chan::{Config, Exec, SendOutcome};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub struct PiModule;

pub(super) fn restrict_sender(args: &[Value], i: usize, what: &str) -> VmResult<Value> {
    let (ch, cap) = arg_chan_cap(args, i, what)?;
    if !cap.can_send() {
        return Err(VmError::rt("pi-calculus capability error: cannot derive send capability from receive-only channel"));
    }
    Ok(Value::chan_cap(ch.clone(), ChanCap::SendOnly))
}

pub(super) fn restrict_receiver(args: &[Value], i: usize, what: &str) -> VmResult<Value> {
    let (ch, cap) = arg_chan_cap(args, i, what)?;
    if !cap.can_recv() {
        return Err(VmError::rt("pi-calculus capability error: cannot derive receive capability from send-only channel"));
    }
    Ok(Value::chan_cap(ch.clone(), ChanCap::RecvOnly))
}

fn arg_list<'a>(args: &'a [Value], i: usize, what: &str) -> VmResult<&'a [Value]> {
    match args.get(i) {
        Some(Value::List(l)) => Ok(l),
        Some(other) => Err(VmError::rt(format!("{what}: expected list, got {}", other.type_name()))),
        None => Err(VmError::rt(format!("{what}: missing argument {}", i + 1))),
    }
}

fn build_request(target: &Arc<VmChannel>, payload: &Value, rt: &Arc<Runtime>) -> VmResult<Arc<VmChannel>> {
    let reply = VmChannel::new(Config::queue(1).unwrap(), Exec::Dedicated);
    let mut env = BTreeMap::new();
    env.insert("payload".to_string(), payload.for_send());
    env.insert("reply".to_string(), Value::chan_cap(reply.clone(), ChanCap::SendOnly));
    let outcome = target
        .chan
        .send(Value::Map(Arc::new(env)))
        .map_err(|_| VmError::rt("pi.request: target channel is closed"))?;
    rt.bump_activity();
    if outcome == SendOutcome::DroppedIncoming {
        return Err(VmError::rt("pi.request: request was dropped by target channel"));
    }
    Ok(reply)
}

fn spawn_forwarder(rt: &Arc<Runtime>, src: Arc<VmChannel>, dst: Arc<VmChannel>) {
    rt.spawn_native_worker(src.clone(), move |rt, st| loop {
        st.idle.store(false, Ordering::SeqCst);
        let msg = if let Some(v) = src.chan.try_recv() {
            rt.bump_activity();
            v
        } else {
            if src.chan.is_closed() {
                return Ok(());
            }
            st.idle.store(true, Ordering::SeqCst);
            let r = src.chan.recv();
            st.idle.store(false, Ordering::SeqCst);
            match r {
                Ok(v) => {
                    rt.bump_activity();
                    v
                }
                Err(_) => return Ok(()),
            }
        };
        let _ = dst.chan.send(msg.for_send());
        rt.bump_activity();
    });
}

impl StdModule for PiModule {
    fn name(&self) -> &'static str {
        "pi"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.namespace("pi", "Pi-calculus directional capabilities, topology, and request/reply.", |ns| {
            ns.register(
                "sender",
                Arity::Exactly(1),
                "pi.sender(chan) -> chan",
                "Restricts a channel handle to send-only capability (pi-calculus output end).",
                |_c, a| restrict_sender(a, 0, "pi.sender"),
            );
            ns.register(
                "receiver",
                Arity::Exactly(1),
                "pi.receiver(chan) -> chan",
                "Restricts a channel handle to receive-only capability (pi-calculus input end).",
                |_c, a| restrict_receiver(a, 0, "pi.receiver"),
            );
            ns.register(
                "request",
                Arity::Exactly(2),
                "pi.request(target, payload) -> value",
                "Creates a private one-shot reply channel (ν r), sends {payload, reply} to target, and awaits the reply.",
                |ctx, a| {
                    let target = arg_chan_send(a, 0, "pi.request")?;
                    let reply = build_request(target, &a[1], ctx.rt)?;
                    if let Some(w) = ctx.worker {
                        w.idle.store(true, Ordering::SeqCst);
                    }
                    let res = reply.chan.recv();
                    if let Some(w) = ctx.worker {
                        w.idle.store(false, Ordering::SeqCst);
                    }
                    reply.chan.close();
                    ctx.rt.bump_activity();
                    res.map_err(|_| VmError::rt("pi.request: reply channel closed before response"))
                },
            );
            ns.register(
                "request_async",
                Arity::Exactly(2),
                "pi.request_async(target, payload) -> chan",
                "Creates a private one-shot reply channel (ν r), sends {payload, reply} to target, and returns the receive-only reply handle.",
                |ctx, a| {
                    let target = arg_chan_send(a, 0, "pi.request_async")?;
                    let reply = build_request(target, &a[1], ctx.rt)?;
                    Ok(Value::chan_cap(reply, ChanCap::RecvOnly))
                },
            );
            ns.register(
                "payload",
                Arity::Exactly(1),
                "pi.payload(req) -> value",
                "Extracts the payload from a pi.request envelope.",
                |_c, a| match &a[0] {
                    Value::Map(m) => Ok(m.get("payload").cloned().unwrap_or(Value::Null)),
                    other => Err(VmError::rt(format!("pi.payload: expected request map, got {}", other.type_name()))),
                },
            );
            ns.register(
                "reply",
                Arity::Exactly(2),
                "pi.reply(req, value) -> bool",
                "Sends a response on the request's private one-shot reply channel and closes it.",
                |ctx, a| {
                    let m = match &a[0] {
                        Value::Map(m) => m,
                        other => return Err(VmError::rt(format!("pi.reply: expected request map, got {}", other.type_name()))),
                    };
                    let (ch, cap) = match m.get("reply") {
                        Some(Value::Chan(c, cap)) => (c, *cap),
                        _ => return Err(VmError::rt("pi.reply: request has no valid reply channel")),
                    };
                    if !cap.can_send() {
                        return Err(VmError::rt("pi-calculus capability error: reply channel is receive-only"));
                    }
                    let ok = matches!(
                        ch.chan.send(a[1].for_send()),
                        Ok(SendOutcome::Queued) | Ok(SendOutcome::EvictedOldest)
                    );
                    ch.chan.close();
                    ctx.rt.bump_activity();
                    Ok(Value::Bool(ok))
                },
            );
            ns.register(
                "fan_in",
                Arity::Exactly(2),
                "pi.fan_in(sources_list, target)",
                "Connects multiple receive-capable source channels into a single send-capable target channel.",
                |ctx, a| {
                    let sources = arg_list(a, 0, "pi.fan_in")?;
                    let target = arg_chan_send(a, 1, "pi.fan_in")?.clone();
                    let mut srcs = Vec::with_capacity(sources.len());
                    for s in sources {
                        match s {
                            Value::Chan(c, cap) if cap.can_recv() => srcs.push(c.clone()),
                            Value::Chan(_, _) => {
                                return Err(VmError::rt("pi-calculus capability error: fan_in source channel is send-only"));
                            }
                            other => {
                                return Err(VmError::rt(format!("pi.fan_in: expected chan in sources, got {}", other.type_name())));
                            }
                        }
                    }
                    for src in srcs {
                        spawn_forwarder(ctx.rt, src, target.clone());
                    }
                    Ok(Value::Null)
                },
            );
            ns.register(
                "fan_out",
                Arity::Range(2, 3),
                "pi.fan_out(source, targets_list, [mode])",
                "Dispatches messages from source to targets_list using \"round_robin\" (default) or \"broadcast\".",
                |ctx, a| {
                    let src = arg_chan_recv(a, 0, "pi.fan_out")?.clone();
                    let targets_val = arg_list(a, 1, "pi.fan_out")?;
                    if targets_val.is_empty() {
                        return Err(VmError::rt("pi.fan_out: targets list cannot be empty"));
                    }
                    let mut targets = Vec::with_capacity(targets_val.len());
                    for t in targets_val {
                        match t {
                            Value::Chan(c, cap) if cap.can_send() => targets.push(c.clone()),
                            Value::Chan(_, _) => {
                                return Err(VmError::rt("pi-calculus capability error: fan_out target channel is receive-only"));
                            }
                            other => {
                                return Err(VmError::rt(format!("pi.fan_out: expected chan in targets, got {}", other.type_name())));
                            }
                        }
                    }
                    let broadcast = match opt(a, 2) {
                        None => false,
                        Some(_) => match arg_str(a, 2, "pi.fan_out mode")? {
                            "round_robin" => false,
                            "broadcast" => true,
                            other => return Err(VmError::rt(format!("pi.fan_out: unknown mode {other:?} (round_robin, broadcast)"))),
                        },
                    };
                    ctx.rt.spawn_native_worker(src.clone(), move |rt, st| {
                        let mut rr = 0usize;
                        loop {
                            st.idle.store(false, Ordering::SeqCst);
                            let msg = if let Some(v) = src.chan.try_recv() {
                                rt.bump_activity();
                                v
                            } else {
                                if src.chan.is_closed() {
                                    return Ok(());
                                }
                                st.idle.store(true, Ordering::SeqCst);
                                let r = src.chan.recv();
                                st.idle.store(false, Ordering::SeqCst);
                                match r {
                                    Ok(v) => {
                                        rt.bump_activity();
                                        v
                                    }
                                    Err(_) => return Ok(()),
                                }
                            };
                            if broadcast {
                                for (idx, t) in targets.iter().enumerate() {
                                    let payload = if idx + 1 == targets.len() {
                                        msg.for_send()
                                    } else {
                                        msg.deep_clone_for_broadcast()
                                    };
                                    let _ = t.chan.send(payload);
                                    rt.bump_activity();
                                }
                            } else {
                                let t = &targets[rr % targets.len()];
                                rr = rr.wrapping_add(1);
                                let _ = t.chan.send(msg.for_send());
                                rt.bump_activity();
                            }
                        }
                    });
                    Ok(Value::Null)
                },
            );
            ns.register(
                "select",
                Arity::Exactly(1),
                "pi.select(chans_list) -> [index, value] | null",
                "Non-deterministic choice across receive-capable channels; returns [index, value] for the first ready channel or null.",
                |ctx, a| {
                    let list = arg_list(a, 0, "pi.select")?;
                    if list.is_empty() {
                        return Err(VmError::rt("pi.select: channel list cannot be empty"));
                    }
                    let mut chans = Vec::with_capacity(list.len());
                    for item in list {
                        match item {
                            Value::Chan(c, cap) if cap.can_recv() => chans.push(c.clone()),
                            Value::Chan(_, _) => {
                                return Err(VmError::rt("pi-calculus capability error: select channel is send-only"));
                            }
                            other => {
                                return Err(VmError::rt(format!("pi.select: expected chan, got {}", other.type_name())));
                            }
                        }
                    }
                    let deadline = Instant::now() + ctx.rt.cfg.poll;
                    loop {
                        for (idx, c) in chans.iter().enumerate() {
                            if let Some(v) = c.chan.try_recv() {
                                if let Some(w) = ctx.worker {
                                    w.idle.store(false, Ordering::SeqCst);
                                }
                                ctx.rt.bump_activity();
                                return Ok(Value::List(Arc::new(vec![Value::Int(idx as i64), v])));
                            }
                        }
                        if let Some(cur) = ctx.current {
                            if cur.chan.is_closed() && cur.chan.is_empty() {
                                return Err(VmError::ChannelClosed);
                            }
                        }
                        if chans.iter().all(|c| c.chan.is_closed() && c.chan.is_empty()) || Instant::now() >= deadline {
                            return Ok(Value::Null);
                        }
                        if let Some(w) = ctx.worker {
                            w.idle.store(true, Ordering::SeqCst);
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                },
            );
        });
    }
}
