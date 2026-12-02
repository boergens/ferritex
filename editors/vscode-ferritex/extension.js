// Ferritex VS Code Extension — Zero external npm dependencies
// Provides <15ms CoW incremental SVG preview, bidirectional SyncTeX, live diagnostics, & PDF export.

const vscode = require('vscode');
const cp = require('child_process');
const fs = require('fs');
const http = require('http');
const path = require('path');

let daemonProc = null;
let daemonPort = 8421;
let previewPanel = null;
let activeTexUri = null;
let diagnosticCollection = null;
let statusBarItem = null;
let flashDecoration = null;
let inflightCompile = false;
let queuedDocText = null;

function resolveFerritexBinary(docUri) {
  const cfg = vscode.workspace.getConfiguration('ferritex');
  const configured = cfg.get('binaryPath', 'ferritex');
  if (configured && configured !== 'ferritex' && fs.existsSync(configured)) {
    return configured;
  }
  const folders = vscode.workspace.workspaceFolders || [];
  const roots = folders.map((f) => f.uri.fsPath);
  if (docUri && docUri.fsPath) {
    roots.push(path.dirname(docUri.fsPath));
    roots.push(path.resolve(path.dirname(docUri.fsPath), '..'));
  }
  for (const r of roots) {
    const relBin = path.join(r, 'target', 'release', process.platform === 'win32' ? 'ferritex.exe' : 'ferritex');
    if (fs.existsSync(relBin)) return relBin;
  }
  return configured || 'ferritex';
}

function httpRequestJson(method, reqPath, bodyStr) {
  return new Promise((resolve, reject) => {
    const bodyBuf = bodyStr !== undefined ? Buffer.from(bodyStr, 'utf8') : null;
    const req = http.request(
      {
        hostname: '127.0.0.1',
        port: daemonPort,
        path: reqPath,
        method,
        headers: bodyBuf
          ? {
              'Content-Type': 'text/plain; charset=utf-8',
              'Content-Length': bodyBuf.length,
            }
          : {},
      },
      (res) => {
        const chunks = [];
        res.on('data', (c) => chunks.push(c));
        res.on('end', () => {
          const raw = Buffer.concat(chunks).toString('utf8');
          if (res.statusCode && res.statusCode >= 400) {
            return reject(new Error(`HTTP ${res.statusCode}: ${raw}`));
          }
          try {
            resolve(JSON.parse(raw));
          } catch (e) {
            reject(e);
          }
        });
      }
    );
    req.on('error', reject);
    if (bodyBuf) req.write(bodyBuf);
    req.end();
  });
}

async function ensureDaemonRunning(doc) {
  if (daemonProc && !daemonProc.killed) return;
  const cfg = vscode.workspace.getConfiguration('ferritex');
  daemonPort = cfg.get('port', 8421);
  const bin = resolveFerritexBinary(doc.uri);
  const cwd = path.dirname(doc.uri.fsPath);

  await new Promise((resolve, reject) => {
    let settled = false;
    let timer = null;
    let stdoutText = '';
    let stderrText = '';
    const finish = (err) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (err) reject(err);
      else resolve();
    };
    const proc = cp.spawn(bin, ['serve', doc.uri.fsPath, '--port', String(daemonPort)], {
      cwd,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    daemonProc = proc;
    proc.stdout.on('data', (chunk) => {
      if (settled) return;
      // The server prints this line only after it has bound its port.
      stdoutText += chunk.toString('utf8');
      if (stdoutText.includes('ready on http://')) finish();
    });
    proc.stderr.on('data', (chunk) => {
      // Keep draining stderr so the server never blocks on a full pipe; keep the
      // tail to explain an early exit (e.g. the port is already in use).
      stderrText = (stderrText + chunk.toString('utf8')).slice(-2000);
    });
    proc.on('error', (err) => finish(err));
    proc.on('exit', (code, signal) => {
      if (daemonProc === proc) daemonProc = null;
      const detail = stderrText.trim() || `exit ${signal || code}`;
      finish(new Error(`ferritex serve stopped before it was ready: ${detail}`));
    });
    // The port is bound before the initial compile, so once the process has been up
    // this long, requests simply wait for it even if the ready line is still pending.
    timer = setTimeout(() => finish(), 15000);
  });
}

function updateDiagnostics(docUri, diags) {
  if (!diagnosticCollection || !docUri) return;
  const vsDiags = (diags || []).map((d) => {
    const lineIdx = Math.max(0, (d.line || 1) - 1);
    const range = new vscode.Range(lineIdx, 0, lineIdx, 120);
    const diag = new vscode.Diagnostic(range, d.msg || 'TeX diagnostic', vscode.DiagnosticSeverity.Warning);
    diag.source = 'ferritex';
    return diag;
  });
  diagnosticCollection.set(docUri, vsDiags);
}

async function pushLiveCompile(doc, cold = false) {
  if (!previewPanel) return;
  const text = doc.getText();
  if (inflightCompile) {
    queuedDocText = { doc, cold };
    return;
  }
  inflightCompile = true;
  try {
    await ensureDaemonRunning(doc);
    const endpoint = cold ? '/api/compile?cold=1' : '/api/compile';
    const data = await httpRequestJson('POST', endpoint, text);
    const ms = (data.e2e_us / 1000).toFixed(2);
    statusBarItem.text = `$(zap) Ferritex: ${ms} ms`;
    statusBarItem.show();
    updateDiagnostics(doc.uri, data.payload.diagnostics);
    previewPanel.webview.postMessage({
      type: 'delta',
      engineMs: data.e2e_us / 1000,
      payload: data.payload,
    });
  } catch (err) {
    statusBarItem.text = '$(warning) Ferritex offline';
    statusBarItem.tooltip = String((err && err.message) || err);
    statusBarItem.show();
  } finally {
    inflightCompile = false;
    if (queuedDocText) {
      const next = queuedDocText;
      queuedDocText = null;
      pushLiveCompile(next.doc, next.cold);
    }
  }
}

async function handleInverseJump(pageIndex, xBp, yBp) {
  if (!activeTexUri) return;
  try {
    const loc = await httpRequestJson(
      'GET',
      `/api/synctex/inverse?page=${pageIndex}&x=${Number(xBp).toFixed(2)}&y=${Number(yBp).toFixed(2)}`
    );
    if (!loc || !loc.found) return;
    const doc = await vscode.workspace.openTextDocument(activeTexUri);
    const editor = await vscode.window.showTextDocument(doc, vscode.ViewColumn.One, false);
    const lineIdx = Math.max(0, Math.min((loc.line || 1) - 1, doc.lineCount - 1));
    const range = doc.lineAt(lineIdx).range;
    editor.selection = new vscode.Selection(range.start, range.start);
    editor.revealRange(range, vscode.TextEditorRevealType.InCenter);
    if (flashDecoration) {
      editor.setDecorations(flashDecoration, [range]);
      setTimeout(() => editor.setDecorations(flashDecoration, []), 900);
    }
    if (previewPanel) {
      previewPanel.webview.postMessage({
        type: 'synctex_forward',
        rect: {
          found: true,
          page_index: loc.page_index,
          x_bp: loc.x_bp,
          y_bp: loc.y_bp,
          width_bp: loc.width_bp,
          height_bp: loc.height_bp,
        },
      });
    }
  } catch (_) {
    // Ignore transient inverse lookup error
  }
}

function buildWebviewHtml() {
  return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<style>
  body { margin: 0; background: #141c2b; color: #f8fafc; font-family: system-ui, sans-serif; display: flex; flex-direction: column; height: 100vh; overflow: hidden; }
  header { padding: 7px 14px; background: #0b1120; border-bottom: 1px solid #334155; display: flex; justify-content: space-between; font-family: ui-monospace, monospace; font-size: 11.5px; color: #94a3b8; }
  header strong { color: #38bdf8; }
  #pages { flex: 1; overflow-y: auto; padding: 18px; display: flex; flex-direction: column; align-items: center; gap: 18px; }
  .card { width: min(100%, 720px); background: #fff; position: relative; box-shadow: 0 10px 28px rgba(0,0,0,0.45); border-radius: 2px; }
  .card svg { width: 100%; height: auto; display: block; cursor: crosshair; }
  .sync-box { position: absolute; background: rgba(56,189,248,0.24); border: 1.5px solid #0284c7; pointer-events: none; display: none; border-radius: 2px; }
</style>
</head>
<body>
<header>
  <span id="lat">Ferritex Live CoW Preview</span>
  <span id="stats">Click any line on page for Inverse SyncTeX</span>
</header>
<div id="pages"></div>
<script>
const vscode = acquireVsCodeApi();
const pagesEl = document.getElementById('pages');
const latEl = document.getElementById('lat');
const statsEl = document.getElementById('stats');
let cards = [];

function showRect(rect) {
  for (const c of cards) c.querySelector('.sync-box').style.display = 'none';
  if (!rect || !rect.found) return;
  const card = cards[rect.page_index];
  if (!card) return;
  const svg = card.querySelector('svg');
  const box = card.querySelector('.sync-box');
  if (!svg || !box) return;
  const vb = svg.viewBox && svg.viewBox.baseVal ? svg.viewBox.baseVal : { width: 612, height: 792 };
  const pw = vb.width || 612, ph = vb.height || 792;
  box.style.left = (rect.x_bp / pw * 100) + '%';
  box.style.top = (rect.y_bp / ph * 100) + '%';
  box.style.width = (rect.width_bp / pw * 100) + '%';
  box.style.height = (rect.height_bp / ph * 100) + '%';
  box.style.display = 'block';
  box.scrollIntoView({ behavior: 'smooth', block: 'center' });
}

window.addEventListener('message', (ev) => {
  const msg = ev.data;
  if (msg.type === 'delta') {
    const st = msg.payload.stats;
    while (cards.length > st.total_pages) cards.pop().remove();
    while (cards.length < st.total_pages) {
      const c = document.createElement('div');
      c.className = 'card';
      c.dataset.pageIndex = String(cards.length);
      c.innerHTML = '<div class="holder"></div><div class="sync-box"></div>';
      pagesEl.appendChild(c);
      cards.push(c);
    }
    for (const dp of msg.payload.dirty_pages) {
      if (cards[dp.index]) cards[dp.index].querySelector('.holder').innerHTML = dp.svg;
    }
    latEl.innerHTML = 'Engine: <strong>' + msg.engineMs.toFixed(2) + ' ms</strong>';
    statsEl.textContent = 'P' + st.resumed_from_page + ' resume · ' + st.pages_recompiled + '/' + st.total_pages + ' dirty · CoW ' + st.cow_shared + '/' + st.cow_total;
  } else if (msg.type === 'synctex_forward') {
    showRect(msg.rect);
  }
});

pagesEl.addEventListener('click', (ev) => {
  if (ev.target.closest('a[href]')) return;
  const card = ev.target.closest('.card');
  if (!card) return;
  const svg = card.querySelector('svg');
  if (!svg) return;
  const r = svg.getBoundingClientRect();
  const vb = svg.viewBox && svg.viewBox.baseVal ? svg.viewBox.baseVal : { width: 612, height: 792 };
  const xBp = ((ev.clientX - r.left) / Math.max(r.width, 1)) * (vb.width || 612);
  const yBp = ((ev.clientY - r.top) / Math.max(r.height, 1)) * (vb.height || 792);
  vscode.postMessage({ type: 'inverse_click', pageIndex: Number(card.dataset.pageIndex || 0), xBp, yBp });
});
</script>
</body>
</html>`;
}

function activate(context) {
  diagnosticCollection = vscode.languages.createDiagnosticCollection('ferritex');
  statusBarItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Right, 100);
  statusBarItem.command = 'ferritex.openPreview';
  flashDecoration = vscode.window.createTextEditorDecorationType({
    backgroundColor: 'rgba(56, 189, 248, 0.22)',
    isWholeLine: true,
  });

  const openCmd = vscode.commands.registerCommand('ferritex.openPreview', async () => {
    const editor = vscode.window.activeTextEditor;
    if (!editor) return;
    activeTexUri = editor.document.uri;

    if (previewPanel) {
      previewPanel.reveal(vscode.ViewColumn.Beside);
    } else {
      previewPanel = vscode.window.createWebviewPanel(
        'ferritexPreview',
        'Ferritex Live Preview',
        vscode.ViewColumn.Beside,
        { enableScripts: true, retainContextWhenHidden: true }
      );
      previewPanel.webview.html = buildWebviewHtml();
      previewPanel.webview.onDidReceiveMessage((msg) => {
        if (msg.type === 'inverse_click') {
          handleInverseJump(msg.pageIndex, msg.xBp, msg.yBp);
        }
      });
      previewPanel.onDidDispose(() => {
        previewPanel = null;
      });
    }
    await pushLiveCompile(editor.document, true);
  });

  const fwdCmd = vscode.commands.registerCommand('ferritex.forwardSync', async () => {
    const editor = vscode.window.activeTextEditor;
    if (!editor || !previewPanel) return;
    const line = editor.selection.active.line + 1;
    try {
      const rect = await httpRequestJson('GET', `/api/synctex/forward?line=${line}`);
      previewPanel.webview.postMessage({ type: 'synctex_forward', rect });
    } catch (_) {}
  });

  const pdfCmd = vscode.commands.registerCommand('ferritex.exportPdf', async () => {
    const editor = vscode.window.activeTextEditor;
    if (!editor) return;
    await editor.document.save();
    const bin = resolveFerritexBinary(editor.document.uri);
    const texPath = editor.document.uri.fsPath;
    cp.execFile(bin, ['build', texPath, '--synctex'], { cwd: path.dirname(texPath) }, (err, stdout, stderr) => {
      if (err) {
        vscode.window.showErrorMessage(`Ferritex PDF build failed: ${stderr || err.message}`);
      } else {
        vscode.window.showInformationMessage((stdout || 'Ferritex PDF + SyncTeX exported.').trim().split('\n')[0]);
      }
    });
  });

  const changeSub = vscode.workspace.onDidChangeTextDocument((ev) => {
    if (previewPanel && activeTexUri && ev.document.uri.toString() === activeTexUri.toString()) {
      pushLiveCompile(ev.document, false);
    }
  });

  const selSub = vscode.window.onDidChangeTextEditorSelection((ev) => {
    if (!previewPanel || !activeTexUri) return;
    if (ev.textEditor.document.uri.toString() !== activeTexUri.toString()) return;
    const autoSync = vscode.workspace.getConfiguration('ferritex').get('autoSyncOnCursor', false);
    if (autoSync) {
      vscode.commands.executeCommand('ferritex.forwardSync');
    }
  });

  context.subscriptions.push(
    diagnosticCollection,
    statusBarItem,
    flashDecoration,
    openCmd,
    fwdCmd,
    pdfCmd,
    changeSub,
    selSub
  );
}

function deactivate() {
  if (daemonProc && !daemonProc.killed) {
    daemonProc.kill();
    daemonProc = null;
  }
}

module.exports = { activate, deactivate };
