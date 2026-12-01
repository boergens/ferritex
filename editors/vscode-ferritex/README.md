# Ferritex for VS Code (`vscode-ferritex`)

Experimental live LaTeX preview powered by the Ferritex engine. Status: prototype; see the
project README for what the engine does and does not support yet.

## Features

- **Live incremental preview (`Ctrl+Alt+V` / `Cmd+Alt+V`):** sends the document to a `ferritex serve`
  process on every change and redraws the SVG pages that changed in a side-by-side webview.
- **Forward search (`Ctrl+Alt+J` / `Cmd+Alt+J`):** highlights the typeset line for the editor line.
- **Inverse search (click in the preview):** moves the cursor to the source line of the clicked text.
  Text from `\input` files currently maps to the main file.
- **Diagnostics:** engine diagnostics appear in the Problems panel.
- **PDF + `.synctex` export (`Ctrl+Alt+B` / `Cmd+Alt+B`):** runs `ferritex build <file.tex> --synctex`.

## Local installation

No `npm install` step is required:

```bash
ln -s /path/to/ferritex/editors/vscode-ferritex ~/.vscode/extensions/vscode-ferritex
```

Reload VS Code and open a `.tex` file. The extension looks for the `ferritex` binary in the workspace's
`target/release/`, then on `PATH` (setting `ferritex.binaryPath` overrides both).
