"use strict";

const assert = require("assert");
const fs = require("fs");
const Module = require("module");
const path = require("path");

const extRoot = path.resolve(__dirname, "..");

let registeredCompletion = null;
let registeredHover = null;

class MarkdownString {
  constructor(value = "") {
    this.value = value;
  }
  appendCodeblock(code, lang = "") {
    this.value += `\n\`\`\`${lang}\n${code}\n\`\`\`\n`;
    return this;
  }
  appendMarkdown(text) {
    this.value += text;
    return this;
  }
}

class SnippetString {
  constructor(value) {
    this.value = value;
  }
}

class CompletionItem {
  constructor(label, kind) {
    this.label = label;
    this.kind = kind;
  }
}

class Range {
  constructor(start, end) {
    this.start = start;
    this.end = end;
  }
}

class Hover {
  constructor(contents, range) {
    this.contents = contents;
    this.range = range;
  }
}

const mockVscode = {
  CompletionItemKind: {
    Method: 1,
    Function: 2,
    Keyword: 13,
    Snippet: 14,
    Module: 8,
  },
  MarkdownString,
  SnippetString,
  CompletionItem,
  Range,
  Hover,
  workspace: {
    getConfiguration() {
      return {
        get(_key, def) {
          return def;
        },
      };
    },
    onDidChangeConfiguration() {
      return { dispose() {} };
    },
  },
  languages: {
    registerCompletionItemProvider(_lang, provider, ...triggers) {
      registeredCompletion = { provider, triggers };
      return { dispose() {} };
    },
    registerHoverProvider(_lang, provider) {
      registeredHover = provider;
      return { dispose() {} };
    },
  },
};

const origLoad = Module._load;
Module._load = function (request, parent, isMain) {
  if (request === "vscode") {
    return mockVscode;
  }
  return origLoad.call(this, request, parent, isMain);
};

const ext = require(path.join(extRoot, "out", "extension.js"));

function makeDoc(text) {
  const lines = text.split("\n");
  return {
    lineAt(posOrLine) {
      const idx = typeof posOrLine === "number" ? posOrLine : posOrLine.line;
      return { text: lines[idx] || "" };
    },
    getWordRangeAtPosition(pos, regex) {
      const line = lines[pos.line] || "";
      const re = new RegExp(regex.source, "g");
      let m;
      while ((m = re.exec(line)) !== null) {
        const start = m.index;
        const end = start + m[0].length;
        if (pos.character >= start && pos.character <= end) {
          return { start: { line: pos.line, character: start }, end: { line: pos.line, character: end }, text: m[0] };
        }
      }
      return undefined;
    },
    getText(range) {
      return range ? range.text : "";
    },
  };
}

// 1. Check stdlib.json has no BOM and parses cleanly
const stdlibRaw = fs.readFileSync(path.join(extRoot, "stdlib.json"), "utf8");
assert.notStrictEqual(stdlibRaw.charCodeAt(0), 0xfeff, "stdlib.json must not have a UTF-8 BOM");
const stdlibEntries = JSON.parse(stdlibRaw);
assert.strictEqual(stdlibEntries.length, 101, "expected 101 stdlib entries");

// 2. Activate extension
ext.activate({ extensionPath: extRoot, subscriptions: [] });
assert(registeredCompletion, "completion provider must register");
assert(registeredHover, "hover provider must register");
assert(registeredCompletion.triggers.includes("."), "must trigger on '.'");
assert(registeredCompletion.triggers.includes(" "), "must trigger on space / Ctrl+Space");

// 3. Ctrl+Space at top level shows cadm, all 10 cadm.<ns> namespaces, and all 101 cadm.<fn> entries
const topItems = registeredCompletion.provider.provideCompletionItems(makeDoc(""), { line: 0, character: 0 });
const topLabels = new Set(topItems.map((i) => i.label));
assert(topLabels.has("cadm"), "top-level must include cadm");
for (const ns of ["bytes", "chan", "fs", "ini", "list", "map", "math", "perf", "pi", "str"]) {
  assert(topLabels.has(`cadm.${ns}`), `Ctrl+Space must include namespace cadm.${ns}`);
}
for (const b of stdlibEntries) {
  assert(topLabels.has(`cadm.${b.name}`), `Ctrl+Space must include cadm.${b.name}`);
}

// 4. Typing `cadm.` exposes all 10 namespaces (including chan) and all 101 functions
const dotItems = registeredCompletion.provider.provideCompletionItems(makeDoc("cadm."), { line: 0, character: 5 });
const dotLabels = new Set(dotItems.map((i) => i.label));
for (const ns of ["bytes", "chan", "fs", "ini", "list", "map", "math", "perf", "pi", "str"]) {
  assert(dotLabels.has(ns), `cadm. must include namespace ${ns}`);
}
for (const b of stdlibEntries) {
  assert(dotLabels.has(b.name), `cadm. must include ${b.name}`);
}

// 5. Typing `cadm.pi.` exposes all pi functions
const piItems = registeredCompletion.provider.provideCompletionItems(makeDoc("cadm.pi."), { line: 0, character: 8 });
const piLabels = new Set(piItems.map((i) => i.label));
for (const fn of ["fan_in", "fan_out", "request", "request_async", "payload", "reply", "select", "sender", "receiver"]) {
  assert(piLabels.has(fn), `cadm.pi. must include ${fn}`);
}

// 6. Typing `x.` exposes method builtins
const methodItems = registeredCompletion.provider.provideCompletionItems(makeDoc("x."), { line: 0, character: 2 });
const methodLabels = new Set(methodItems.map((i) => i.label));
for (const m of ["send", "recv", "await_recv", "sender", "receiver"]) {
  assert(methodLabels.has(m), `x. must include method ${m}`);
}

// 7. Hover works on cadm, cadm.pi, cadm.pi.fan_in, cadm.await_incoming, x.send (on send), and println
function hoverText(line, ch) {
  const h = registeredHover.provideHover(makeDoc(line), { line: 0, character: ch });
  assert(h && h.contents && h.contents.value, `expected hover at col ${ch} of ${JSON.stringify(line)}`);
  return h.contents.value;
}

assert(hoverText("cadm.pi.fan_in()", 1).includes("cadm.pi"), "hover on cadm");
assert(hoverText("cadm.pi.fan_in()", 6).includes("pi.fan_in"), "hover on cadm.pi");
assert(hoverText("cadm.pi.fan_in()", 10).includes("pi.fan_in(sources_list, target)"), "hover on cadm.pi.fan_in");
assert(hoverText("cadm.await_incoming()", 8).includes("await_incoming() -> value"), "hover on cadm.await_incoming");
assert(hoverText("x.send(msg)", 3).includes("send(chan, value) -> bool"), "hover on x.send");
assert(hoverText("println(1)", 2).includes("println(...values)"), "hover on println");

console.log("All VSCode extension completion & hover tests passed.");
