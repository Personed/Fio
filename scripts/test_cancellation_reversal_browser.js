#!/usr/bin/env node
const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '..');
const { chromium } = require(path.join(root, 'web', 'node_modules', 'playwright-core'));
const webDir = path.join(root, 'web');
const outDir = path.join(root, 'docs', 'evidence', 'f34');
const backend = process.env.PLAN_BASE || 'http://127.0.0.1:4116';
const webBase = 'http://127.0.0.1:4300';
const session = process.env.RACE_A_SESSION;
const csrf = process.env.RACE_A_CSRF;
if (!session || !csrf) throw new Error('RACE_A_SESSION/RACE_A_CSRF ausentes');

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
async function confirmFlow(page, openName, confirmSelector, confirmName) {
  await page.getByRole('button', { name: openName }).click();
  assert(await page.locator(confirmSelector).evaluate((element) => document.activeElement === element), `${confirmSelector} sem foco inicial`);
  await page.locator(confirmSelector).click();
}
async function horizontalOverflowOk(page, width) {
  return page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth + 1, width);
}

(async () => {
  fs.mkdirSync(outDir, { recursive: true });
  const resultPath = path.join(outDir, 'cancellation-reversal-browser.json');
  fs.rmSync(resultPath, { force: true });
  fs.rmSync(path.join(outDir, 'cancellation-reversal-browser-error.log'), { force: true });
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
    schema: 'f34-cancellation-reversal-browser-v1',
    browser: 'chromium-real',
    account: {},
    portal: {},
    screenshots: {},
    console_errors: consoleErrors,
  };
  try {
    await waitHttp(`${backend}/health/ready`);
    await waitHttp(webBase);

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
    await textVisible(page, /Assinatura de teste:/);
    await textVisible(page, 'Cancelar renovação de teste');

    await confirmFlow(page, 'Cancelar renovação de teste', '#confirmar-cancelamento-assinatura', 'Confirmar cancelamento');
    await textVisible(page, /Renovação cancelada em modo teste/);
    await textVisible(page, 'Reverter cancelamento de teste');
    result.account.cancelled_copy_visible = true;
    const cancelledShot = path.join(outDir, 'cancellation-reversal-account-cancelled-desktop.png');
    await page.screenshot({ path: cancelledShot, fullPage: true });
    result.screenshots.account_cancelled_desktop = path.relative(root, cancelledShot);

    await confirmFlow(page, 'Reverter cancelamento de teste', '#confirmar-reversao-cancelamento', 'Confirmar reversão');
    await textVisible(page, /Cancelamento com data efetiva .* revertido/);
    await textVisible(page, /Assinatura de teste: ativa/);
    await textVisible(page, 'Cancelar renovação de teste');
    result.account.reversal_copy_visible = true;
    result.account.cancel_available_after_reversal = true;
    await page.reload({ waitUntil: 'networkidle' });
    await page.locator('summary').filter({ hasText: 'Conta' }).first().click();
    await textVisible(page, /Cancelamento com data efetiva .* revertido/);
    result.account.audit_history_persists_after_reload = true;
    const reversedShot = path.join(outDir, 'cancellation-reversal-account-reversed-desktop.png');
    await page.screenshot({ path: reversedShot, fullPage: true });
    result.screenshots.account_reversed_desktop = path.relative(root, reversedShot);

    await page.setViewportSize({ width: 360, height: 760 });
    await page.reload({ waitUntil: 'networkidle' });
    await page.locator('summary').filter({ hasText: 'Conta' }).first().click();
    await textVisible(page, /Cancelamento com data efetiva .* revertido/);
    result.account.mobile_no_horizontal_overflow = await horizontalOverflowOk(page, 360);
    const mobileShot = path.join(outDir, 'cancellation-reversal-account-mobile.png');
    await page.screenshot({ path: mobileShot, fullPage: true });
    result.screenshots.account_mobile = path.relative(root, mobileShot);
    assert(result.account.mobile_no_horizontal_overflow, 'conta mobile com overflow horizontal');

    const portalResponse = await fetch(`${backend}/v1/account/billing-portal-session`, {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        cookie: `fio_session=${session}; fio_csrf=${csrf}`,
        'x-fio-csrf': csrf,
      },
      body: '{}',
    });
    assert(portalResponse.status === 201, 'portal de reversão não criado', portalResponse.status);
    const portalBody = await portalResponse.json();
    const portalUrl = new URL(portalBody.portal_path, webBase).toString();
    const portalPage = await context.newPage();
    portalPage.on('console', (message) => { if (message.type() === 'error') consoleErrors.push(`${message.text()} @${message.location()?.url || 'sem-url'}`); });
    portalPage.on('pageerror', (error) => consoleErrors.push(error.message));
    await portalPage.setViewportSize({ width: 1280, height: 820 });
    await portalPage.goto(portalUrl, { waitUntil: 'networkidle' });
    await textVisible(portalPage, /Assinatura de teste/);
    await textVisible(portalPage, /revertido em .*confirmação de teste/);
    result.portal.account_reversal_history_visible = true;

    await confirmFlow(portalPage, 'Cancelar renovação de teste', '#portal-confirmar-cancelamento', 'Confirmar cancelamento');
    await textVisible(portalPage, /Renovação cancelada; o acesso confirmado continua/);
    await textVisible(portalPage, 'Reverter cancelamento de teste');
    result.portal.cancelled_copy_visible = true;
    const portalCancelledShot = path.join(outDir, 'cancellation-reversal-portal-cancelled-desktop.png');
    await portalPage.screenshot({ path: portalCancelledShot, fullPage: true });
    result.screenshots.portal_cancelled_desktop = path.relative(root, portalCancelledShot);

    await confirmFlow(portalPage, 'Reverter cancelamento de teste', '#portal-confirmar-reversao', 'Confirmar reversão');
    await textVisible(portalPage, /ativa/);
    await textVisible(portalPage, 'Cancelar renovação de teste');
    result.portal.reversal_copy_visible = true;
    result.portal.cancel_available_after_reversal = true;
    await portalPage.setViewportSize({ width: 360, height: 760 });
    await portalPage.reload({ waitUntil: 'networkidle' });
    await textVisible(portalPage, /revertido em .*confirmação de teste/);
    result.portal.mobile_no_horizontal_overflow = await horizontalOverflowOk(portalPage, 360);
    const portalMobileShot = path.join(outDir, 'cancellation-reversal-portal-mobile.png');
    await portalPage.screenshot({ path: portalMobileShot, fullPage: true });
    result.screenshots.portal_mobile = path.relative(root, portalMobileShot);
    assert(result.portal.mobile_no_horizontal_overflow, 'portal mobile com overflow horizontal');

    result.console_clean = consoleErrors.length === 0;
    assert(result.console_clean, 'console do navegador com erros', consoleErrors);
    result.result = 'passed';
    fs.writeFileSync(resultPath, `${JSON.stringify(result, null, 2)}\n`);
    console.log('reversão de cancelamento validada em navegador real');
  } finally {
    vite.kill();
    await browser.close().catch(() => {});
    if (!fs.existsSync(resultPath)) {
      fs.writeFileSync(path.join(outDir, 'cancellation-reversal-browser-error.log'), viteOutput);
    }
  }
})().catch((error) => {
  console.error(error);
  process.exit(1);
});
