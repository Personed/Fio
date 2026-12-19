#!/usr/bin/env node
const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '..');
const { chromium } = require(path.join(root, 'web', 'node_modules', 'playwright-core'));
const webDir = path.join(root, 'web');
const outDir = path.join(root, 'docs', 'evidence', 'f34');
const env = JSON.parse(fs.readFileSync('/tmp/fio-v16-browser-env.json', 'utf8'));
const backend = process.env.V16_BASE || 'http://127.0.0.1:4129';
const webBase = 'http://127.0.0.1:4300';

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
function localDate(iso) {
  return new Intl.DateTimeFormat('pt-BR', { timeZone: 'UTC', dateStyle: 'short' }).format(new Date(`${iso}T00:00:00Z`));
}
async function horizontalOverflowOk(page) {
  return page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth + 1);
}

(async () => {
  fs.mkdirSync(outDir, { recursive: true });
  const resultPath = path.join(outDir, 'v16-commercial-journey-browser.json');
  fs.rmSync(resultPath, { force: true });
  fs.rmSync(path.join(outDir, 'v16-commercial-journey-browser-error.log'), { force: true });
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
    schema: 'f34-v16-commercial-journey-browser-v1',
    browser: 'chromium-real',
    account: {},
    portal: {},
    screenshots: {},
    console_errors: consoleErrors,
  };
  try {
    await waitHttp(`${backend}/health/ready`);
    await waitHttp(webBase);
    const cancelDate = localDate(env.cancel_effective_date);
    const soloStart = localDate(env.solo_start);
    const initialStart = localDate(env.initial_start);
    const initialEnd = localDate(env.initial_end);
    const soloEnd = localDate(env.solo_end);

    const context = await browser.newContext({ viewport: { width: 1280, height: 820 }, locale: 'pt-BR' });
    await context.addCookies([
      { name: 'fio_session', value: env.session, url: webBase },
      { name: 'fio_csrf', value: env.csrf, url: webBase },
    ]);
    const page = await context.newPage();
    page.on('console', (message) => { if (message.type() === 'error') consoleErrors.push(`${message.text()} @${message.location()?.url || 'sem-url'}`); });
    page.on('pageerror', (error) => consoleErrors.push(error.message));
    await page.goto(webBase, { waitUntil: 'networkidle' });
    await page.locator('summary').filter({ hasText: 'Conta' }).first().click();
    await textVisible(page, 'Assinatura de teste: cancelada.');
    await textVisible(page, `Renovação cancelada em modo teste; o período pago terminou em ${cancelDate}.`);
    await textVisible(page, 'Reativação por nova autorização.');
    result.account.cancelled_state_visible = true;
    result.account.effective_date_visible = true;
    result.account.reactivation_consent_required_visible = true;
    result.account.expired_reversal_hidden = (await page.getByRole('button', { name: 'Reverter cancelamento de teste' }).count()) === 0;
    assert(result.account.expired_reversal_hidden, 'reversão expirada ainda aparece na Conta');
    await page.locator('summary').filter({ hasText: 'Ajustes de cobrança de teste' }).first().click();
    await textVisible(page, new RegExp(`Estorno de .* no período iniciado em ${soloStart.replace('/', '\\/')}; não gera crédito retroativo de uso`));
    result.account.refund_without_retroactive_credit_visible = true;
    await textVisible(page, 'Cancelamento não é pedido de exclusão.');
    result.account.cancellation_not_deletion_visible = true;
    const accountShot = path.join(outDir, 'v16-commercial-journey-account-desktop.png');
    await page.screenshot({ path: accountShot, fullPage: true });
    result.screenshots.account_desktop = path.relative(root, accountShot);
    await page.getByRole('button', { name: 'Projetos' }).click();
    await textVisible(page, 'octo-org/v16-quatro');
    await textVisible(page, 'excedente; novos objetivos bloqueados');
    result.account.excess_project_preserved_visible = true;
    const projectsShot = path.join(outDir, 'v16-commercial-journey-projects-desktop.png');
    await page.screenshot({ path: projectsShot, fullPage: true });
    result.screenshots.projects_desktop = path.relative(root, projectsShot);

    await page.setViewportSize({ width: 360, height: 760 });
    await page.reload({ waitUntil: 'networkidle' });
    await page.locator('summary').filter({ hasText: 'Conta' }).first().click();
    await textVisible(page, 'Assinatura de teste: cancelada.');
    result.account.mobile_no_horizontal_overflow = await horizontalOverflowOk(page);
    assert(result.account.mobile_no_horizontal_overflow, 'Conta V16 mobile com overflow horizontal');
    const accountMobileShot = path.join(outDir, 'v16-commercial-journey-account-mobile.png');
    await page.screenshot({ path: accountMobileShot, fullPage: true });
    result.screenshots.account_mobile = path.relative(root, accountMobileShot);

    const portalPage = await context.newPage();
    portalPage.on('console', (message) => { if (message.type() === 'error') consoleErrors.push(`${message.text()} @${message.location()?.url || 'sem-url'}`); });
    portalPage.on('pageerror', (error) => consoleErrors.push(error.message));
    await portalPage.setViewportSize({ width: 1280, height: 820 });
    await portalPage.goto(`${webBase}/?portal_token=${encodeURIComponent(env.portal_token)}`, { waitUntil: 'networkidle' });
    await textVisible(portalPage, 'Portal de cobrança de teste');
    await textVisible(portalPage, /solo · cancelada · .* \/ mês/);
    await textVisible(portalPage, `Renovação cancelada; o período confirmado terminou em ${cancelDate}.`);
    result.portal.cancelled_state_visible = true;
    result.portal.effective_date_matches_account = true;
    result.portal.expired_reversal_hidden = (await portalPage.getByRole('button', { name: 'Reverter cancelamento de teste' }).count()) === 0;
    assert(result.portal.expired_reversal_hidden, 'reversão expirada ainda aparece no portal');
    await portalPage.locator('summary').filter({ hasText: 'Ajustes de cobrança de teste' }).first().click();
    await textVisible(portalPage, new RegExp(`Estorno de .* no período iniciado em ${soloStart.replace('/', '\\/')}; não gera crédito retroativo de uso`));
    result.portal.refund_without_retroactive_credit_visible = true;
    await textVisible(portalPage, `${initialStart}–${initialEnd}: vencida`);
    await textVisible(portalPage, `${soloStart}–${soloEnd}: vencida`);
    result.portal.period_dates_visible = true;
    const portalShot = path.join(outDir, 'v16-commercial-journey-portal-desktop.png');
    await portalPage.screenshot({ path: portalShot, fullPage: true });
    result.screenshots.portal_desktop = path.relative(root, portalShot);
    await portalPage.setViewportSize({ width: 360, height: 760 });
    await portalPage.reload({ waitUntil: 'networkidle' });
    await textVisible(portalPage, 'Portal de cobrança de teste');
    result.portal.mobile_no_horizontal_overflow = await horizontalOverflowOk(portalPage);
    assert(result.portal.mobile_no_horizontal_overflow, 'portal V16 mobile com overflow horizontal');
    const portalMobileShot = path.join(outDir, 'v16-commercial-journey-portal-mobile.png');
    await portalPage.screenshot({ path: portalMobileShot, fullPage: true });
    result.screenshots.portal_mobile = path.relative(root, portalMobileShot);

    result.console_clean = consoleErrors.length === 0;
    assert(result.console_clean, 'console do navegador com erros', consoleErrors);
    result.result = 'passed';
    fs.writeFileSync(resultPath, `${JSON.stringify(result, null, 2)}\n`);
    console.log('jornada V16 validada em navegador real');
  } finally {
    vite.kill();
    await browser.close().catch(() => {});
    if (!fs.existsSync(resultPath)) {
      fs.writeFileSync(path.join(outDir, 'v16-commercial-journey-browser-error.log'), viteOutput);
    }
  }
})().catch((error) => {
  console.error(error);
  process.exit(1);
});
