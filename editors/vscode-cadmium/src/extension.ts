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
      const raw = fs.readFileSync(file, "utf8");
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

function makeItem(
  label: string,
  kind: vscode.CompletionItemKind,
  detail: string,
  doc: string,
  insertSnippet?: string
): vscode.CompletionItem {
  const item = new vscode.CompletionItem(label, kind);
  item.detail = detail;
  item.documentation = new vscode.MarkdownString(doc);
  if (insertSnippet) {
    item.insertText = new vscode.SnippetString(insertSnippet);
  }
  return item;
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

        const cadmNsMatch = linePrefix.match(/\bcadm\.([A-Za-z_][A-Za-z0-9_]*)\.([A-Za-z0-9_]*)$/);
        if (cadmNsMatch) {
          const ns = cadmNsMatch[1];
          const prefix = `${ns}.`;
          return entries
            .filter((b) => b.name.startsWith(prefix))
            .map((b) => {
              const short = b.name.slice(prefix.length);
              return makeItem(
                short,
                vscode.CompletionItemKind.Function,
                b.signature,
                b.doc,
                `${short}($1)`
              );
            });
        }

        if (/\bcadm\.[A-Za-z0-9_]*$/.test(linePrefix)) {
          const items: vscode.CompletionItem[] = [];
          const namespaces = new Set<string>();
          for (const b of entries) {
            const dot = b.name.indexOf(".");
            if (dot === -1) {
              items.push(
                makeItem(
                  b.name,
                  vscode.CompletionItemKind.Function,
                  b.signature,
                  b.doc,
                  `${b.name}($1)`
                )
              );
            } else {
              const ns = b.name.slice(0, dot);
              if (ns !== "chan") {
                namespaces.add(ns);
              }
            }
          }
          for (const ns of Array.from(namespaces).sort()) {
            items.push(
              makeItem(
                ns,
                vscode.CompletionItemKind.Module,
                `cadm.${ns} namespace`,
                `Standard library module \`${ns}\`.`
              )
            );
          }
          return items;
        }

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

        const items: vscode.CompletionItem[] = [];
        for (const kw of KEYWORDS) {
          items.push(
            makeItem(
              kw,
              kw === "cadm" ? vscode.CompletionItemKind.Module : vscode.CompletionItemKind.Keyword,
              "keyword",
              ""
            )
          );
        }
        for (const b of entries) {
          if (!b.name.includes(".")) {
            items.push(
              makeItem(
                b.name,
                vscode.CompletionItemKind.Function,
                b.signature,
                b.doc,
                `${b.name}($1)`
              )
            );
          }
        }
        return items;
      },
    },
    ".",
    "#"
  );

  const hoverProvider = vscode.languages.registerHoverProvider("cadmium", {
    provideHover(document, position) {
      const range = document.getWordRangeAtPosition(position, /[A-Za-z_][A-Za-z0-9_.]*/);
      if (!range) {
        return undefined;
      }
      const token = document.getText(range);
      const normalized = token.startsWith("cadm.") ? token.slice(5) : token;
      const matches = entries.filter(
        (b) => b.name === normalized || b.name.endsWith(`.${normalized}`)
      );
      if (matches.length === 0) {
        return undefined;
      }
      const md = new vscode.MarkdownString();
      for (const m of matches) {
        md.appendCodeblock(m.signature, "cadmium");
        if (m.doc) {
          md.appendMarkdown(`${m.doc}\n\n`);
        }
      }
      return new vscode.Hover(md, range);
    },
  });

  context.subscriptions.push(completionProvider, hoverProvider);
}

export function deactivate(): void {}
