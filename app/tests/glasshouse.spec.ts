import { mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import type { ElectronApplication, Page } from '@playwright/test';
import { expect, openApp, recordDownloads, recordNavigations, test as base } from './fixtures';
import { closedPort, cookieNames, inPage, paths, siteFixture } from './glasshouse-site';
import { screenshotBothThemes, screenshotWindowBothThemes } from './screenshots';
import type { Site } from './glasshouse-site';

/** An app that a test opened: `close` ends it early (a restart); the fixture ends any that is still open. */
interface Launched {
  readonly app: ElectronApplication;
  readonly page: Page;
  readonly close: () => Promise<void>;
}

type Launch = (options?: { trust?: boolean; start?: string }) => Promise<Launched>;

const test = base.extend<{ site: Site; launch: Launch }>({
  site: siteFixture,
  // Opens the app the way a test does: the site's certificate accepted when `trust` (the default),
  // the start address from `start`. An empty variable means "no start address", so no test reaches
  // the built-in one on the internet, whatever the environment of the run says.
  launch: async ({ session, site }, use) => {
    const opened: ElectronApplication[] = [];
    try {
      await use(async ({ trust = true, start } = {}) => {
        const env = { ...session.env, CONSTRUCT_GLASSHOUSE_URL: start ?? '' };
        const appArgs = trust ? [...session.appArgs, site.trustFlag] : session.appArgs;
        const { app, page } = await openApp({ ...session, env, appArgs });
        opened.push(app);
        return { app, page, close: () => app.close() };
      });
    } finally {
      for (const app of opened) {
        await app.close().catch(() => undefined);
      }
    }
  },
});

const openGlasshouse = (page: Page) =>
  page.getByRole('button', { name: 'Glasshouse', exact: true }).click();
const addressBar = (page: Page) => page.getByLabel('Address');

async function go(page: Page, address: string): Promise<void> {
  await addressBar(page).fill(address);
  await addressBar(page).press('Enter');
}

test('every request of the page, and of what it opens, names Construct and keeps Chrome', async ({
  launch,
  site,
}) => {
  const { app, page } = await launch({ start: `${site.url}/` });
  const version = await app.evaluate(({ app }) => app.getVersion());
  await openGlasshouse(page);
  await expect
    .poll(() => paths(site))
    .toEqual(
      expect.arrayContaining([
        '/',
        '/from-script',
        '/frame',
        '/from-frame',
        '/worker.js',
        '/from-worker',
      ]),
    );
  expect(site.hits.length).toBeGreaterThanOrEqual(6);
  for (const hit of site.hits) {
    expect(hit.userAgent, hit.path).toContain(`Construct/${version}`);
    expect(hit.userAgent, hit.path).toMatch(/Chrome\/\d+/);
    expect(hit.userAgent, hit.path).not.toContain('Electron/');
    expect(hit.userAgent, hit.path).not.toContain('ConstructBrowser/');
  }
  // The page's own scripts and its worker read the same name.
  const seen = await inPage(
    app,
    site.url,
    `new Promise((resolve) => {
    const wait = () => (window.workerAgent ? resolve([navigator.userAgent, window.workerAgent]) : setTimeout(wait, 50));
    wait();
  })`,
  );
  for (const agent of seen as string[]) {
    expect(agent).toContain(`Construct/${version}`);
    expect(agent).not.toContain('Electron/');
  }
  // The client hints carry no `Construct` brand: the page's list has brands, and so has the
  // `Sec-CH-UA` header that Chromium sent, and neither names Construct.
  const brands = (await inPage(
    app,
    site.url,
    'JSON.stringify(navigator.userAgentData.brands.map((brand) => brand.brand))',
  )) as string;
  expect(JSON.parse(brands) as string[]).toContain('Chromium');
  expect(brands).not.toContain('Construct');
  const sent = site.hits.flatMap((hit) => (hit.brands === undefined ? [] : [hit.brands]));
  expect(sent.length).toBeGreaterThan(0);
  for (const header of sent) {
    expect(header).toContain('Chromium');
    expect(header).not.toContain('Construct');
  }
});

test('an address typed with or without a scheme opens, and the bar follows redirects, back, forward and reload', async ({
  launch,
  site,
}) => {
  const { page } = await launch();
  await openGlasshouse(page);
  await go(page, `${site.url}/`);
  await expect.poll(() => paths(site)).toContain('/');
  // No scheme: `127.0.0.1:<port>/third` becomes https.
  await go(page, `${site.url.replace('https://', '')}/third`);
  await expect.poll(() => paths(site)).toContain('/third');
  await expect(addressBar(page)).toHaveValue(`${site.url}/third`);

  await go(page, `${site.url}/redirect`);
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);

  await page.getByRole('button', { name: 'Back' }).click();
  await expect(addressBar(page)).toHaveValue(`${site.url}/third`);
  await page.getByRole('button', { name: 'Forward' }).click();
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);

  const before = paths(site).filter((p) => p === '/second').length;
  await page.getByRole('button', { name: 'Reload' }).click();
  await expect.poll(() => paths(site).filter((p) => p === '/second').length).toBe(before + 1);
});

const tabs = (page: Page) => page.locator('#glasshouse-tabs > li');
const tab = (page: Page, name: string) =>
  page.locator('#glasshouse-tabs').getByRole('button', { name, exact: true });
/** The addresses of the pages the window shows, in the window's own order. */
const shownPages = (app: ElectronApplication) =>
  app.evaluate(({ BrowserWindow }) =>
    (BrowserWindow.getAllWindows()[0]?.contentView.children ?? [])
      .filter((view) => 'webContents' in view && view.getVisible())
      .map((view) => (view as Electron.WebContentsView).webContents.getURL()),
  );

test('a link with target=_blank opens in a new tab, and the first tab keeps its place', async ({
  launch,
  site,
}) => {
  const { app, page } = await launch({ start: `${site.url}/counter` });
  await openGlasshouse(page);
  await expect(addressBar(page)).toHaveValue(`${site.url}/counter`);
  // One tab needs no row of tabs.
  await expect(tabs(page)).toHaveCount(0);
  for (let i = 0; i < 3; i++) {
    await inPage(app, `${site.url}/counter`, "document.getElementById('plus').click()");
  }

  await inPage(app, `${site.url}/counter`, "document.getElementById('product').click()");
  await expect(addressBar(page)).toHaveValue(`${site.url}/third`);
  await expect(tabs(page)).toHaveCount(2);
  await expect.poll(() => shownPages(app)).toEqual([`${site.url}/third`]);
  await expect(tab(page, 'Test site').last()).toHaveAttribute('aria-current', 'true');
  expect(await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().length)).toBe(1);
  await screenshotWindowBothThemes(app, page, 'glasshouse-tabs');

  // Back on the first tab: the same page, with its count, at the address it had.
  await tab(page, 'Test site').first().click();
  await expect(addressBar(page)).toHaveValue(`${site.url}/counter`);
  await expect.poll(() => shownPages(app)).toEqual([`${site.url}/counter`]);
  expect(await inPage(app, `${site.url}/counter`, "document.getElementById('n').textContent")).toBe(
    '3',
  );
  expect(paths(site).filter((p) => p === '/counter')).toHaveLength(1);

  // Closing the new tab leaves the first one, and the row goes.
  await page.getByRole('button', { name: 'Close Test site' }).last().click();
  await expect(tabs(page)).toHaveCount(0);
  await expect(addressBar(page)).toHaveValue(`${site.url}/counter`);
  expect(
    await app.evaluate(
      ({ webContents }, third) => webContents.getAllWebContents().some((c) => c.getURL() === third),
      `${site.url}/third`,
    ),
  ).toBe(false);
});

test('window.open opens a new tab, and a tab whose page closes itself goes', async ({
  launch,
  site,
}) => {
  const { app, page } = await launch({ start: `${site.url}/` });
  await openGlasshouse(page);
  await expect(addressBar(page)).toHaveValue(`${site.url}/`);
  await inPage(app, `${site.url}/`, "document.getElementById('open').click()");
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);
  await expect(tabs(page)).toHaveCount(2);

  await inPage(app, `${site.url}/second`, 'window.close(); 1');
  await expect(tabs(page)).toHaveCount(0);
  await expect(addressBar(page)).toHaveValue(`${site.url}/`);
  await expect(page.locator('#glasshouse-problem')).toBeHidden();
  await expect.poll(() => shownPages(app)).toEqual([`${site.url}/`]);
});

test('a new tab keeps restricted mode: a download there is refused', async ({ launch, site }) => {
  const { app, page } = await launch({ start: `${site.url}/` });
  const dir = mkdtempSync(path.join(tmpdir(), 'cb-save-'));
  await openGlasshouse(page);
  await inPage(app, `${site.url}/`, "document.getElementById('blank').click()");
  await expect(tabs(page)).toHaveCount(2);
  const downloads = await recordDownloads(app, 'persist:glasshouse', dir);
  await go(page, `${site.url}/download`);
  await expect(page.locator('#glasshouse-blocked')).toHaveText(
    'Download is blocked in restricted mode.',
  );
  expect(await downloads()).toEqual([true]);
  expect(readdirSync(dir)).toEqual([]);
  rmSync(dir, { recursive: true, force: true });
});

test('the page keeps its counter and a slow request while another page is open', async ({
  launch,
  site,
}) => {
  const { app, page } = await launch({ start: `${site.url}/counter` });
  await openGlasshouse(page);
  await expect.poll(() => paths(site)).toContain('/counter');
  await expect(addressBar(page)).toHaveValue(`${site.url}/counter`);
  for (let i = 0; i < 3; i++) {
    await inPage(app, site.url, "document.getElementById('plus').click()");
  }
  await inPage(
    app,
    site.url,
    "window.slow = 'waiting'; fetch('/slow').then((r) => r.text()).then((t) => { window.slow = t; }); 1",
  );
  await expect.poll(() => paths(site)).toContain('/slow');

  await page.getByRole('button', { name: 'Chat', exact: true }).click();
  await expect(page.locator('#chat-input')).toBeVisible();
  const visible = () =>
    app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0]?.contentView.children.some((view) => view.getVisible()),
    );
  expect(await visible()).toBe(false);
  site.releaseSlow();
  await page.waitForTimeout(500);

  await openGlasshouse(page);
  await expect.poll(visible).toBe(true);
  expect(await inPage(app, site.url, "document.getElementById('n').textContent")).toBe('3');
  await expect.poll(() => inPage(app, site.url, 'window.slow')).toBe('slow answer');
  // It is the same page, not a new load of it.
  expect(paths(site).filter((p) => p === '/counter')).toHaveLength(1);
});

test('a cookie lives on after a restart, for the page only', async ({ launch, site }) => {
  const first = await launch({ start: `${site.url}/cookie` });
  await openGlasshouse(first.page);
  await expect.poll(() => paths(site)).toContain('/cookie');
  const cookies = (name: string) => cookieNames(first.app, name);
  await expect.poll(() => cookies('persist:glasshouse')).toEqual(['remembered']);
  expect(await cookies('')).toEqual([]);
  await first.app.evaluate(({ session }) =>
    session.fromPartition('persist:glasshouse').cookies.flushStore(),
  );

  await first.close();

  const second = await launch({ start: `${site.url}/echo` });
  await openGlasshouse(second.page);
  await expect.poll(() => paths(site)).toContain('/echo');
  expect(site.hits.find((hit) => hit.path === '/echo')?.cookie).toBe('remembered=yes');
});

test('the page finds nothing of the app, and permissions are refused without a prompt', async ({
  launch,
  site,
}) => {
  const { app, page } = await launch({ start: `${site.url}/` });
  await openGlasshouse(page);
  await expect.poll(() => paths(site)).toContain('/');
  await expect(addressBar(page)).toHaveValue(`${site.url}/`);
  expect(
    await inPage(
      app,
      site.url,
      '[typeof window.constructAgent, typeof require, typeof process, typeof module].join()',
    ),
  ).toBe('undefined,undefined,undefined,undefined');
  expect(await inPage(app, site.url, 'Notification.requestPermission()')).toBe('denied');
  expect(
    await inPage(
      app,
      site.url,
      `new Promise((resolve) =>
      navigator.geolocation.getCurrentPosition(() => resolve('granted'), (error) => resolve('denied ' + error.code)))`,
    ),
  ).toBe('denied 1');
  // The page is told "denied" for each of them: it has no prompt to wait for.
  expect(
    await inPage(
      app,
      site.url,
      `Promise.all(['camera', 'microphone', 'geolocation', 'notifications'].map(
        (name) => navigator.permissions.query({ name }).then((status) => status.state)))`,
    ),
  ).toEqual(['denied', 'denied', 'denied', 'denied']);
});

test('a certificate that is not trusted is refused and shown with Reload', async ({
  launch,
  site,
}) => {
  const { app, page } = await launch({ trust: false });
  await openGlasshouse(page);
  await go(page, `${site.url}/`);
  await expect(page.locator('#glasshouse-problem')).toContainText('certificate is not trusted');
  await expect(
    page.locator('#glasshouse-problem').getByRole('button', { name: 'Reload' }),
  ).toBeVisible();
  // Count the loads that fail from here on: Reload is shown to ask again by a second failure.
  await app.evaluate(({ webContents }) => {
    const failures: number[] = [];
    Object.assign(globalThis, { failures });
    webContents
      .getAllWebContents()
      .find((c) => !c.getURL().startsWith('file:'))
      ?.on('did-fail-load', (_event, code, _text, _url, isMainFrame) => {
        if (isMainFrame) {
          failures.push(code);
        }
      });
  });
  await page.locator('#glasshouse-problem').getByRole('button', { name: 'Reload' }).click();
  await expect
    .poll(() => app.evaluate(() => Reflect.get(globalThis, 'failures') as number[]))
    .toEqual([-202]);
  await expect(page.locator('#glasshouse-problem')).toContainText('certificate is not trusted');
  // The handshake failed each time: the site never saw a request.
  expect(site.hits).toEqual([]);
});

test('an address that cannot be reached says why, and Reload tries it again', async ({
  launch,
  site,
}) => {
  const { page } = await launch();
  const problem = page.locator('#glasshouse-problem');
  await openGlasshouse(page);

  // Nothing listens on this port: the connection is refused.
  const closed = await closedPort();
  await go(page, `https://127.0.0.1:${closed}/`);
  await expect(problem).toContainText('the site refused the connection');
  // A name that does not exist.
  await go(page, 'https://no-such-site.invalid/');
  await expect(problem).toContainText(/no site was found|no network connection/);

  // The first request of this address is cut off; Reload asks again, and the second is answered.
  await go(page, `${site.url}/flaky`);
  await expect(problem).toBeVisible();
  expect(paths(site).filter((p) => p === '/flaky')).toHaveLength(1);
  await problem.getByRole('button', { name: 'Reload' }).click();
  await expect(problem).toBeHidden();
  expect(paths(site).filter((p) => p === '/flaky')).toHaveLength(2);
  await expect(addressBar(page)).toHaveValue(`${site.url}/flaky`);
});

test('Back and Forward after a failed load clear the error and show the page', async ({
  launch,
  site,
}) => {
  const { page } = await launch();
  const problem = page.locator('#glasshouse-problem');
  await openGlasshouse(page);
  await go(page, `${site.url}/second`);
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);
  await expect.poll(() => paths(site)).toContain('/second');

  await go(page, `https://127.0.0.1:${await closedPort()}/`);
  await expect(problem).toBeVisible();
  await page.getByRole('button', { name: 'Back' }).click();
  await expect(problem).toBeHidden();
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);

  await page.getByRole('button', { name: 'Forward' }).click();
  await expect(problem).toBeVisible();
  await page.getByRole('button', { name: 'Back' }).click();
  await expect(problem).toBeHidden();
});

test('file: and javascript: addresses are refused in the bar', async ({ launch, site }) => {
  const { page } = await launch();
  await openGlasshouse(page);
  await go(page, `${site.url}/second`);
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);
  for (const address of ['file:///etc/hosts', 'javascript:document.title="x"']) {
    await go(page, address);
    await expect(page.locator('#glasshouse-refused')).toContainText('Only http and https');
  }
});

test('a page or a redirect cannot take the page to a non-web address, and a window cannot open one', async ({
  launch,
  site,
}) => {
  const { app, page } = await launch({ start: `${site.url}/second` });
  await openGlasshouse(page);
  await expect.poll(() => inPage(app, site.url, 'document.title')).toBe('Test site');
  const urls = () =>
    app.evaluate(({ webContents }) => webContents.getAllWebContents().map((c) => c.getURL()));
  const windows = () => app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().length);
  const navigations = await recordNavigations(app, site.url);

  // A script that sends the page to an address the system would hand to another program: the
  // product's guard stops it, and the page stays where it is.
  await inPage(app, site.url, "location.href = 'mailto:someone@example.com'; 1");
  await expect
    .poll(navigations)
    .toEqual([{ event: 'will-navigate', url: 'mailto:someone@example.com', prevented: true }]);
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);

  // A script that opens a file, a blank page or a mail address in a window: no window appears.
  await inPage(
    app,
    site.url,
    "window.open('file:///etc/hosts'); window.open('about:blank'); window.open('mailto:someone@example.com'); 1",
  );
  await page.waitForTimeout(500);
  expect(await windows()).toBe(1);
  await expect(tabs(page)).toHaveCount(0);
  expect(await urls()).not.toContainEqual(expect.stringMatching(/^file:\/\/\/etc/));
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);

  // A server that redirects to a mail address, which Chromium would hand to the system: the product's
  // guard stops it. A redirect to a file never gets as far as the guard: Chromium refuses it.
  for (const route of ['/to-mail', '/to-file']) {
    await go(page, `${site.url}${route}`);
    await expect.poll(() => paths(site)).toContain(route);
  }
  await expect.poll(navigations).toEqual([
    { event: 'will-navigate', url: 'mailto:someone@example.com', prevented: true },
    { event: 'will-redirect', url: 'mailto:someone@example.com', prevented: true },
  ]);
  expect(await urls()).not.toContainEqual(expect.stringMatching(/^(file:\/\/\/etc|mailto:)/));
});

test('a download is refused, nothing is saved, and the app says so', async ({ launch, site }) => {
  const { app, page } = await launch({ start: `${site.url}/second` });
  const dir = mkdtempSync(path.join(tmpdir(), 'cb-save-'));
  await openGlasshouse(page);
  await expect.poll(() => paths(site)).toContain('/second');
  // The download is offered a place to save to: the file must still not appear.
  const downloads = await recordDownloads(app, 'persist:glasshouse', dir);
  await go(page, `${site.url}/download`);
  await expect(page.locator('#glasshouse-blocked')).toHaveText(
    'Download is blocked in restricted mode.',
  );
  expect(await downloads()).toEqual([true]);
  expect(readdirSync(dir)).toEqual([]);
  rmSync(dir, { recursive: true, force: true });
});

test('print, developer tools and their shortcuts are refused, and the app says so', async ({
  launch,
  site,
}) => {
  const { app, page } = await launch({ start: `${site.url}/editor` });
  await openGlasshouse(page);
  await expect.poll(() => paths(site)).toContain('/editor');
  await inPage(app, site.url, '1');

  // window.print() from the page: Chromium ignores it, and the app names it.
  await inPage(app, site.url, 'document.getElementById("print").click()');
  await inPage(app, site.url, 'window.print()');
  await expect(page.locator('#glasshouse-blocked')).toHaveText(
    'Print is blocked in restricted mode.',
  );

  // Developer tools: the page's view has them off, so a script of the app and the menu's own
  // "Toggle Developer Tools" item, run on it as it would be, leave them shut.
  const tools = await app.evaluate(({ BrowserWindow, Menu, webContents }, base) => {
    const contents = webContents.getAllWebContents().find((c) => c.getURL().startsWith(base));
    if (contents === undefined) {
      throw new Error('no page');
    }
    contents.openDevTools();
    contents.toggleDevTools();
    // Electron's own "Toggle Developer Tools" item, the one its default menu carries.
    const item = Menu.buildFromTemplate([{ role: 'toggleDevTools' }]).items[0];
    item?.click(undefined as never, BrowserWindow.getAllWindows()[0], contents);
    return {
      open: contents.isDevToolsOpened(),
      menuItem: item !== undefined,
    };
  }, site.url);
  expect(tools).toEqual({ open: false, menuItem: true });
  // Opening is asynchronous, and the absence of an event can only be shown by waiting for it.
  expect(
    await app.evaluate(
      ({ webContents }, base) =>
        new Promise<string>((resolve) => {
          const contents = webContents.getAllWebContents().find((c) => c.getURL().startsWith(base));
          contents?.once('devtools-opened', () => resolve('opened'));
          contents?.openDevTools();
          setTimeout(() => resolve('stayed shut'), 1500);
        }),
      site.url,
    ),
  ).toBe('stayed shut');

  // The shortcuts reach the page's input handler first: each is stopped and named.
  // A synthetic `before-input-event` stands for the key: the page's input handler is what runs. The
  // chords of each system are pinned by the unit tests; this run is on Linux.
  const shortcut = (code: string, flags: Record<string, boolean>, key?: string) =>
    app.evaluate(
      ({ webContents }, { base, code, flags, key }) => {
        const contents = webContents.getAllWebContents().find((c) => c.getURL().startsWith(base));
        let stopped = false;
        const event = { preventDefault: () => (stopped = true) };
        contents?.emit('before-input-event', event, {
          type: 'keyDown',
          key: key ?? '',
          code,
          control: false,
          meta: false,
          shift: false,
          alt: false,
          ...flags,
        });
        return stopped;
      },
      { base: site.url, code, flags, key },
    );
  expect(await shortcut('F12', {})).toBe(true);
  await expect(page.locator('#glasshouse-blocked')).toHaveText(
    'Developer tools are blocked in restricted mode.',
  );
  expect(await shortcut('KeyI', { control: true, shift: true })).toBe(true);
  expect(await shortcut('KeyC', { control: true, shift: true })).toBe(true);
  expect(await shortcut('KeyP', { control: true }, 'p')).toBe(true);
  await expect(page.locator('#glasshouse-blocked')).toHaveText(
    'Print is blocked in restricted mode.',
  );
  expect(await shortcut('KeyC', { control: true }, 'c')).toBe(false);
});

/** The system clipboard, read and written by the app's main process. */
const clipboardText = (app: ElectronApplication) =>
  app.evaluate(({ clipboard }) => clipboard.readText());
const setClipboard = (app: ElectronApplication, text: string) =>
  app.evaluate(({ clipboard }, text) => clipboard.writeText(text), text);

/** Copies the text of the page's first text box, as a person's copy does after a key press in the page. */
async function copyInPage(app: ElectronApplication, base: string): Promise<void> {
  await app.evaluate(async ({ webContents }, base) => {
    const contents = webContents.getAllWebContents().find((c) => c.getURL().startsWith(base));
    // The first sign of the page (a hover) has the clipboard read; the key says it has the focus.
    contents?.sendInputEvent({ type: 'mouseMove', x: 5, y: 5 });
    contents?.sendInputEvent({ type: 'keyDown', keyCode: 'Shift' });
    await new Promise((resolve) => setTimeout(resolve, 300));
  }, base);
  await inPage(
    app,
    base,
    'document.getElementById("source").select(); document.execCommand("copy")',
  );
}

test('text copied in the page pastes in the page, and the clipboard goes back when the page loses the focus', async ({
  launch,
  site,
}) => {
  const { app, page } = await launch({ start: `${site.url}/editor` });
  await openGlasshouse(page);
  await expect.poll(() => paths(site)).toContain('/editor');
  await inPage(app, site.url, '1');

  // Each moment, and whether the page is still shown after it. A synthetic `blur` stands for the
  // system's: the window's own handler is what runs.
  const leaving: Record<string, { leave: () => Promise<unknown>; stillShown: boolean }> = {
    'another page of the app': {
      leave: () => page.getByRole('button', { name: 'Chat', exact: true }).click(),
      stillShown: false,
    },
    'another app or window': {
      leave: () =>
        app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.emit('blur')),
      stillShown: true,
    },
    'the address bar of the app': { leave: () => addressBar(page).click(), stillShown: true },
  };
  let shown = true;
  for (const [moment, { leave, stillShown }] of Object.entries(leaving)) {
    if (!shown) {
      await openGlasshouse(page);
    }
    await setClipboard(app, `before ${moment}`);
    // A copy made a moment ago is read again at the next hover; a person's copy is never this close.
    await new Promise((resolve) => setTimeout(resolve, 150));
    await copyInPage(app, site.url);
    // The page has its copy, and pastes it into its other text box.
    expect(await clipboardText(app), moment).toBe('secret text');
    await inPage(
      app,
      site.url,
      'document.getElementById("target").value = ""; document.getElementById("target").focus()',
    );
    await app.evaluate(({ webContents }, base) => {
      webContents
        .getAllWebContents()
        .find((c) => c.getURL().startsWith(base))
        ?.paste();
    }, site.url);
    await expect
      .poll(() => inPage(app, site.url, 'document.getElementById("target").value'), {
        message: moment,
      })
      .toBe('secret text');
    await leave();
    shown = stillShown;
    await expect.poll(() => clipboardText(app), { message: moment }).toBe(`before ${moment}`);
  }
});

test('the restricted sign shows in the app, and a blocked page is drawn over its box', async ({
  launch,
  site,
}) => {
  const { page } = await launch({ start: `${site.url}/second` });
  await openGlasshouse(page);
  await expect(page.locator('#glasshouse-restricted')).toHaveText('Restricted mode');
  await expect.poll(() => paths(site)).toContain('/second');
  await screenshotBothThemes(page, 'glasshouse-restricted');
});

test('on Linux the notice about the screenshot shows and the page then opens', async ({
  launch,
  site,
}) => {
  test.skip(process.platform !== 'linux', 'only Linux cannot block a screenshot');
  const { page } = await launch({ start: `${site.url}/second` });
  await openGlasshouse(page);
  await expect(page.locator('#glasshouse-screenshot')).toHaveText(
    'Restricted mode: a screenshot of this page cannot be blocked on this system.',
  );
  // That the page waits for the notice is pinned by a unit test of the page's view.
  await expect.poll(() => paths(site)).toContain('/second');
});

test('the start address comes from the environment; with an empty variable the page says so', async ({
  launch,
  site,
}) => {
  const withAddress = await launch({ start: `${site.url}/second` });
  await openGlasshouse(withAddress.page);
  await expect(addressBar(withAddress.page)).toHaveValue(`${site.url}/second`);
  await expect(withAddress.page.locator('#glasshouse-empty')).toBeHidden();
  await withAddress.close();

  const none = await launch();
  await openGlasshouse(none.page);
  await expect(none.page.locator('#glasshouse-empty')).toContainText('No start address is set');
  await go(none.page, `${site.url}/third`);
  await expect(addressBar(none.page)).toHaveValue(`${site.url}/third`);
  await expect(none.page.locator('#glasshouse-empty')).toBeHidden();
});

test('when the page process is killed the app goes on and Reload brings the page back', async ({
  launch,
  site,
}) => {
  const { app, page } = await launch({ start: `${site.url}/second` });
  await openGlasshouse(page);
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);
  // The address bar shows the address as soon as it is asked for: wait until the page has loaded.
  await expect.poll(() => inPage(app, site.url, 'document.title')).toBe('Test site');
  await app.evaluate(({ webContents }, base) => {
    const contents = webContents.getAllWebContents().find((c) => c.getURL().startsWith(base));
    if (contents === undefined) {
      throw new Error('no page to stop');
    }
    contents.forcefullyCrashRenderer();
  }, site.url);
  await expect(page.locator('#glasshouse-problem')).toContainText('stopped working');
  await page.getByRole('button', { name: 'Chat', exact: true }).click();
  await expect(page.locator('#chat-input')).toBeVisible();
  await openGlasshouse(page);
  await page.locator('#glasshouse-problem').getByRole('button', { name: 'Reload' }).click();
  await expect(page.locator('#glasshouse-problem')).toBeHidden();
  expect(await inPage(app, site.url, 'document.title')).toBe('Test site');
});
