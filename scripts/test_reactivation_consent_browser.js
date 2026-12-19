#!/usr/bin/env node
const { spawn } = require('child_process');
const crypto = require('crypto');
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '..');
const { chromium } = require(path.join(root, 'web', 'node_modules', 'playwright-core'));
const webDir = path.join(root, 'web');
const outDir = path.join(root, 'docs', 'evidence', 'f34');
const backend = process.env.PLAN_BASE || 'http://127.0.0.1:4116';
const webBase = 'http://127.0.0.1:4300';
const session = process.env.PORTAL_SESSION || process.env.RACE_A_SESSION;
const csrf = process.env.PORTAL_CSRF || process.env.RACE_A_CSRF;
if (!session || !csrf) throw new Error('PORTAL_SESSION/PORTAL_CSRF ausentes');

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

async function openPlanComparison(page) {
  const details = page.locator('details.comparar-planos');
  if (!(await details.evaluate((element) => element.open))) {
    await page.locator('summary').filter({ hasText: 'Comparar hipóteses de plano' }).click();
  }
}

(async () => {
  fs.mkdirSync(outDir, { recursive: true });
  const resultPath = path.join(outDir, 'reactivation-consent-browser.json');
  fs.rmSync(resultPath, { force: true });
  fs.rmSync(path.join(outDir, 'reactivation-consent-browser-error.log'), { force: true });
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
    schema: 'f34-reactivation-consent-browser-v1',
    browser: 'chromium-real',
    account: {},
    screenshots: {},
    console_errors: consoleErrors,
  };
  try {
    await waitHttp(`${backend}/health/ready`);
    await waitHttp(webBase);

    const before = await authedJson('/v1/account/plan');
    assert(before.status === 200 && before.body.billing_subscription?.provider_subscription_id && before.body.current?.period_start, 'assinatura de browser indisponível', before);
    const providerSubscriptionId = before.body.billing_subscription.provider_subscription_id;
    const closurePayload = {
      schema: 'fio-test-subscription-closed-v2',
      event_id: `evt-browser-reactivation-${Date.now()}`,
      event_type: 'subscription.closed',
      environment: 'test',
      provider_subscription_id: providerSubscriptionId,
      currency: 'USD',
      effective_date: before.body.current.period_start,
      reason: 'encerramento_imediato_browser',
    };
    const rawClosure = JSON.stringify(closurePayload);
    const signature = crypto.createHmac('sha256', 'test-billing-webhook-secret').update(rawClosure).digest('hex');
    const closure = await fetch(`${backend}/v1/billing/test-provider/events`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-fio-test-signature': `sha256=${signature}` },
      body: rawClosure,
    });
    const closureText = await closure.text();
    assert(closure.status === 200, 'encerramento de browser não confirmado', { status: closure.status, body: closureText });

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
    await textVisible(page, /Assinatura encerrada pelo provedor de teste/);
    await textVisible(page, 'Revalidar consentimento para reativar');
    await textVisible(page, /Cancelamento não é pedido de exclusão/);
    await textVisible(page, /Bytes de evidências/);
    result.account.closed_copy_visible = true;
    result.account.retention_policy_visible = true;

    await openPlanComparison(page);
    assert(await page.getByRole('button', { name: 'Criar checkout de teste' }).count() === 0, 'checkout visível antes do consentimento');
    result.account.checkout_blocked_before_consent = true;

    await page.getByRole('button', { name: 'Revalidar consentimento para reativar' }).click();
    const checkbox = page.locator('#consentimento-reativacao');
    assert(await checkbox.evaluate((element) => document.activeElement === element), 'checkbox de consentimento sem foco inicial');
    const confirmButton = page.getByRole('button', { name: 'Confirmar consentimento' });
    assert(await confirmButton.isDisabled(), 'confirmação de consentimento habilitada antes do checkbox');
    await page.keyboard.press('Space');
    assert(!(await confirmButton.isDisabled()), 'confirmação de consentimento não habilitou após checkbox');
    await confirmButton.click();
    await textVisible(page, /Consentimento registrado até/);
    result.account.consent_keyboard_confirmed = true;
    const consentShot = path.join(outDir, 'reactivation-consent-account-consent-desktop.png');
    await page.screenshot({ path: consentShot, fullPage: true });
    result.screenshots.account_consent_desktop = path.relative(root, consentShot);

    const beforeReactivationCheckout = await authedJson('/v1/account/plan');
    const priorCheckoutId = beforeReactivationCheckout.body.latest_checkout?.id || '';
    await openPlanComparison(page);
    await page.getByRole('button', { name: 'Criar checkout de teste' }).first().click();
    await textVisible(page, /Checkout de teste/);
    await textVisible(page, /aguardando retorno/);
    let checkoutState = null;
    for (let attempt = 0; attempt < 20; attempt += 1) {
      const accountNow = await authedJson('/v1/account/plan');
      if (accountNow.body.latest_checkout?.id && accountNow.body.latest_checkout.id !== priorCheckoutId && ['created', 'returned'].includes(accountNow.body.latest_checkout.status)) {
        checkoutState = accountNow.body.latest_checkout;
        break;
      }
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
    assert(checkoutState, 'novo checkout não apareceu após consentimento');
    result.account.checkout_created_after_consent = true;
    result.account.new_checkout_distinct = true;
    const checkoutShot = path.join(outDir, 'reactivation-consent-account-checkout-desktop.png');
    await page.screenshot({ path: checkoutShot, fullPage: true });
    result.screenshots.account_checkout_desktop = path.relative(root, checkoutShot);

    await page.setViewportSize({ width: 360, height: 760 });
    await page.reload({ waitUntil: 'networkidle' });
    await page.locator('summary').filter({ hasText: 'Conta' }).first().click();
    await textVisible(page, /Checkout de teste/);
    result.account.mobile_no_horizontal_overflow = await horizontalOverflowOk(page);
    const mobileShot = path.join(outDir, 'reactivation-consent-account-mobile.png');
    await page.screenshot({ path: mobileShot, fullPage: true });
    result.screenshots.account_mobile = path.relative(root, mobileShot);
    assert(result.account.mobile_no_horizontal_overflow, 'conta mobile com overflow horizontal');

    result.console_clean = consoleErrors.length === 0;
    assert(result.console_clean, 'console do navegador com erros', consoleErrors);
    result.result = 'passed';
    fs.writeFileSync(resultPath, `${JSON.stringify(result, null, 2)}\n`);
    console.log('consentimento de reativação validado em navegador real');
  } finally {
    vite.kill();
    await browser.close().catch(() => {});
    if (!fs.existsSync(resultPath)) {
      fs.writeFileSync(path.join(outDir, 'reactivation-consent-browser-error.log'), viteOutput);
    }
  }
})().catch((error) => {
  console.error(error);
  process.exit(1);
});
