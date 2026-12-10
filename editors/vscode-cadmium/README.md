# Cadmium VS Code Extension

Provides syntax highlighting, standard library autocomplete, and hover documentation for Cadmium (`.cadm`) files.

## Features

- TextMate syntax highlighting for keywords, `#[cadm_enable(...)]` attributes, byte literals (`b"..."`), closures (`|| -> { ... }`), numbers, and operators.
- Autocomplete for:
  - `cadm.` top-level builtins and modules (`str`, `math`, `perf`, `ini`, `list`, `map`, `fs`, `bytes`)
  - `cadm.<module>.` functions with signatures and docs
  - Method calls on channels, strings, lists, maps, and buffers
  - `#[` feature attributes
- Hover signatures and documentation loaded from `stdlib.json`.

## Updating Standard Library Completions

If you extend the Cadmium standard library in Rust, regenerate `stdlib.json`:

```sh
cargo run -p cadmium -- stdlib --json -o editors/vscode-cadmium/stdlib.json
```

Or point `cadmium.stdlibPath` in VS Code settings to your custom `stdlib.json`.

## Development

`out/extension.js` is pre-built so the extension loads immediately when opened via `--extensionDevelopmentPath` or copied into `~/.vscode/extensions/`. To rebuild from `src/extension.ts`:

```sh
npm install
npm run build
```
