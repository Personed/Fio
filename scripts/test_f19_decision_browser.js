#!/usr/bin/env node
const { spawn } = require('child_process');
const http = require('http');
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '..');
const { chromium } = require(path.join(root, 'web', 'node_modules', 'playwright-core'));
const webDir = path.join(root, 'web');
const outDir = path.join(root, 'docs', 'evidence', 'f19');
const backend = process.env.PLAN_BASE || 'http://127.0.0.1:4115';
const webBase = 'http://127.0.0.1:4300';
const session = process.env.F19_SESSION;
const csrf = process.env.F19_CSRF;
const decisionId = process.env.F19_DECISION_ID;
const exactText = process.env.F19_EXACT_TEXT;
if (!session || !csrf || !decisionId || !exactText) {
  throw new Error('F19_SESSION/F19_CSRF/F19_DECISION_ID/F19_EXACT_TEXT ausentes');
}

function assert(condition, label, detail) {
  if (!condition) {
    const suffix = detail === undefined ? '' : `: ${JSON.stringify(detail)}`;
    throw new Error(`${label}${suffix}`);
  }
}
async function waitHttp(url, timeoutMs = 20000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {}
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  throw new Error(`serviço indisponível: ${url}`);
}
async function startBackendProxy() {
  const target = new URL(backend);
  const proxy = http.createServer((clientRequest, clientResponse) => {
    const upstream = http.request({
      hostname: target.hostname,
      port: target.port,
      path: clientRequest.url,
      method: clientRequest.method,
      headers: { ...clientRequest.headers, host: target.host },
    }, (upstreamResponse) => {
      clientResponse.writeHead(upstreamResponse.statusCode || 502, upstreamResponse.headers);
      upstreamResponse.pipe(clientResponse);
    });
    upstream.on('error', () => {
      if (!clientResponse.headersSent) clientResponse.writeHead(502);
      clientResponse.end();
    });
    clientRequest.pipe(upstream);
  });
  await new Promise((resolve, reject) => {
    proxy.once('error', reject);
    proxy.listen(4100, '127.0.0.1', resolve);
  });
  return proxy;
}
function browserExecutable() {
  const candidates = [
    process.env.FIO_BROWSER_EXECUTABLE,
    '/home/ubuntu/.cache/ms-playwright/chromium_headless_shell-1255/chrome-headless-shell-linux64/chrome-headless-shell',
    '/home/ubuntu/.local/bin/google-chrome',
    '/usr/bin/chromium',
    '/usr/bin/google-chrome',
  ].filter(Boolean);
  const found = candidates.find((candidate) => fs.existsSync(candidate));
  if (!found) throw new Error('navegador Chromium/Chrome real não encontrado');
  return found;
}
async function textVisible(page, pattern) {
  await page.getByText(pattern).first().waitFor({ state: 'visible', timeout: 10000 });
}
function decisionCard(page) {
  return page.locator('article.decisao-humana').filter({ hasText: exactText }).first();
}
async function openDecisions(page) {
  await page.goto(webBase, { waitUntil: 'networkidle' });
  await page.getByRole('button', { name: 'Decisões' }).click();
  await textVisible(page, exactText);
}
async function slowResolveRoute(page, timing) {
  await page.route(`**/v1/decisions/${decisionId}/resolve`, async (route) => {
    timing.hitAt = Date.now();
    await new Promise((resolve) => setTimeout(resolve, 450));
    await route.continue();
  });
}
async function horizontalOverflowOk(page) {
  return page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth + 1);
}

(async () => {
  fs.mkdirSync(outDir, { recursive: true });
  const resultPath = path.join(outDir, 'decision-two-tabs-browser.json');
  fs.rmSync(resultPath, { force: true });
  fs.rmSync(path.join(outDir, 'decision-two-tabs-browser-error.log'), { force: true });
  const vite = spawn(process.execPath, [path.join(webDir, 'node_modules', 'vite', 'bin', 'vite.js'), '--host', '127.0.0.1', '--port', '4300', '--strictPort'], {
    cwd: webDir,
    stdio: ['ignore', 'pipe', 'pipe'],
    env: { ...process.env, BROWSER: 'none', FIO_API_PROXY_TARGET: backend },
  });
  let viteOutput = '';
  vite.stdout.on('data', (data) => { viteOutput += data.toString(); });
  vite.stderr.on('data', (data) => { viteOutput += data.toString(); });
  const browser = await chromium.launch({ executablePath: browserExecutable(), headless: true });
  const consoleErrors = [];
  const result = {
    schema: 'f19-decision-two-tabs-browser-v1',
    browser: 'chromium-real',
    decision_id: decisionId,
    console_errors: consoleErrors,
    screenshots: {},
  };
  let backendProxy;
  try {
    await waitHttp(`${backend}/health/ready`);
    const viteConfig = fs.readFileSync(path.join(webDir, 'vite.config.ts'), 'utf8');
    if (!viteConfig.includes('FIO_API_PROXY_TARGET')) {
      backendProxy = await startBackendProxy();
    }
    await waitHttp(webBase);
    const context = await browser.newContext({ viewport: { width: 1280, height: 820 }, locale: 'pt-BR' });
    await context.addCookies([
      { name: 'fio_session', value: session, url: webBase },
      { name: 'fio_csrf', value: csrf, url: webBase },
    ]);
    const pageA = await context.newPage();
    const pageB = await context.newPage();
    const expectedConflictConsole = [];
    for (const [name, page] of [['a', pageA], ['b', pageB]]) {
      page.on('console', (message) => {
        if (message.type() !== 'error') return;
        const url = message.location()?.url || 'sem-url';
        const text = `${name}: ${message.text()} @${url}`;
        if (url.includes(`/v1/decisions/${decisionId}/resolve`) && message.text().includes('409')) {
          expectedConflictConsole.push(text);
        } else {
          consoleErrors.push(text);
        }
      });
      page.on('pageerror', (error) => consoleErrors.push(`${name}: ${error.message}`));
    }
    await openDecisions(pageA);
    await openDecisions(pageB);
    result.pending_visible_in_both_tabs = true;
    const beforeShot = path.join(outDir, 'decision-two-tabs-before.webp');
    await decisionCard(pageA).screenshot({ path: beforeShot, type: 'webp', quality: 82 });
    result.screenshots.before = path.relative(root, beforeShot);

    const timingA = {};
    const timingB = {};
    await slowResolveRoute(pageA, timingA);
    await slowResolveRoute(pageB, timingB);
    const responsePromiseA = pageA.waitForResponse((response) => response.url().includes(`/v1/decisions/${decisionId}/resolve`) && response.request().method() === 'POST', { timeout: 12000 });
    const responsePromiseB = pageB.waitForResponse((response) => response.url().includes(`/v1/decisions/${decisionId}/resolve`) && response.request().method() === 'POST', { timeout: 12000 });
    const buttonName = /Aprovar: Autorizar e enfileirar envio de teste/;
    const buttonA = decisionCard(pageA).getByRole('button', { name: buttonName });
    const buttonB = decisionCard(pageB).getByRole('button', { name: buttonName });
    assert(await buttonA.count() === 1 && await buttonB.count() === 1, 'botão de aprovação não estava visível nas duas abas');
    await Promise.all([buttonA.click(), buttonB.click()]);
    const [responseA, responseB] = await Promise.all([responsePromiseA, responsePromiseB]);
    const statusA = responseA.status();
    const statusB = responseB.status();
    result.tab_statuses = { a: statusA, b: statusB };
    result.click_route_hit_gap_ms = Math.abs((timingA.hitAt || 0) - (timingB.hitAt || 0));
    assert(timingA.hitAt && timingB.hitAt && Number.isFinite(result.click_route_hit_gap_ms) && result.click_route_hit_gap_ms < 450, 'cliques das abas não concorreram na mesma janela', result);
    assert([statusA, statusB].sort((left, right) => left - right).join(',') === '200,409', 'corrida visual não produziu uma aprovação e um conflito', result.tab_statuses);

    const pages = { a: pageA, b: pageB };
    const winnerKey = statusA === 200 ? 'a' : 'b';
    const loserKey = winnerKey === 'a' ? 'b' : 'a';
    const winner = pages[winnerKey];
    const loser = pages[loserKey];
    result.winner_tab = winnerKey;
    await decisionCard(winner).getByText(/applied · versão/).waitFor({ state: 'visible', timeout: 10000 });
    result.winner_applied_visible = true;
    await loser.getByRole('alert').filter({ hasText: 'A decisão não foi aplicada' }).waitFor({ state: 'visible', timeout: 10000 });
    result.loser_conflict_visible = true;
    await decisionCard(loser).getByText(/applied · versão/).waitFor({ state: 'visible', timeout: 10000 });
    assert(await decisionCard(loser).getByRole('button', { name: /Aprovar:/ }).count() === 0, 'aba perdedora manteve ação obsoleta após o conflito');
    result.loser_resynced_without_reload = true;
    const winnerShot = path.join(outDir, 'decision-two-tabs-winner.webp');
    await decisionCard(winner).screenshot({ path: winnerShot, type: 'webp', quality: 82 });
    result.screenshots.winner = path.relative(root, winnerShot);
    const loserShot = path.join(outDir, 'decision-two-tabs-loser.webp');
    await decisionCard(loser).screenshot({ path: loserShot, type: 'webp', quality: 82 });
    result.screenshots.loser = path.relative(root, loserShot);

    for (const [key, page] of [['a', pageA], ['b', pageB]]) {
      await page.setViewportSize({ width: 360, height: 760 });
      await page.reload({ waitUntil: 'networkidle' });
      await page.getByRole('button', { name: 'Decisões' }).click();
      await textVisible(page, exactText);
      const card = decisionCard(page);
      await card.getByText(/applied · versão/).waitFor({ state: 'visible', timeout: 10000 });
      assert(await card.getByRole('button', { name: /Aprovar:/ }).count() === 0, `aba ${key} ainda mostrou aprovação após recarregar`);
      assert(await horizontalOverflowOk(page), `aba ${key} mobile com overflow horizontal`);
    }
    result.terminal_state_consistent_after_reload = true;
    result.mobile_no_horizontal_overflow = true;
    const mobileShot = path.join(outDir, 'decision-two-tabs-mobile.webp');
    await decisionCard(pageA).screenshot({ path: mobileShot, type: 'webp', quality: 82 });
    result.screenshots.mobile = path.relative(root, mobileShot);

    const apiResponse = await fetch(`${backend}/v1/decisions`, {
      headers: { cookie: `fio_session=${session}` },
    });
    assert(apiResponse.ok, 'não foi possível conferir decisões pela API', apiResponse.status);
    const apiBody = await apiResponse.json();
    const rows = apiBody.decisions.filter((row) => row.id === decisionId);
    assert(rows.length === 1, 'decisão duplicada ou ausente após a corrida', rows.length);
    const row = rows[0];
    assert(row.status === 'applied', 'decisão não terminou aplicada', row.status);
    assert(row.response?.action === 'approve' && row.response?.alternative_key === 'authorize_send', 'resposta aplicada divergente', row.response);
    assert(row.application_result?.kind === 'send_queued' && row.application_result?.delivery_state === 'not_dispatched', 'aplicação não virou uma intenção pendente única', row.application_result);
    result.api_single_applied_decision = true;
    result.api_delivery_state = row.application_result.delivery_state;
    result.expected_conflict_console_messages = expectedConflictConsole.length;
    result.console_clean = consoleErrors.length === 0;
    assert(result.console_clean, 'console do navegador com erros inesperados', consoleErrors);
    result.result = 'passed';
    fs.writeFileSync(resultPath, `${JSON.stringify(result, null, 2)}\n`);
    console.log('corrida F19 em duas abas validada em navegador real');
  } finally {
    vite.kill();
    await browser.close().catch(() => {});
    if (backendProxy) await new Promise((resolve) => backendProxy.close(resolve));
    if (!fs.existsSync(resultPath)) {
      fs.writeFileSync(path.join(outDir, 'decision-two-tabs-browser-error.log'), viteOutput);
    }
  }
})().catch((error) => {
  console.error(error);
  process.exit(1);
});
