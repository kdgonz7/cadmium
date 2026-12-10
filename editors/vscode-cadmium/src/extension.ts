import * as fs from "fs";
import * as path from "path";
import * as vscode from "vscode";

interface BuiltinEntry {
  name: string;
  signature: string;
  doc: string;
}

const METHOD_TYPES = new Set(["chan", "str", "list", "map", "bytes"]);
const KEYWORDS = [
  "let",
  "shared",
  "fn",
  "while",
  "if",
  "else",
  "return",
  "true",
  "false",
  "null",
  "break",
  "continue",
  "cadm",
];

function loadStdlib(context: vscode.ExtensionContext): BuiltinEntry[] {
  const cfgPath = vscode.workspace.getConfiguration("cadmium").get<string>("stdlibPath", "").trim();
  const candidates = cfgPath
    ? [cfgPath, path.join(context.extensionPath, "stdlib.json")]
    : [path.join(context.extensionPath, "stdlib.json")];

  for (const file of candidates) {
    try {
      const raw = fs.readFileSync(file, "utf8").replace(/^\uFEFF/, "");
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed)) {
        return parsed.filter(
          (x): x is BuiltinEntry =>
            typeof x?.name === "string" &&
            typeof x?.signature === "string" &&
            typeof x?.doc === "string"
        );
      }
    } catch {
      // fall through to next candidate
    }
  }
  return [];
}

function groupNamespaces(entries: BuiltinEntry[]): Map<string, BuiltinEntry[]> {
  const map = new Map<string, BuiltinEntry[]>();
  for (const b of entries) {
    const dot = b.name.indexOf(".");
    if (dot > 0) {
      const ns = b.name.slice(0, dot);
      const list = map.get(ns);
      if (list) {
        list.push(b);
      } else {
        map.set(ns, [b]);
      }
    }
  }
  return map;
}

function namespaceDoc(ns: string, nsEntries: BuiltinEntry[]): string {
  const lines = nsEntries.map((b) => `- \`${b.signature}\` — ${b.doc}`);
  return `**\`cadm.${ns}\` namespace**\n\n${lines.join("\n")}`;
}

function makeItem(
  label: string,
  kind: vscode.CompletionItemKind,
  detail: string,
  doc: string,
  insertSnippet?: string,
  sortText?: string,
  filterText?: string
): vscode.CompletionItem {
  const item = new vscode.CompletionItem(label, kind);
  item.detail = detail;
  if (doc) {
    item.documentation = new vscode.MarkdownString(doc);
  }
  if (insertSnippet) {
    item.insertText = new vscode.SnippetString(insertSnippet);
  }
  if (sortText) {
    item.sortText = sortText;
  }
  if (filterText) {
    item.filterText = filterText;
  }
  return item;
}

function provideCadmSubCompletions(entries: BuiltinEntry[], prefixWithDot: string): vscode.CompletionItem[] {
  const items: vscode.CompletionItem[] = [];
  const subNamespaces = new Map<string, BuiltinEntry[]>();
  for (const b of entries) {
    if (!b.name.startsWith(prefixWithDot)) {
      continue;
    }
    const rest = b.name.slice(prefixWithDot.length);
    const dot = rest.indexOf(".");
    if (dot === -1) {
      items.push(
        makeItem(
          rest,
          vscode.CompletionItemKind.Function,
          b.signature,
          b.doc,
          `${rest}($1)`,
          `0_${rest}`
        )
      );
    } else {
      const sub = rest.slice(0, dot);
      const list = subNamespaces.get(sub);
      if (list) {
        list.push(b);
      } else {
        subNamespaces.set(sub, [b]);
      }
      items.push(
        makeItem(
          rest,
          vscode.CompletionItemKind.Function,
          b.signature,
          b.doc,
          `${rest}($1)`,
          `2_${rest}`,
          rest
        )
      );
    }
  }
  for (const sub of Array.from(subNamespaces.keys()).sort()) {
    const subEntries = subNamespaces.get(sub) || [];
    items.push(
      makeItem(
        sub,
        vscode.CompletionItemKind.Module,
        `cadm.${prefixWithDot}${sub} namespace`,
        namespaceDoc(`${prefixWithDot}${sub}`, subEntries),
        undefined,
        `1_${sub}`
      )
    );
  }
  return items;
}

export function activate(context: vscode.ExtensionContext): void {
  let entries = loadStdlib(context);

  context.subscriptions.push(
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("cadmium.stdlibPath")) {
        entries = loadStdlib(context);
      }
    })
  );

  const completionProvider = vscode.languages.registerCompletionItemProvider(
    "cadmium",
    {
      provideCompletionItems(document, position) {
        const linePrefix = document.lineAt(position).text.slice(0, position.character);

        if (/\#\[[^\]]*$/.test(linePrefix)) {
          return [
            makeItem(
              "cadm_enable(shared_channel_state)",
              vscode.CompletionItemKind.Snippet,
              "feature gate attribute",
              "Enables `let shared` reference-counted channel buffers.",
              "cadm_enable(${1|shared_channel_state|})]"
            ),
          ];
        }

        // Arbitrary depth under `cadm.<ns>.` or `cadm.<ns>.<sub>.`
        const cadmSubMatch = linePrefix.match(/\bcadm\.((?:[A-Za-z_][A-Za-z0-9_]*\.)+)[A-Za-z0-9_]*$/);
        if (cadmSubMatch) {
          return provideCadmSubCompletions(entries, cadmSubMatch[1]);
        }

        // Top of `cadm.` — expose ALL top-level functions, ALL namespaces (including `chan`), and ALL qualified `ns.fn` entries.
        if (/\bcadm\.[A-Za-z0-9_]*$/.test(linePrefix)) {
          const items: vscode.CompletionItem[] = [];
          const nsMap = groupNamespaces(entries);
          for (const b of entries) {
            const dot = b.name.indexOf(".");
            if (dot === -1) {
              items.push(
                makeItem(
                  b.name,
                  vscode.CompletionItemKind.Function,
                  b.signature,
                  b.doc,
                  `${b.name}($1)`,
                  `0_${b.name}`
                )
              );
            } else {
              items.push(
                makeItem(
                  b.name,
                  vscode.CompletionItemKind.Function,
                  b.signature,
                  b.doc,
                  `${b.name}($1)`,
                  `2_${b.name}`,
                  b.name
                )
              );
            }
          }
          for (const ns of Array.from(nsMap.keys()).sort()) {
            const nsEntries = nsMap.get(ns) || [];
            items.push(
              makeItem(
                ns,
                vscode.CompletionItemKind.Module,
                `cadm.${ns} namespace (${nsEntries.length} functions)`,
                namespaceDoc(ns, nsEntries),
                undefined,
                `1_${ns}`
              )
            );
          }
          return items;
        }

        // Method completions after `<expr>.`
        if (/[A-Za-z0-9_\)\"]\.[A-Za-z0-9_]*$/.test(linePrefix)) {
          return entries
            .filter((b) => {
              const dot = b.name.indexOf(".");
              return dot > 0 && METHOD_TYPES.has(b.name.slice(0, dot));
            })
            .map((b) => {
              const dot = b.name.indexOf(".");
              const owner = b.name.slice(0, dot);
              const method = b.name.slice(dot + 1);
              return makeItem(
                method,
                vscode.CompletionItemKind.Method,
                `${b.signature} [${owner}]`,
                b.doc,
                `${method}($1)`
              );
            });
        }

        // Top-level / Ctrl+Space: expose `cadm`, every `cadm.<ns>` namespace, every `cadm.<fn>`, bare top-level fns, and keywords.
        const items: vscode.CompletionItem[] = [];
        const nsMap = groupNamespaces(entries);
        const nsList = Array.from(nsMap.keys()).sort();

        items.push(
          makeItem(
            "cadm",
            vscode.CompletionItemKind.Module,
            "Cadmium standard library root",
            `Available namespaces: ${nsList.map((n) => `\`cadm.${n}\``).join(", ")}`,
            undefined,
            "0_cadm"
          )
        );

        for (const ns of nsList) {
          const nsEntries = nsMap.get(ns) || [];
          items.push(
            makeItem(
              `cadm.${ns}`,
              vscode.CompletionItemKind.Module,
              `cadm.${ns} namespace (${nsEntries.length} functions)`,
              namespaceDoc(ns, nsEntries),
              undefined,
              `1_cadm.${ns}`,
              `cadm.${ns}`
            )
          );
        }

        for (const b of entries) {
          items.push(
            makeItem(
              `cadm.${b.name}`,
              vscode.CompletionItemKind.Function,
              b.signature,
              b.doc,
              `cadm.${b.name}($1)`,
              `2_cadm.${b.name}`,
              `cadm.${b.name}`
            )
          );
          if (!b.name.includes(".")) {
            items.push(
              makeItem(
                b.name,
                vscode.CompletionItemKind.Function,
                b.signature,
                b.doc,
                `${b.name}($1)`,
                `3_${b.name}`
              )
            );
          }
        }

        for (const kw of KEYWORDS) {
          if (kw === "cadm") {
            continue;
          }
          items.push(
            makeItem(
              kw,
              vscode.CompletionItemKind.Keyword,
              "keyword",
              "",
              undefined,
              `4_${kw}`
            )
          );
        }

        return items;
      },
    },
    ".",
    "#",
    " "
  );

  const hoverProvider = vscode.languages.registerHoverProvider("cadmium", {
    provideHover(document, position) {
      const chainRange = document.getWordRangeAtPosition(position, /[A-Za-z_][A-Za-z0-9_.]*/);
      const wordRange = document.getWordRangeAtPosition(position, /[A-Za-z_][A-Za-z0-9_]*/);
      if (!chainRange && !wordRange) {
        return undefined;
      }

      const lineText = document.lineAt(position.line).text;
      const chain =
        chainRange && wordRange
          ? lineText.slice(chainRange.start.character, wordRange.end.character)
          : chainRange
            ? document.getText(chainRange)
            : "";
      const word = wordRange ? document.getText(wordRange) : "";
      const hoverRange =
        chainRange && wordRange
          ? new vscode.Range(chainRange.start, wordRange.end)
          : chainRange || wordRange;

      if (chain === "cadm") {
        const nsMap = groupNamespaces(entries);
        const nsNames = Array.from(nsMap.keys()).sort();
        const topLevelCount = entries.filter((b) => !b.name.includes(".")).length;
        const md = new vscode.MarkdownString();
        md.appendMarkdown(
          `**\`cadm\` standard library** (${entries.length} builtins)\n\n` +
            `Namespaces: ${nsNames.map((n) => `\`cadm.${n}\``).join(", ")}\n\n` +
            `Top-level functions: ${topLevelCount}`
        );
        return new vscode.Hover(md, hoverRange);
      }

      const normalized = chain.startsWith("cadm.") ? chain.slice(5) : chain;
      if (normalized) {
        const exact = entries.find((b) => b.name === normalized);
        if (exact) {
          const md = new vscode.MarkdownString();
          md.appendCodeblock(exact.signature, "cadmium");
          if (exact.doc) {
            md.appendMarkdown(exact.doc);
          }
          return new vscode.Hover(md, hoverRange);
        }

        const nsPrefix = `${normalized}.`;
        const nsMatches = entries.filter((b) => b.name.startsWith(nsPrefix));
        if (nsMatches.length > 0) {
          const md = new vscode.MarkdownString(namespaceDoc(normalized, nsMatches));
          return new vscode.Hover(md, hoverRange);
        }
      }

      if (word) {
        const methodMatches = entries.filter((b) => {
          if (b.name === word) {
            return true;
          }
          const dot = b.name.indexOf(".");
          return dot > 0 && METHOD_TYPES.has(b.name.slice(0, dot)) && b.name.slice(dot + 1) === word;
        });
        if (methodMatches.length > 0) {
          const md = new vscode.MarkdownString();
          for (const m of methodMatches) {
            md.appendCodeblock(m.signature, "cadmium");
            if (m.doc) {
              md.appendMarkdown(`${m.doc}\n\n`);
            }
          }
          return new vscode.Hover(md, wordRange || chainRange);
        }
      }

      return undefined;
    },
  });

  context.subscriptions.push(completionProvider, hoverProvider);
}

export function deactivate(): void {}
