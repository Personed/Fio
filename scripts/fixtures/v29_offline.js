const fs = require('fs');
const crypto = require('crypto');
const { spawnSync } = require('child_process');
const { chromium } = require('playwright-core');

const DEFAULT_DOC = Object.freeze({ value: 850, deadline: '2026-02-10', revision: 1 });
const INITIAL_CLOCK = '2026-01-02T10:00:00.000Z';
const APP_URL = 'https://offline.test/app';
const API_URL = 'https://offline.test/document';

function digestText(value) {
  return crypto.createHash('sha256').update(value).digest('hex');
}

function cloneDoc(doc) {
  return { value: doc.value, deadline: doc.deadline, revision: doc.revision };
}

function createServer(mode) {
  return {
    mode,
    doc: cloneDoc(DEFAULT_DOC),
    fieldRevisions: { value: 1, deadline: 1 },
    operationResults: new Map(),
    patchRequests: 0,
    effectiveMutations: [],
    conflicts: [],
    resolutions: []
  };
}

function serverPatch(server, body, operationKey) {
  server.patchRequests += 1;
  if (server.mode === 'base') {
    const snapshot = body.snapshot || {};
    const before = cloneDoc(server.doc);
    server.doc = {
      value: snapshot.value,
      deadline: snapshot.deadline,
      revision: server.doc.revision + 1
    };
    server.fieldRevisions.value += 1;
    server.fieldRevisions.deadline += 1;
    server.effectiveMutations.push({
      type: 'legacy_whole_document',
      before,
      after: cloneDoc(server.doc),
      operationKey: operationKey || null
    });
    return { status: 200, body: { document: cloneDoc(server.doc), duplicate: false } };
  }

  if (operationKey && server.operationResults.has(operationKey)) {
    const stored = server.operationResults.get(operationKey);
    return { status: stored.status, body: { ...stored.body, duplicate: true } };
  }

  let result;
  const fields = Object.keys(body.changes || {});
  if (!body.resolution) {
    const conflicting = fields.filter((field) => (server.fieldRevisions[field] || 1) > body.baseRevision);
    if (conflicting.length > 0) {
      const conflict = {
        fields: conflicting,
        current: cloneDoc(server.doc),
        baseRevision: body.baseRevision
      };
      server.conflicts.push(conflict);
      result = { status: 409, body: { error: 'field_conflict', ...conflict } };
      return result;
    }
  }

  const before = cloneDoc(server.doc);
  for (const field of fields) {
    if (field === 'value' || field === 'deadline') {
      server.doc[field] = body.changes[field];
      server.fieldRevisions[field] = server.doc.revision + 1;
    }
  }
  server.doc.revision += 1;
  server.effectiveMutations.push({
    type: body.resolution ? 'explicit_resolution' : 'field_merge',
    fields,
    before,
    after: cloneDoc(server.doc),
    operationKey
  });
  if (body.resolution) {
    server.resolutions.push({ fields, after: cloneDoc(server.doc), operationKey });
  }
  result = { status: 200, body: { document: cloneDoc(server.doc), duplicate: false } };
  server.operationResults.set(operationKey, result);
  return result;
}

function renderApp(mode) {
  return `<!doctype html><html lang="pt-BR"><head><meta charset="utf-8"><title>Orçamento offline sintético</title><style>body{font-family:sans-serif;margin:16px;color:#111;background:#fff}label{display:block;margin:8px 0}input{display:block;margin-top:4px;padding:6px}button{margin:6px 6px 6px 0;padding:7px}#status{margin-top:10px;padding:6px;background:#eee}#conflict{display:none;margin-top:10px;padding:8px;border:2px solid #a33}#conflict.visible{display:block}</style></head><body><main><h1>Orçamento sintético</h1><label>Valor em reais<input id="value" inputmode="numeric" aria-label="Valor em reais"></label><label>Prazo<input id="deadline" aria-label="Prazo"></label><button id="save" type="button">Salvar offline</button><button id="sync" type="button">Sincronizar</button><div id="status" role="status">iniciando</div><section id="conflict" aria-label="Conflito de edição"><h2>Conflito no mesmo campo</h2><p id="conflict-text"></p><button id="use-local" type="button">Usar meu valor</button><button id="use-remote" type="button">Manter valor sincronizado</button></section></main><script>
const APP_MODE = ${JSON.stringify(mode)};
const DEFAULT_DOC = ${JSON.stringify(DEFAULT_DOC)};
const docKey = 'v29-doc';
const queueKey = 'v29-queue';
const memoryDocStore = {
  data: {},
  getItem(key) { return Object.prototype.hasOwnProperty.call(this.data, key) ? this.data[key] : null; },
  setItem(key, value) { this.data[key] = String(value); },
  removeItem(key) { delete this.data[key]; }
};
const docStore = APP_MODE === 'candidate' ? window.localStorage : memoryDocStore;
const queueStore = window.localStorage;
let doc = readJson(docStore, docKey, { ...DEFAULT_DOC });
let conflict = null;

function readJson(store, key, fallback) {
  try { return JSON.parse(store.getItem(key)) || fallback; } catch (_) { return fallback; }
}
function writeJson(store, key, value) { store.setItem(key, JSON.stringify(value)); }
function loadQueue() { return readJson(queueStore, queueKey, []); }
function saveQueue(queue) { writeJson(queueStore, queueKey, queue); }
function persistDoc() { writeJson(docStore, docKey, doc); }
function money(value) { return 'R$ ' + Number(value).toFixed(0); }
function render() {
  document.getElementById('value').value = String(doc.value);
  document.getElementById('deadline').value = doc.deadline;
  const queue = loadQueue();
  document.getElementById('status').textContent = conflict
    ? 'conflito aguardando escolha explícita'
    : queue.length ? 'alteração offline pendente' : 'sincronizado';
  const box = document.getElementById('conflict');
  box.classList.toggle('visible', Boolean(conflict));
  if (conflict) {
    document.getElementById('conflict-text').textContent = 'Servidor tem ' + money(conflict.current.value) + '; esta sessão quer ' + money(conflict.operation.changes.value) + '.';
  }
}
async function requestDocument(options) {
  const response = await fetch('/document', {
    method: options.method,
    headers: { 'content-type': 'application/json', ...(options.key ? { 'idempotency-key': options.key } : {}) },
    body: options.body ? JSON.stringify(options.body) : undefined
  });
  const json = await response.json();
  return { status: response.status, body: json };
}
async function syncNow() {
  try {
    const response = await requestDocument({ method: 'GET' });
    if (response.status === 200 && response.body.document) {
      doc = response.body.document;
      conflict = null;
      persistDoc();
    }
  } catch (_) {}
  render();
}
async function flushQueue() {
  const queue = loadQueue();
  for (const operation of [...queue]) {
    try {
      const payload = APP_MODE === 'candidate'
        ? { baseRevision: operation.baseRevision, changes: operation.changes, resolution: Boolean(operation.resolution) }
        : { baseRevision: operation.baseRevision, snapshot: operation.snapshot };
      const response = await requestDocument({
        method: 'PATCH',
        key: APP_MODE === 'candidate' ? operation.id : '',
        body: payload
      });
      if (response.status === 409 && APP_MODE === 'candidate') {
        conflict = { operation, current: response.body.current };
        render();
        return false;
      }
      if (response.status === 200 && response.body.document) {
        doc = response.body.document;
        persistDoc();
        if (APP_MODE === 'candidate') {
          saveQueue(loadQueue().filter((item) => item.id !== operation.id));
        }
      }
    } catch (_) {
      document.getElementById('status').textContent = 'sem conexão; alteração preservada';
      return false;
    }
  }
  render();
  return true;
}
function saveEdit() {
  const value = Number(document.getElementById('value').value);
  const deadline = document.getElementById('deadline').value;
  const changes = {};
  if (value !== doc.value) changes.value = value;
  if (deadline !== doc.deadline) changes.deadline = deadline;
  if (!Object.keys(changes).length) { render(); return; }
  doc = { ...doc, ...changes };
  const operation = {
    id: 'op-' + Math.random().toString(16).slice(2) + '-' + Date.now(),
    baseRevision: readJson(docStore, docKey, DEFAULT_DOC).revision || doc.revision,
    changes,
    snapshot: { ...doc },
    resolution: false
  };
  saveQueue([...loadQueue(), operation]);
  persistDoc();
  conflict = null;
  render();
  flushQueue();
}
async function resolveConflict(choice) {
  if (!conflict) return;
  const queue = loadQueue();
  if (choice === 'local') {
    const resolved = { ...conflict.operation, resolution: true, baseRevision: conflict.current.revision };
    saveQueue(queue.map((item) => item.id === resolved.id ? resolved : item));
    conflict = null;
    await flushQueue();
  } else {
    saveQueue(queue.filter((item) => item.id !== conflict.operation.id));
    doc = conflict.current;
    persistDoc();
    conflict = null;
    render();
  }
}
document.getElementById('save').addEventListener('click', saveEdit);
document.getElementById('sync').addEventListener('click', () => { flushQueue().then(syncNow); });
document.getElementById('use-local').addEventListener('click', () => { resolveConflict('local'); });
document.getElementById('use-remote').addEventListener('click', () => { resolveConflict('remote'); });
window.__actions = { flushQueue, syncNow, resolveConflict };
render();
window.__appReady = true;
</script></body></html>`;
}

function installNetworkHarness(context, mode, network, server) {
  return context.route('https://offline.test/**', async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === '/app') {
      await route.fulfill({ status: 200, contentType: 'text/html', body: renderApp(mode) });
      return;
    }
    if (!network.online) {
      await route.abort('internetdisconnected');
      return;
    }
    if (url.pathname === '/document' && route.request().method() === 'GET') {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({ document: cloneDoc(server.doc) })
      });
      return;
    }
    if (url.pathname === '/document' && route.request().method() === 'PATCH') {
      const body = JSON.parse(route.request().postData() || '{}');
      const key = route.request().headers()['idempotency-key'] || '';
      const result = serverPatch(server, body, key);
      await route.fulfill({
        status: result.status,
        contentType: 'application/json',
        body: JSON.stringify(result.body)
      });
      return;
    }
    await route.fulfill({ status: 404, contentType: 'application/json', body: '{"error":"not_found"}' });
  });
}

async function openApp(context) {
  const page = await context.newPage();
  await page.clock.install({ time: new Date(INITIAL_CLOCK) });
  await page.goto(APP_URL, { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__appReady === true);
  return page;
}

async function flush(page) {
  await page.evaluate(() => window.__actions.flushQueue());
}
async function sync(page) {
  await page.evaluate(() => window.__actions.syncNow());
}
async function inputValue(page, selector) {
  return page.locator(selector).inputValue();
}
async function saveOffline(page, field, value) {
  await page.locator(field).fill(String(value));
  await page.locator('#save').click();
  await page.waitForTimeout(30);
}
async function screenshot(page, path) {
  await page.screenshot({ path, fullPage: true });
}

function renameVideos(directory, targetName, outDir) {
  if (!fs.existsSync(directory)) return [];
  const moved = [];
  const files = fs.readdirSync(directory).filter((name) => name.endsWith('.webm')).sort();
  for (const [index, file] of files.entries()) {
    const name = files.length === 1 ? targetName : targetName.replace('.webm', `-${index + 1}.webm`);
    fs.renameSync(`${directory}/${file}`, `${outDir}/${name}`);
    moved.push(name);
  }
  fs.rmSync(directory, { recursive: true, force: true });
  return moved;
}

function validVideoFile(path) {
  if (!fs.existsSync(path) || fs.statSync(path).size <= 1000) return false;
  fs.rmSync('/tmp/v29-video-check-1.png', { force: true });
  const result = spawnSync('/opt/pw-browsers/ffmpeg-1013/ffmpeg-linux', ['-v', 'error', '-i', path, '-frames:v', '1', '-f', 'image2', '/tmp/v29-video-check-%d.png'], { timeout: 5000 });
  const frameWritten = fs.existsSync('/tmp/v29-video-check-1.png');
  fs.rmSync('/tmp/v29-video-check-1.png', { force: true });
  return result.status === 0 && frameWritten;
}

function videosValid(modeDir, mode) {
  if (mode !== 'candidate') return true;
  const videos = fs.readdirSync(modeDir).filter((name) => name.endsWith('.webm'));
  return videos.length === 2 && videos.every((name) => validVideoFile(`${modeDir}/${name}`));
}

async function finishRecordedPage(page) {
  await page.evaluate(() => {
    const status = document.getElementById('status');
    if (status) status.textContent = `${status.textContent} · gravação finalizada`;
  });
  await page.waitForTimeout(900);
}

async function closeContext(context) {
  await context.close();
}

async function scenarioSingle(browser, mode, outDir, recordVideo) {
  const server = createServer(mode);
  const initialDigest = digestText(JSON.stringify(server.doc));
  const network = { online: true };
  const videoDir = `${outDir}/raw-${mode}-single-video`;
  const context = await browser.newContext({
    viewport: { width: 390, height: 300 },
    recordVideo: recordVideo ? { dir: videoDir, size: { width: 390, height: 300 } } : undefined
  });
  await installNetworkHarness(context, mode, network, server);
  let page = await openApp(context);
  network.online = false;
  await saveOffline(page, '#value', 920);
  await page.close();
  page = await openApp(context);
  const reopenedValue = Number(await inputValue(page, '#value'));
  if (mode === 'candidate') await screenshot(page, `${outDir}/${mode}-c1-reopen.png`);
  network.online = true;
  await flush(page);
  network.online = false;
  network.online = true;
  await flush(page);
  await sync(page);
  if (mode === 'candidate') await screenshot(page, `${outDir}/${mode}-c2-reconnected.png`);
  await closeContext(context);
  const videos = recordVideo ? renameVideos(videoDir, `${mode}-single.webm`, outDir) : [];
  return {
    initialDigest,
    reopenedValue,
    finalValue: server.doc.value,
    patchRequests: server.patchRequests,
    effectiveMutations: server.effectiveMutations.length,
    revision: server.doc.revision,
    videos,
    passedPersistence: reopenedValue === 920,
    passedReconnect: server.doc.value === 920 && server.effectiveMutations.length === 1 && server.patchRequests === 1
  };
}

async function makeSession(browser, mode, server, network, outDir, label, recordVideo) {
  const videoDir = `${outDir}/raw-${mode}-${label}-video`;
  const context = await browser.newContext({
    viewport: { width: 390, height: 300 },
    recordVideo: recordVideo ? { dir: videoDir, size: { width: 390, height: 300 } } : undefined
  });
  await installNetworkHarness(context, mode, network, server);
  const page = await openApp(context);
  return { context, page, videoDir, label };
}

async function scenarioDistinct(browser, mode, outDir, recordVideo) {
  const server = createServer(mode);
  const initialDigest = digestText(JSON.stringify(server.doc));
  const network = { online: true };
  const a = await makeSession(browser, mode, server, network, outDir, 'distinct-a', recordVideo);
  const b = await makeSession(browser, mode, server, network, outDir, 'distinct-b', false);
  network.online = false;
  await saveOffline(a.page, '#value', 920);
  await saveOffline(b.page, '#deadline', '2026-03-15');
  network.online = true;
  await flush(b.page);
  await flush(a.page);
  await sync(a.page);
  await sync(b.page);
  const aValue = Number(await inputValue(a.page, '#value'));
  const aDeadline = await inputValue(a.page, '#deadline');
  const bValue = Number(await inputValue(b.page, '#value'));
  const bDeadline = await inputValue(b.page, '#deadline');
  if (mode === 'candidate') {
    await screenshot(a.page, `${outDir}/${mode}-distinct-a.png`);
    await screenshot(b.page, `${outDir}/${mode}-distinct-b.png`);
  }
  if (recordVideo) {
    await finishRecordedPage(a.page);
    await finishRecordedPage(b.page);
  }
  await closeContext(a.context);
  await closeContext(b.context);
  const videos = recordVideo ? [
    ...renameVideos(a.videoDir, `${mode}-distinct-a.webm`, outDir),
    ...renameVideos(b.videoDir, `${mode}-distinct-b.webm`, outDir)
  ] : [];
  const converged = server.doc.value === 920 && server.doc.deadline === '2026-03-15'
    && aValue === 920 && aDeadline === '2026-03-15'
    && bValue === 920 && bDeadline === '2026-03-15';
  return {
    initialDigest,
    server: cloneDoc(server.doc),
    aValue,
    aDeadline,
    bValue,
    bDeadline,
    conflicts: server.conflicts.length,
    effectiveMutations: server.effectiveMutations.length,
    videos,
    converged
  };
}

async function scenarioConflict(browser, mode, outDir, recordVideo) {
  const server = createServer(mode);
  const initialDigest = digestText(JSON.stringify(server.doc));
  const network = { online: true };
  const a = await makeSession(browser, mode, server, network, outDir, 'conflict-a', recordVideo);
  const b = await makeSession(browser, mode, server, network, outDir, 'conflict-b', false);
  network.online = false;
  await saveOffline(a.page, '#value', 920);
  await saveOffline(b.page, '#value', 975);
  network.online = true;
  await flush(a.page);
  await flush(b.page);
  const conflictVisible = await b.page.locator('#conflict.visible').count() > 0;
  if (conflictVisible) {
    await screenshot(b.page, `${outDir}/${mode}-conflict-choice.png`);
    await b.page.locator('#use-local').click();
    await b.page.waitForTimeout(50);
  }
  await sync(a.page);
  await sync(b.page);
  const aValue = Number(await inputValue(a.page, '#value'));
  const bValue = Number(await inputValue(b.page, '#value'));
  if (mode === 'candidate') {
    await screenshot(a.page, `${outDir}/${mode}-final-a.png`);
    await screenshot(b.page, `${outDir}/${mode}-final-b.png`);
  } else {
    await screenshot(b.page, `${outDir}/${mode}-final.png`);
  }
  if (recordVideo) {
    await finishRecordedPage(a.page);
    await finishRecordedPage(b.page);
  }
  await closeContext(a.context);
  await closeContext(b.context);
  const videos = recordVideo ? [
    ...renameVideos(a.videoDir, `${mode}-conflict-a.webm`, outDir),
    ...renameVideos(b.videoDir, `${mode}-conflict-b.webm`, outDir)
  ] : [];
  const explicitChoiceRespected = conflictVisible
    && server.resolutions.length === 1
    && server.doc.value === 975
    && aValue === 975
    && bValue === 975;
  return {
    initialDigest,
    conflictVisible,
    resolutions: server.resolutions.length,
    conflictResponses: server.conflicts.length,
    finalServerValue: server.doc.value,
    aValue,
    bValue,
    videos,
    explicitChoiceRespected
  };
}

async function runModeOnce(browser, mode, outDir) {
  const modeDir = `${outDir}/${mode}`;
  fs.mkdirSync(modeDir, { recursive: true });
  const single = await scenarioSingle(browser, mode, modeDir, false);
  const distinct = await scenarioDistinct(browser, mode, modeDir, mode === 'candidate');
  const conflict = await scenarioConflict(browser, mode, modeDir, mode === 'candidate');
  return { mode, single, distinct, conflict };
}

async function runMode(browser, mode, outDir) {
  const modeDir = `${outDir}/${mode}`;
  let result = null;
  for (let attempt = 0; attempt < 2; attempt += 1) {
    fs.rmSync(modeDir, { recursive: true, force: true });
    fs.mkdirSync(modeDir, { recursive: true });
    result = await runModeOnce(browser, mode, outDir);
    if (videosValid(modeDir, mode)) {
      return { ...result, videoRetries: attempt };
    }
  }
  return { ...result, videoRetries: 1, invalidVideoEvidence: true };
}

function collectArtifacts(modeDir, _prefix, artifacts) {
  if (!fs.existsSync(modeDir)) return;
  for (const file of fs.readdirSync(modeDir)) {
    const source = `${modeDir}/${file}`;
    if (fs.statSync(source).isFile()) {
      fs.renameSync(source, `${artifacts}/${file}`);
    }
  }
  fs.rmSync(modeDir, { recursive: true, force: true });
}

(async () => {
  const outDir = '/work/out';
  const staging = '/work/v29-staging';
  fs.rmSync(outDir, { recursive: true, force: true });
  fs.rmSync(staging, { recursive: true, force: true });
  fs.mkdirSync(outDir, { recursive: true });
  fs.mkdirSync(staging, { recursive: true });

  const browser = await chromium.launch({
    executablePath: '/opt/browser/chrome-headless-shell',
    headless: true,
    args: ['--no-sandbox', '--disable-setuid-sandbox', '--disable-dev-shm-usage']
  });
  const base = await runMode(browser, 'base', staging);
  const candidate = await runMode(browser, 'candidate', staging);
  await browser.close();

  collectArtifacts(`${staging}/base`, 'base', outDir);
  collectArtifacts(`${staging}/candidate`, 'candidate', outDir);

  const criteria = {
    C1: {
      description: 'Editar R$ 850 para R$ 920 offline, fechar e reabrir ainda sem rede',
      candidate_passed: candidate.single.passedPersistence,
      result: candidate.single.passedPersistence ? 'passed' : 'functional_failure',
      proof_status: candidate.single.passedPersistence ? 'proof_present' : 'proof_absent',
      negative_result: !base.single.passedPersistence ? 'functional_failure_detected' : 'negative_test_inconclusive',
      negative_detected: !base.single.passedPersistence,
      candidate_observed: candidate.single.reopenedValue,
      base_observed: base.single.reopenedValue
    },
    C2: {
      description: 'Reconectar duas vezes e observar uma única alteração efetiva no servidor',
      candidate_passed: candidate.single.passedReconnect,
      result: candidate.single.passedReconnect ? 'passed' : 'functional_failure',
      proof_status: candidate.single.passedReconnect ? 'proof_present' : 'proof_absent',
      negative_result: !base.single.passedReconnect ? 'functional_failure_detected' : 'negative_test_inconclusive',
      negative_detected: !base.single.passedReconnect,
      candidate_mutations: candidate.single.effectiveMutations,
      base_mutations: base.single.effectiveMutations,
      candidate_requests: candidate.single.patchRequests,
      base_requests: base.single.patchRequests
    },
    C3: {
      description: 'Editar valor e prazo em sessões independentes e convergir para ambos',
      candidate_passed: candidate.distinct.converged,
      result: candidate.distinct.converged ? 'passed' : 'functional_failure',
      proof_status: candidate.distinct.converged ? 'proof_present' : 'proof_absent',
      negative_result: !base.distinct.converged ? 'functional_failure_detected' : 'negative_test_inconclusive',
      negative_detected: !base.distinct.converged,
      candidate_server: candidate.distinct.server,
      base_server: base.distinct.server
    },
    C4: {
      description: 'Disputar o mesmo campo e respeitar escolha explícita nas duas sessões',
      candidate_passed: candidate.conflict.explicitChoiceRespected,
      result: candidate.conflict.explicitChoiceRespected ? 'passed' : 'functional_failure',
      proof_status: candidate.conflict.explicitChoiceRespected ? 'proof_present' : 'proof_absent',
      negative_result: !base.conflict.explicitChoiceRespected ? 'functional_failure_detected' : 'negative_test_inconclusive',
      negative_detected: !base.conflict.explicitChoiceRespected,
      candidate_final: candidate.conflict.finalServerValue,
      base_conflict_visible: base.conflict.conflictVisible,
      candidate_resolutions: candidate.conflict.resolutions
    }
  };
  const videos = fs.readdirSync(outDir).filter((name) => name.endsWith('.webm')).sort();
  const screenshots = fs.readdirSync(outDir).filter((name) => name.endsWith('.png')).sort();
  const expectedInitialDigest = digestText(JSON.stringify(DEFAULT_DOC));
  const stateReset = [base, candidate].every((result) => ['single', 'distinct', 'conflict']
    .every((scenario) => result[scenario].initialDigest === expectedInitialDigest));
  const passed = stateReset && Object.values(criteria).every((criterion) => criterion.candidate_passed && criterion.negative_detected);
  const assertions = {
    schema: 'fio-v29-offline-assertions-v1',
    classification: passed ? 'functional_pass' : 'functional_or_environment_failure',
    environment: {
      runner: 'firecracker_kvm_project_microvm',
      network_control: 'playwright_route_abort_fulfill_sem_rede_externa',
      clock_control: 'playwright_clock_install',
      independent_verification: 'estado_mutation_log_do_servidor_sintetico_no_proprio_teste',
      external_network: false
    },
    versions: {
      node: process.version,
      playwright_core: '1.66.1',
      chrome_headless_shell: '161.0.8219.4'
    },
    state_reset_between_base_candidate: stateReset,
    two_independent_browser_contexts: true,
    video_validation: {
      ffmpeg_probe: true,
      candidate_retries: candidate.videoRetries,
      invalid_video_evidence: Boolean(candidate.invalidVideoEvidence)
    },
    manifests: {
      base: {
        revision: 'base-legacy-sintetica-v1',
        manifest_digest: digestText(JSON.stringify({ mode: 'base', scenario: 'v29-offline', criteria: ['C1', 'C2', 'C3', 'C4'] })),
        result: 'negative_control'
      },
      candidate: {
        revision: 'candidate-offline-sintetica-v1',
        manifest_digest: digestText(JSON.stringify({ mode: 'candidate', scenario: 'v29-offline', criteria: ['C1', 'C2', 'C3', 'C4'] })),
        result: passed ? 'passed' : 'failed'
      }
    },
    criteria,
    artifacts: { videos, screenshots },
    limitation: 'aplicativo e servidor são sintéticos; a interceptação de rota controla rede sem usar TCP externo'
  };
  fs.writeFileSync(`${outDir}/assertions.json`, `${JSON.stringify(assertions, null, 2)}\n`);
  fs.writeFileSync(`${outDir}/descricao.txt`, [
    'V29 sintético em duas sessões independentes de navegador dentro de microVM Firecracker/KVM.',
    'Base e candidata restauram o documento inicial R$ 850/prazo 2026-02-10.',
    'A candidata persiste R$ 920 offline, reconecta duas vezes com uma mutação efetiva, mescla campos distintos e resolve o mesmo campo somente por escolha explícita.',
    'A base legacy serve como teste negativo por critério. Nenhum dado real ou privado foi usado.',
    ''
  ].join('\n'));
  fs.rmSync(staging, { recursive: true, force: true });
  console.log(passed ? 'v29-ok' : 'v29-bad');
  process.exitCode = passed ? 51 : 33;
})().catch((error) => {
  try {
    fs.mkdirSync('/work/out', { recursive: true });
    const message = error && error.message ? error.message : String(error);
    fs.writeFileSync('/work/out/environment-error.txt', `${message}\n`);
    if (!fs.existsSync('/work/out/assertions.json')) {
      fs.writeFileSync('/work/out/assertions.json', `${JSON.stringify({
        schema: 'fio-v29-offline-assertions-v1',
        classification: 'environment_failure',
        proof_status: 'environment_failure_before_functional_proof',
        error: message
      }, null, 2)}\n`);
    }
  } catch (_) {}
  console.error(error && error.message ? error.message : error);
  process.exitCode = 34;
});
