#!/usr/bin/env node
const { spawn, spawnSync } = require('child_process');
const crypto = require('crypto');
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '..');
const { chromium } = require(path.join(root, 'web', 'node_modules', 'playwright-core'));
const webDir = path.join(root, 'web');
const outDir = path.join(root, 'docs', 'evidence', 'f34');
const backend = process.env.PLAN_BASE || 'http://127.0.0.1:4116';
const webBase = 'http://127.0.0.1:4300';
const session = process.env.OWNER_SESSION;
const csrf = process.env.OWNER_CSRF;
const workspace = process.env.WORKSPACE;
const user = process.env.USER_ID;
if (!session || !csrf || !workspace || !user) throw new Error('OWNER_SESSION/OWNER_CSRF/WORKSPACE/USER_ID ausentes');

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
async function authedJson(pathname, init = {}) {
  const response = await fetch(`${backend}${pathname}`, {
    ...init,
    headers: {
      'content-type': 'application/json',
      cookie: `fio_session=${session}; fio_csrf=${csrf}`,
      'x-fio-csrf': csrf,
      ...(init.headers || {}),
    },
  });
  const text = await response.text();
  let body = {};
  try { body = text ? JSON.parse(text) : {}; } catch { body = { raw: text }; }
  return { status: response.status, body };
}
async function horizontalOverflowOk(page) {
  return page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth + 1);
}
function sqlWorkspace(command) {
  const result = spawnSync('psql', [
    '-h', '127.0.0.1', '-U', 'fio_app', '-d', 'fio_plan_catalog_test',
    '-v', 'ON_ERROR_STOP=1', '-c',
    `BEGIN; SELECT set_config('app.workspace_id', '${workspace}', true), set_config('app.user_id', '${user}', true); ${command}; COMMIT;`,
  ], { env: { ...process.env, PGPASSWORD: 'fio_app' }, encoding: 'utf8' });
  if (result.status !== 0) throw new Error(`falha SQL de fixture: ${result.stderr}`);
  return result.stdout.trim();
}

(async () => {
  fs.mkdirSync(outDir, { recursive: true });
  const resultPath = path.join(outDir, 'preview-access-withdrawal-browser.json');
  fs.rmSync(resultPath, { force: true });
  fs.rmSync(path.join(outDir, 'preview-access-withdrawal-browser-error.log'), { force: true });
  const sessionId = 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaa3';
  const deliveryId = 'a9a9a9a9-a9a9-a9a9-a9a9-a9a9a9a9a9a9';
  const tokenHash = crypto.createHash('sha256').update(`browser-preview-${Date.now()}`).digest('hex');
  sqlWorkspace(`INSERT INTO preview_sessions (workspace_id,id,delivery_id,token_hash,expires_at_unix) VALUES ('${workspace}','${sessionId}','${deliveryId}',decode('${tokenHash}','hex'),4102444800)`);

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
    schema: 'f34-preview-access-withdrawal-browser-v1',
    browser: 'chromium-real',
    account: {},
    screenshots: {},
    console_errors: consoleErrors,
  };
  try {
    await waitHttp(`${backend}/health/ready`);
    await waitHttp(webBase);
    const before = await authedJson('/v1/account/plan');
    assert(before.status === 200, 'conta indisponível', before);
    assert(before.body.preview_access?.unrevoked_sessions === 1, 'fixture de prévia não virou a única sessão sem revogação', before.body.preview_access);

    const context = await browser.newContext({ viewport: { width: 1280, height: 820 }, locale: 'pt-BR' });
    await context.addCookies([
      { name: 'fio_session', value: session, url: webBase },
      { name: 'fio_csrf', value: csrf, url: webBase },
    ]);
    const page = await context.newPage();
    page.on('console', (message) => { if (message.type() === 'error') consoleErrors.push(`${message.text()} @${message.location()?.url || 'sem-url'}`); });
    page.on('pageerror', (error) => consoleErrors.push(error.message));
    await page.goto(webBase, { waitUntil: 'networkidle' });
    await page.locator('summary').filter({ hasText: 'Conta' }).first().click();
    await textVisible(page, /1 sessão\(ões\) de prévia sem revogação/);
    result.account.pending_copy_visible = true;

    await page.getByRole('button', { name: 'Retirar acesso às prévias' }).click();
    const confirm = page.locator('#confirmar-retirada-previas');
    assert(await confirm.evaluate((element) => document.activeElement === element), 'confirmação de retirada sem foco inicial');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
    await textVisible(page, /1 sessão\(ões\) de prévia sem revogação/);
    const afterCancel = await authedJson('/v1/account/plan');
    assert(afterCancel.body.preview_access?.unrevoked_sessions === 1, 'manter acesso alterou sessões', afterCancel.body.preview_access);
    result.account.keyboard_cancel_preserves_access = true;

    await page.getByRole('button', { name: 'Retirar acesso às prévias' }).click();
    assert(await confirm.evaluate((element) => document.activeElement === element), 'confirmação de retirada sem foco na segunda abertura');
    await page.keyboard.press('Enter');
    await textVisible(page, /Acesso às prévias retirado em/);
    result.account.keyboard_withdrawal_confirmed = true;
    const after = await authedJson('/v1/account/plan');
    assert(after.body.preview_access?.unrevoked_sessions === 0, 'sessão de prévia continuou sem revogação', after.body.preview_access);
    assert(after.body.preview_access?.latest_withdrawal?.revoked_now === 1, 'auditoria não registrou uma revogação', after.body.preview_access);
    result.account.api_counts_after = [after.body.preview_access.unrevoked_sessions, after.body.preview_access.revoked_sessions];
    const desktopShot = path.join(outDir, 'preview-access-withdrawal-account-desktop.png');
    await page.screenshot({ path: desktopShot, fullPage: true });
    result.screenshots.account_desktop = path.relative(root, desktopShot);

    await page.setViewportSize({ width: 360, height: 760 });
    await page.reload({ waitUntil: 'networkidle' });
    await page.locator('summary').filter({ hasText: 'Conta' }).first().click();
    await textVisible(page, /Acesso às prévias retirado em/);
    result.account.persisted_after_reload_mobile = true;
    result.account.mobile_no_horizontal_overflow = await horizontalOverflowOk(page);
    const mobileShot = path.join(outDir, 'preview-access-withdrawal-account-mobile.png');
    await page.screenshot({ path: mobileShot, fullPage: true });
    result.screenshots.account_mobile = path.relative(root, mobileShot);
    assert(result.account.mobile_no_horizontal_overflow, 'conta mobile com overflow horizontal');

    result.console_clean = consoleErrors.length === 0;
    assert(result.console_clean, 'console do navegador com erros', consoleErrors);
    result.result = 'passed';
    fs.writeFileSync(resultPath, `${JSON.stringify(result, null, 2)}\n`);
    console.log('retirada de acesso a prévias validada em navegador real');
  } finally {
    vite.kill();
    await browser.close().catch(() => {});
    if (!fs.existsSync(resultPath)) {
      fs.writeFileSync(path.join(outDir, 'preview-access-withdrawal-browser-error.log'), viteOutput);
    }
  }
})().catch((error) => {
  console.error(error);
  process.exit(1);
});
