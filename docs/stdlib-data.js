window.CADMIUM_STDLIB = {
  "name": "cadm",
  "doc": "Cadmium standard library root.",
  "functions": [
    {"name": "assert", "signature": "assert(cond, [message])", "doc": "Fails the program if `cond` is falsy."},
    {"name": "await_bit", "signature": "await_bit() -> bool", "doc": "Parks the worker until the next single bit (MSB first) arrives on the current channel."},
    {"name": "await_incoming", "signature": "await_incoming() -> value", "doc": "Parks the worker on the current channel's condvar until a message arrives (no polling). Ends the worker when closed and drained."},
    {"name": "buffer", "signature": "buffer(bytes | str) -> bytes", "doc": "Creates a new byte buffer (copying the input)."},
    {"name": "channel", "signature": "channel([mode, capacity, exec]) -> chan", "doc": "Opens a channel. mode: \"queue\" (default, backpressure), \"drop_newest\", \"drop_oldest\", \"mutex\" (1 slot, newcomers dropped), \"latest\" (1 slot, newest wins). exec: \"thread\" (default, dedicated OS thread), \"round_robin\" or \"lottery\" (pooled)."},
    {"name": "clone", "signature": "clone(value) -> value", "doc": "Deep-clones data structures (bytes, list, map) so the original remains usable after a move."},
    {"name": "converge", "signature": "converge(...chans)", "doc": "Waits for the channels' workers to go quiescent (queues drained, workers parked or finished), then closes the channels and joins the workers. Fails if a worker failed."},
    {"name": "current_channel", "signature": "current_channel() -> chan | null", "doc": "The channel the running worker is bound to (null on the main thread)."},
    {"name": "define", "signature": "define(path, value, [sig, doc]) -> value", "doc": "Defines a builtin function or value at path under cadm (creating intermediate namespaces)."},
    {"name": "len", "signature": "len(value) -> int", "doc": "Length of a str (chars), buffer (bytes), list or map; queued messages of a chan."},
    {"name": "namespace", "signature": "namespace(path, [doc]) -> namespace", "doc": "Opens or creates a nested namespace under cadm."},
    {"name": "print", "signature": "print(...values)", "doc": "Prints values with no separator and no newline."},
    {"name": "println", "signature": "println(...values)", "doc": "Prints values with no separator, then a newline."},
    {"name": "read_bit", "signature": "read_bit() -> bool | null", "doc": "Reads the next single bit (MSB first) from the current channel's messages."},
    {"name": "read_incoming", "signature": "read_incoming() -> value | null", "doc": "Receives the next message on the current channel (waits briefly; null if none). Ends the worker when the channel is closed and drained."},
    {"name": "refs", "signature": "refs(value) -> int", "doc": "Reference count of the value's allocation (shared buffers count every channel holding them)."},
    {"name": "sleep", "signature": "sleep(ms)", "doc": "Sleeps the calling worker for `ms` milliseconds."},
    {"name": "to_float", "signature": "to_float(value) -> float", "doc": "Converts numbers and numeric strings."},
    {"name": "to_int", "signature": "to_int(value) -> int", "doc": "Converts ints, floats (truncating) and numeric strings."},
    {"name": "to_str", "signature": "to_str(value) -> str", "doc": "Display form of any value."},
    {"name": "type_of", "signature": "type_of(value) -> str", "doc": "Name of the value's type."}
  ],
  "namespaces": {
    "bytes": {
      "name": "bytes",
      "doc": "Byte buffer utilities and methods.",
      "functions": [
        {"name": "len", "signature": "bytes.len(b) -> int", "doc": "Number of bytes."}
      ],
      "namespaces": {}
    },
    "chan": {
      "name": "chan",
      "doc": "Channel operations and methods.",
      "functions": [
        {"name": "await_recv", "signature": "await_recv(chan) -> value", "doc": "Blocks on the channel's condvar until a message arrives. Ends worker if closed and drained."},
        {"name": "close", "signature": "close(chan)", "doc": "Closes the channel: no more sends; queued messages can still be received."},
        {"name": "exec", "signature": "exec(chan) -> str", "doc": "How this channel's worker is scheduled."},
        {"name": "id", "signature": "id(chan) -> int", "doc": "Unique channel id."},
        {"name": "is_closed", "signature": "is_closed(chan) -> bool", "doc": "Whether the channel has been closed."},
        {"name": "len", "signature": "len(chan) -> int", "doc": "Number of queued messages."},
        {"name": "poll", "signature": "poll(chan) -> value | null", "doc": "Like read_incoming but for any channel: waits briefly, null if nothing arrived."},
        {"name": "read_bit", "signature": "read_bit(chan) -> bool | null", "doc": "Reads the next single bit from the channel's messages."},
        {"name": "receiver", "signature": "receiver(chan) -> chan", "doc": "Restricts the channel handle to receive-only capability."},
        {"name": "recv", "signature": "recv(chan) -> value", "doc": "Blocks until a message arrives. Fails if the channel is closed and drained."},
        {"name": "recv_ok", "signature": "recv_ok(chan) -> map", "doc": "Blocks until a message arrives or the channel closes; returns {ok: true, value} or {ok: false, value: null}."},
        {"name": "run_worker", "signature": "run_worker(chan, fn) -> chan", "doc": "Binds a zero-argument function/closure to the channel and starts it per the channel's exec mode. Returns the channel."},
        {"name": "send", "signature": "send(chan, value) -> bool", "doc": "Sends a value. Plain buffers are copied; shared buffers are reference counted. Returns false if the message was dropped by the channel's policy or the channel is closed."},
        {"name": "sender", "signature": "sender(chan) -> chan", "doc": "Restricts the channel handle to send-only capability."},
        {"name": "stat", "signature": "stat(chan, \"sent\"|\"received\"|\"dropped\") -> int", "doc": "Channel counters."},
        {"name": "try_recv", "signature": "try_recv(chan) -> value | null", "doc": "Takes a message if one is queued, otherwise null; never waits."}
      ],
      "namespaces": {}
    },
    "context": {
      "name": "context",
      "doc": "Go-style cancellation, deadline, and value contexts.",
      "functions": [
        {"name": "background", "signature": "context.background() -> Context", "doc": "Returns an empty, non-cancellable root context."},
        {"name": "with_cancel", "signature": "context.with_cancel() -> Context", "doc": "Creates a manually cancellable context with a `.done()` channel."},
        {"name": "with_parent_cancel", "signature": "context.with_parent_cancel(parent) -> Context", "doc": "Creates a cancellable child context that propagates cancellation from `parent`."},
        {"name": "with_parent_timeout", "signature": "context.with_parent_timeout(parent, ms) -> Context", "doc": "Creates a timeout child context linked to `parent`."},
        {"name": "with_timeout", "signature": "context.with_timeout(ms) -> Context", "doc": "Creates a context that cancels automatically after `ms` milliseconds."},
        {"name": "with_value", "signature": "context.with_value(parent, key, val) -> Context", "doc": "Derives a child context carrying an immutable key/value association."}
      ],
      "namespaces": {}
    },
    "env": {
      "name": "env",
      "doc": "Process environment and host information.",
      "functions": [
        {"name": "cpus", "signature": "env.cpus() -> int", "doc": "Returns available CPU parallelism."},
        {"name": "cwd", "signature": "env.cwd() -> str", "doc": "Returns the current working directory."},
        {"name": "get", "signature": "env.get(name, [default]) -> str | null", "doc": "Reads an environment variable, returning default (or null) if unset."},
        {"name": "os", "signature": "env.os() -> str", "doc": "Returns the operating system name."}
      ],
      "namespaces": {}
    },
    "flow": {
      "name": "flow",
      "doc": "Go-style fan-in, fan-out, pipeline, worker pool, and pub/sub concurrency.",
      "functions": [
        {"name": "batch", "signature": "flow.batch(source, size) -> chan", "doc": "Groups messages from `source` into list batches of up to `size` items."},
        {"name": "collect", "signature": "flow.collect(chan) -> list", "doc": "Drains a channel via `recv_ok()` until closed and returns all items in a list."},
        {"name": "distribute", "signature": "flow.distribute(source, n) -> FlowDistribute", "doc": "Round-robin load-balances messages from `source` across `n` output channels."},
        {"name": "distribute_cap", "signature": "flow.distribute_cap(source, n, cap) -> FlowDistribute", "doc": "Bounded-capacity round-robin distributor across `n` output channels."},
        {"name": "fan_in", "signature": "flow.fan_in(sources) -> FlowFanIn", "doc": "Multiplexes multiple source channels into a single receiver that closes when all sources end."},
        {"name": "fan_in_cap", "signature": "flow.fan_in_cap(sources, cap) -> FlowFanIn", "doc": "Bounded-capacity multi-channel single-receiver fan-in multiplexer."},
        {"name": "fan_out", "signature": "flow.fan_out(source, n) -> FlowFanOut", "doc": "Broadcasts every message from `source` to `n` downstream channels."},
        {"name": "fan_out_cap", "signature": "flow.fan_out_cap(source, n, cap) -> FlowFanOut", "doc": "Bounded-capacity broadcast fan-out across `n` downstream channels."},
        {"name": "filter_chan", "signature": "flow.filter_chan(source, pred) -> chan", "doc": "Spawns a worker forwarding only messages satisfying `pred`."},
        {"name": "from_list", "signature": "flow.from_list(items) -> chan", "doc": "Streams all elements of `items` into a closed receive-only channel."},
        {"name": "map_chan", "signature": "flow.map_chan(source, transform) -> chan", "doc": "Spawns a worker transforming each message from `source` into a new receive-only channel."},
        {"name": "pipeline", "signature": "flow.pipeline(source, stages) -> chan", "doc": "Chains a sequence of stage transform functions across concurrent channels."},
        {"name": "pubsub", "signature": "flow.pubsub() -> PubSub", "doc": "Creates a multi-subscriber publish/subscribe broker backed by a channel actor."},
        {"name": "worker_pool", "signature": "flow.worker_pool(num_workers, handler) -> WorkerPool", "doc": "Spawns `num_workers` workers processing jobs and emitting results to `.results`."},
        {"name": "worker_pool_cap", "signature": "flow.worker_pool_cap(num_workers, handler, cap) -> WorkerPool", "doc": "Bounded-capacity concurrent worker pool."}
      ],
      "namespaces": {}
    },
    "fs": {
      "name": "fs",
      "doc": "Filesystem operations.",
      "functions": [
        {"name": "append", "signature": "fs.append(path, content)", "doc": "Appends str or bytes to a file (creating if absent)."},
        {"name": "copy", "signature": "fs.copy(from, to) -> int", "doc": "Copies a file and returns bytes copied."},
        {"name": "exists", "signature": "fs.exists(path) -> bool", "doc": "Returns true if the path exists."},
        {"name": "is_dir", "signature": "fs.is_dir(path) -> bool", "doc": "Returns true if path is a directory."},
        {"name": "is_file", "signature": "fs.is_file(path) -> bool", "doc": "Returns true if path is a regular file."},
        {"name": "list_dir", "signature": "fs.list_dir(path) -> list", "doc": "Returns sorted entry names in directory."},
        {"name": "mkdir", "signature": "fs.mkdir(path)", "doc": "Creates directory and any missing parent directories."},
        {"name": "read", "signature": "fs.read(path) -> str", "doc": "Reads a UTF-8 text file."},
        {"name": "read_bytes", "signature": "fs.read_bytes(path) -> bytes", "doc": "Reads raw bytes from a file."},
        {"name": "remove", "signature": "fs.remove(path)", "doc": "Removes a file."},
        {"name": "remove_dir", "signature": "fs.remove_dir(path)", "doc": "Recursively removes a directory."},
        {"name": "rename", "signature": "fs.rename(from, to)", "doc": "Renames or moves a file or directory."},
        {"name": "stat", "signature": "fs.stat(path) -> map", "doc": "Returns file metadata map {size, is_file, is_dir, readonly}."},
        {"name": "temp_dir", "signature": "fs.temp_dir() -> str", "doc": "Returns the OS temporary directory path."},
        {"name": "write", "signature": "fs.write(path, content)", "doc": "Writes str or bytes to a file (creating or truncating)."}
      ],
      "namespaces": {}
    },
    "ini": {
      "name": "ini",
      "doc": "Multithreaded Cadmium INI parser.",
      "functions": [
        {"name": "get", "signature": "ini.get(doc, section, key) -> str | null", "doc": "Looks up a key in a parsed INI document map (use \"\" for global keys)."},
        {"name": "parse", "signature": "ini.parse(text, [workers, exec]) -> map", "doc": "Parses an INI string in parallel across channel workers and returns a map of sections."},
        {"name": "parse_file", "signature": "ini.parse_file(path, [workers, exec]) -> map", "doc": "Reads and parses an INI file in parallel across channel workers."},
        {"name": "sections", "signature": "ini.sections(doc) -> list", "doc": "Returns the sorted list of section names in a parsed INI document."}
      ],
      "namespaces": {}
    },
    "iter": {
      "name": "iter",
      "doc": "Functional iteration, sorting, grouping, and aggregation helpers.",
      "functions": [
        {"name": "all", "signature": "iter.all(list, pred) -> bool", "doc": "Returns true if every element satisfies `pred`."},
        {"name": "any", "signature": "iter.any(list, pred) -> bool", "doc": "Returns true if any element satisfies `pred`."},
        {"name": "chunk", "signature": "iter.chunk(list, size) -> list", "doc": "Splits `list` into contiguous sublists of length up to `size`."},
        {"name": "filter", "signature": "iter.filter(list, pred) -> list", "doc": "Keeps elements of `list` for which `pred(elem)` is truthy."},
        {"name": "find", "signature": "iter.find(list, pred) -> value | null", "doc": "Returns the first element matching `pred`, or null."},
        {"name": "flatten", "signature": "iter.flatten(lists) -> list", "doc": "Flattens one level of nested lists."},
        {"name": "group_by", "signature": "iter.group_by(list, key_fn) -> map", "doc": "Groups elements into a map keyed by `to_str(key_fn(elem))`."},
        {"name": "map", "signature": "iter.map(list, fn) -> list", "doc": "Transforms every element in `list` via `fn`."},
        {"name": "range", "signature": "iter.range(start, end) -> list", "doc": "Builds integers `[start, ..., end - 1]`."},
        {"name": "range_step", "signature": "iter.range_step(start, end, step) -> list", "doc": "Builds stepped integer range from `start` toward `end`."},
        {"name": "reduce", "signature": "iter.reduce(list, init, fn) -> value", "doc": "Folds `list` from left to right starting with `init`."},
        {"name": "sort", "signature": "iter.sort(list) -> list", "doc": "Merge-sorts elements in ascending natural order."},
        {"name": "sort_by", "signature": "iter.sort_by(list, cmp) -> list", "doc": "Merge-sorts `list` using comparator `cmp(a, b) -> int`."},
        {"name": "sum", "signature": "iter.sum(list) -> number", "doc": "Sums numeric elements in `list` (0 if empty)."},
        {"name": "unique", "signature": "iter.unique(list) -> list", "doc": "Deduplicates elements while preserving first-seen order."},
        {"name": "zip", "signature": "iter.zip(a, b) -> list", "doc": "Pairs elements from `a` and `b` up to the shorter length."}
      ],
      "namespaces": {}
    },
    "json": {
      "name": "json",
      "doc": "JSON serialization and parsing.",
      "functions": [
        {"name": "parse", "signature": "json.parse(text) -> value", "doc": "Parses a JSON string into Cadmium values."},
        {"name": "stringify", "signature": "json.stringify(value) -> str", "doc": "Serializes a value (null, bool, int, float, str, list, map) to JSON."}
      ],
      "namespaces": {}
    },
    "list": {
      "name": "list",
      "doc": "List utilities and methods.",
      "functions": [
        {"name": "concat", "signature": "list.concat(a, b) -> list", "doc": "Concatenates two lists."},
        {"name": "contains", "signature": "list.contains(l, value) -> bool", "doc": "Returns true if value is in list."},
        {"name": "get", "signature": "list.get(l, index) -> value | null", "doc": "Element at index (null when out of range)."},
        {"name": "join", "signature": "list.join(l, sep) -> str", "doc": "Joins stringified list elements with sep."},
        {"name": "len", "signature": "list.len(l) -> int", "doc": "Number of elements."},
        {"name": "new", "signature": "list.new() -> list", "doc": "Creates an empty list."},
        {"name": "of", "signature": "list.of(...values) -> list", "doc": "Builds a list."},
        {"name": "push", "signature": "list.push(l, value) -> list", "doc": "Returns a new list with value appended."},
        {"name": "reverse", "signature": "list.reverse(l) -> list", "doc": "Returns a new list in reverse order."},
        {"name": "set", "signature": "list.set(l, index, value) -> list", "doc": "Returns a new list with element at index replaced."},
        {"name": "slice", "signature": "list.slice(l, start, end) -> list", "doc": "Sub-list [start..end], clamped to bounds."}
      ],
      "namespaces": {}
    },
    "map": {
      "name": "map",
      "doc": "Map utilities and methods.",
      "functions": [
        {"name": "entries", "signature": "map.entries(m) -> list", "doc": "Returns sorted [key, value] pairs."},
        {"name": "get", "signature": "map.get(m, key) -> value | null", "doc": "Value for key (null if absent)."},
        {"name": "has", "signature": "map.has(m, key) -> bool", "doc": "Whether the key exists."},
        {"name": "keys", "signature": "map.keys(m) -> list", "doc": "Sorted keys."},
        {"name": "len", "signature": "map.len(m) -> int", "doc": "Number of entries."},
        {"name": "merge", "signature": "map.merge(a, b) -> map", "doc": "Returns a new map with all entries of b merged over a."},
        {"name": "new", "signature": "map.new() -> map", "doc": "Creates an empty map."},
        {"name": "remove", "signature": "map.remove(m, key) -> map", "doc": "Returns a new map without key."},
        {"name": "set", "signature": "map.set(m, key, value) -> map", "doc": "Returns a new map with key set to value."},
        {"name": "values", "signature": "map.values(m) -> list", "doc": "Values in sorted key order."}
      ],
      "namespaces": {}
    },
    "math": {
      "name": "math",
      "doc": "Mathematical constants and functions.",
      "functions": [
        {"name": "abs", "signature": "math.abs(x) -> number", "doc": "Absolute value (keeps ints as ints)."},
        {"name": "ceil", "signature": "math.ceil(x) -> int", "doc": "Rounds up."},
        {"name": "cos", "signature": "math.cos(x) -> float", "doc": "Cosine (radians)."},
        {"name": "exp", "signature": "math.exp(x) -> float", "doc": "e raised to x."},
        {"name": "floor", "signature": "math.floor(x) -> int", "doc": "Rounds down."},
        {"name": "ln", "signature": "math.ln(x) -> float", "doc": "Natural logarithm."},
        {"name": "max", "signature": "math.max(a, b) -> number", "doc": "Larger of two numbers."},
        {"name": "min", "signature": "math.min(a, b) -> number", "doc": "Smaller of two numbers."},
        {"name": "pi", "signature": "math.pi() -> float", "doc": "The constant pi."},
        {"name": "pow", "signature": "math.pow(base, exp) -> number", "doc": "Same as `base ** exp`."},
        {"name": "round", "signature": "math.round(x) -> int", "doc": "Rounds to nearest, ties away from zero."},
        {"name": "sin", "signature": "math.sin(x) -> float", "doc": "Sine (radians)."},
        {"name": "sqrt", "signature": "math.sqrt(x) -> float", "doc": "Square root."},
        {"name": "tan", "signature": "math.tan(x) -> float", "doc": "Tangent (radians)."}
      ],
      "namespaces": {}
    },
    "obj": {
      "name": "obj",
      "doc": "Typed object helpers and method dispatch.",
      "functions": [
        {"name": "call", "signature": "obj.call(obj, method, ...args) -> value", "doc": "Invokes closure stored at obj[method] with (obj, ...args)."},
        {"name": "fields", "signature": "obj.fields(obj) -> list", "doc": "Returns sorted field names excluding __type__."},
        {"name": "from", "signature": "obj.from(type_name, fields_map) -> map", "doc": "Creates a typed object map initialized from fields_map."},
        {"name": "get", "signature": "obj.get(obj, field, [default]) -> value", "doc": "Returns field value, or default (null if omitted) when absent."},
        {"name": "is", "signature": "obj.is(obj, type_name) -> bool", "doc": "Returns true if obj is a typed object map matching type_name."},
        {"name": "new", "signature": "obj.new(type_name) -> map", "doc": "Creates a typed object map tagged with __type__."},
        {"name": "remove", "signature": "obj.remove(obj, field) -> map", "doc": "Returns a new object map without field (preserves __type__)."},
        {"name": "set", "signature": "obj.set(obj, field, value) -> map", "doc": "Returns a new object map with field set to value."},
        {"name": "type", "signature": "obj.type(obj) -> str | null", "doc": "Returns the object's __type__ tag, or null if untyped."},
        {"name": "with", "signature": "obj.with(obj, patch_map) -> map", "doc": "Merges patch_map into obj while preserving obj's __type__."}
      ],
      "namespaces": {}
    },
    "path": {
      "name": "path",
      "doc": "Path manipulation utilities.",
      "functions": [
        {"name": "basename", "signature": "path.basename(p) -> str", "doc": "Returns the final path component."},
        {"name": "dirname", "signature": "path.dirname(p) -> str", "doc": "Returns the parent directory path."},
        {"name": "ext", "signature": "path.ext(p) -> str", "doc": "Returns the file extension without the leading dot."},
        {"name": "join", "signature": "path.join(...parts) -> str", "doc": "Joins path segments."}
      ],
      "namespaces": {}
    },
    "perf": {
      "name": "perf",
      "doc": "Monotonic clock and named stopwatches.",
      "functions": [
        {"name": "count", "signature": "perf.count(label) -> int", "doc": "Laps recorded for a stopwatch."},
        {"name": "now", "signature": "perf.now() -> int", "doc": "Monotonic nanoseconds since the runtime started."},
        {"name": "report", "signature": "perf.report() -> str", "doc": "Table of all stopwatches."},
        {"name": "reset", "signature": "perf.reset()", "doc": "Clears all stopwatches."},
        {"name": "start", "signature": "perf.start(label)", "doc": "Starts the named stopwatch."},
        {"name": "stop", "signature": "perf.stop(label) -> int", "doc": "Stops the stopwatch, records the lap, returns elapsed nanoseconds."},
        {"name": "total", "signature": "perf.total(label) -> int", "doc": "Total nanoseconds over all laps."}
      ],
      "namespaces": {}
    },
    "pi": {
      "name": "pi",
      "doc": "Pi-calculus directional capabilities, topology, and request/reply.",
      "functions": [
        {"name": "fan_in", "signature": "pi.fan_in(sources_list, target)", "doc": "Connects multiple receive-capable source channels into a single send-capable target channel."},
        {"name": "fan_out", "signature": "pi.fan_out(source, targets_list, [mode])", "doc": "Dispatches messages from source to targets_list using \"round_robin\" (default) or \"broadcast\"."},
        {"name": "payload", "signature": "pi.payload(req) -> value", "doc": "Extracts the payload from a pi.request envelope."},
        {"name": "receiver", "signature": "pi.receiver(chan) -> chan", "doc": "Restricts a channel handle to receive-only capability (pi-calculus input end)."},
        {"name": "reply", "signature": "pi.reply(req, value) -> bool", "doc": "Sends a response on the request's private one-shot reply channel and closes it."},
        {"name": "request", "signature": "pi.request(target, payload) -> value", "doc": "Creates a private one-shot reply channel (ν r), sends {payload, reply} to target, and awaits the reply."},
        {"name": "request_async", "signature": "pi.request_async(target, payload) -> chan", "doc": "Creates a private one-shot reply channel (ν r), sends {payload, reply} to target, and returns the receive-only reply handle."},
        {"name": "select", "signature": "pi.select(chans_list) -> [index, value] | null", "doc": "Non-deterministic choice across receive-capable channels; returns [index, value] for the first ready channel or null."},
        {"name": "sender", "signature": "pi.sender(chan) -> chan", "doc": "Restricts a channel handle to send-only capability (pi-calculus output end)."}
      ],
      "namespaces": {}
    },
    "result": {
      "name": "result",
      "doc": "Go/Rust-style Result objects and retry helpers.",
      "functions": [
        {"name": "err", "signature": "result.err(message) -> Result", "doc": "Constructs a failed Result object."},
        {"name": "ok", "signature": "result.ok(value) -> Result", "doc": "Constructs a successful Result object."},
        {"name": "retry", "signature": "result.retry(attempts, delay_ms, fn) -> Result", "doc": "Retries `fn(attempt)` up to `attempts` times until it returns an ok Result."}
      ],
      "namespaces": {}
    },
    "str": {
      "name": "str",
      "doc": "UTF-8 string utilities and methods.",
      "functions": [
        {"name": "char_at", "signature": "str.char_at(s, index) -> str | null", "doc": "Single-character string at char index, or null if out of range."},
        {"name": "contains", "signature": "str.contains(s, needle) -> bool", "doc": "Substring test."},
        {"name": "ends_with", "signature": "str.ends_with(s, suffix) -> bool", "doc": "Suffix test."},
        {"name": "from", "signature": "str.from(str, encoding) -> bytes", "doc": "Encodes a string into bytes."},
        {"name": "index_of", "signature": "str.index_of(s, needle) -> int", "doc": "Char index of first occurrence, or -1 if not found."},
        {"name": "len", "signature": "str.len(s) -> int", "doc": "Number of characters."},
        {"name": "lines", "signature": "str.lines(s) -> list", "doc": "Splits string into lines (handling \\n and \\r\\n)."},
        {"name": "lower", "signature": "str.lower(s) -> str", "doc": "Lowercase."},
        {"name": "replace", "signature": "str.replace(s, from, to) -> str", "doc": "Replaces all occurrences."},
        {"name": "slice", "signature": "str.slice(s, start, end) -> str", "doc": "Char-indexed substring [start..end], clamped to bounds."},
        {"name": "split", "signature": "str.split(s, sep) -> list", "doc": "Splits on a non-empty separator."},
        {"name": "starts_with", "signature": "str.starts_with(s, prefix) -> bool", "doc": "Prefix test."},
        {"name": "to", "signature": "str.to(bytes, encoding) -> str", "doc": "Decodes bytes into a string (\"utf-8\" or \"ascii\"); fails on invalid input."},
        {"name": "trim", "signature": "str.trim(s) -> str", "doc": "Strips surrounding whitespace."},
        {"name": "trim_end", "signature": "str.trim_end(s) -> str", "doc": "Strips trailing whitespace."},
        {"name": "trim_start", "signature": "str.trim_start(s) -> str", "doc": "Strips leading whitespace."},
        {"name": "upper", "signature": "str.upper(s) -> str", "doc": "Uppercase."}
      ],
      "namespaces": {}
    },
    "strings": {
      "name": "strings",
      "doc": "Extended string utilities built in Cadmium.",
      "functions": [
        {"name": "count", "signature": "strings.count(s, sub) -> int", "doc": "Counts non-overlapping occurrences of `sub` in `s`."},
        {"name": "join_map", "signature": "strings.join_map(list, sep, fn) -> str", "doc": "Transforms elements with `fn` and joins them with `sep`."},
        {"name": "lines", "signature": "strings.lines(s) -> list", "doc": "Splits `s` into lines."},
        {"name": "pad_left", "signature": "strings.pad_left(s, width, pad_char) -> str", "doc": "Pads `s` on the left up to `width` characters."},
        {"name": "pad_right", "signature": "strings.pad_right(s, width, pad_char) -> str", "doc": "Pads `s` on the right up to `width` characters."},
        {"name": "reverse", "signature": "strings.reverse(s) -> str", "doc": "Reverses `s` by Unicode scalar characters."},
        {"name": "truncate", "signature": "strings.truncate(s, max_len, suffix) -> str", "doc": "Truncates `s` to `max_len` characters, appending `suffix` when shortened."},
        {"name": "words", "signature": "strings.words(s) -> list", "doc": "Splits `s` on ASCII whitespace into non-empty words."}
      ],
      "namespaces": {}
    },
    "sync": {
      "name": "sync",
      "doc": "Go-style channel synchronization primitives.",
      "functions": [
        {"name": "atomic", "signature": "sync.atomic(initial) -> Atomic", "doc": "Creates a concurrency-safe serialized atomic value cell backed by a channel actor."},
        {"name": "mutex", "signature": "sync.mutex() -> Mutex", "doc": "Creates a mutual-exclusion lock backed by a 1-slot token channel."},
        {"name": "once", "signature": "sync.once() -> Once", "doc": "Ensures an initialization function runs at most once and caches its result."},
        {"name": "semaphore", "signature": "sync.semaphore(permits) -> Semaphore", "doc": "Creates a counting semaphore backed by a bounded token channel."},
        {"name": "wait_group", "signature": "sync.wait_group() -> WaitGroup", "doc": "Creates a WaitGroup coordinated by a pi-calculus request/reply actor."}
      ],
      "namespaces": {}
    }
  }
};
