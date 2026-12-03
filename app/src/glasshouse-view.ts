import { app, clipboard, ClipboardItem } from 'electron';
import type { BrowserWindow, ClipboardBookmark, Session, WebContents } from 'electron';
import { BrowserPage, isBounds } from './browser-view';
import {
  BLOCKED_NOTICE_MS,
  ClipboardHold,
  GLASSHOUSE_PARTITION,
  ScreenGuard,
  isFocusInput,
  refusedShortcut,
  screenshotModeOf,
  GLASSHOUSE_STATE_CHANNEL,
  glasshouseUserAgent,
  startAddress,
  typedAddress,
  withSandbox,
} from './glasshouse';
import type { BlockedAction, GlasshouseState, GoResult } from './glasshouse';

/** What the clipboard held: every type of every item, and a text that tells two clipboards apart. */
interface Saved {
  readonly items: readonly Record<string, Blob | ClipboardBookmark>[];
  readonly fingerprint: string;
}

async function readClipboard(): Promise<Saved> {
  const items: Record<string, Blob | ClipboardBookmark>[] = [];
  const parts: string[] = [];
  for (const item of await clipboard.read()) {
    const entry: Record<string, Blob | ClipboardBookmark> = {};
    for (const type of item.types) {
      // A type that cannot be read is left out of the copy; the rest is kept.
      const value = await item.getType(type).catch(() => null);
      if (value === null) {
        continue;
      }
      entry[type] = value;
      parts.push(
        value instanceof Blob
          ? `${type}:${value.size}:${value.type.startsWith('text/') ? await value.text() : ''}`
          : `${type}:${JSON.stringify(value)}`,
      );
    }
    if (Object.keys(entry).length > 0) {
      items.push(entry);
    }
  }
  return { items, fingerprint: parts.join('\n') };
}

/** The system clipboard, kept and put back with Electron's own `clipboard`. */
const systemClipboard = {
  save: readClipboard,
  async restore(saved: Saved): Promise<void> {
    // What it holds already (the page copied nothing) is left alone.
    if ((await readClipboard()).fingerprint === saved.fingerprint) {
      return;
    }
    if (saved.items.length === 0) {
      clipboard.clear();
      return;
    }
    await clipboard.write(saved.items.map((entry) => new ClipboardItem(entry)));
  },
  clear: () => {
    clipboard.clear();
  },
};

/** Sandboxes every document and frame the page loads, which keeps it from printing. */
function configureSession(ses: Session): void {
  // A document without `allow-modals` cannot print: Chromium ignores `window.print()` there.
  ses.webRequest.onHeadersReceived((details, callback) => {
    if (details.resourceType !== 'mainFrame' && details.resourceType !== 'subFrame') {
      callback({});
      return;
    }
    callback({ responseHeaders: withSandbox(details.responseHeaders ?? {}) });
  });
}

/** One tab of the Glasshouse page, and its web page. */
interface Tab {
  readonly id: number;
  readonly page: BrowserPage;
  // The address of a page that closed itself: it shows as stopped until Reload or a new address.
  closedAt: string | null;
}

/**
 * The web pages of the Glasshouse page, one per tab, each on a `BrowserPage`: made when first
 * shown, they keep running while another tab or another page of the app is open. What restricted
 * mode adds to `BrowserPage`, for every tab:
 * - the sandbox header on every document, so the page cannot print;
 * - the refused shortcuts (print, developer tools) and print, each said in the app's window;
 * - the clipboard, kept to the page and put back when it loses the focus;
 * - the window kept out of screenshots while the page is shown, unless the Mac's user default
 *   allows them, or a notice where it cannot be;
 * - a page that asks for a new window gets a new tab, shown at once;
 * - the start address in the first tab, and a page that closed itself shown as stopped, with
 *   Reload; when other tabs are open, its tab goes instead.
 * Like the link panel's, the page gets no download, no developer tools and no permission prompt;
 * unlike it, it gets no permission at all and keeps Electron's choice of client certificate.
 */
export class Glasshouse {
  private readonly tabs: Tab[] = [];
  private active: Tab;
  private nextTabId = 1;
  private bounds: unknown = null;
  // The start address waits here while the notice about the screenshot shows.
  private pendingStart: string | null = null;
  private blocked: BlockedAction | null = null;
  private blockedTimer: NodeJS.Timeout | null = null;
  private readonly clipboard = new ClipboardHold(systemClipboard, (error) => {
    console.error('the clipboard could not be put back; it was cleared', error);
  });
  private readonly screen: ScreenGuard;
  private readonly screenshot;
  private readonly watched = new WeakSet<BrowserWindow>();

  constructor(
    private readonly window: () => BrowserWindow | null,
    private readonly env: Readonly<Record<string, string | undefined>>,
    private readonly platform: NodeJS.Platform,
    captureAllowed: boolean,
  ) {
    this.screenshot = screenshotModeOf(platform, captureAllowed);
    this.screen = new ScreenGuard(this.screenshot);
    this.active = this.addTab();
  }

  state(): GlasshouseState {
    const tab = this.active;
    const navigation = tab.page.navigation();
    return {
      tabs: this.tabs.map((each) => {
        const { title, address } = each.page.navigation();
        return { id: each.id, title: title || (each.closedAt ?? address) };
      }),
      activeTab: tab.id,
      address: navigation.address,
      loading: navigation.loading,
      canGoBack: navigation.canGoBack,
      canGoForward: navigation.canGoForward,
      problem: navigation.problem,
      ...(tab.closedAt === null ? {} : { address: tab.closedAt, problem: { kind: 'crashed' } }),
      noStartAddress: startAddress(this.env) === null,
      screenshot: this.screenshot,
      waiting: this.pendingStart !== null,
      blocked: this.blocked,
    };
  }

  show(rawBounds: unknown): GlasshouseState {
    const window = this.window();
    if (window === null || window.isDestroyed() || !isBounds(rawBounds)) {
      return this.state();
    }
    const tab = this.active;
    // Only the first tab is made here: every other one is made with the address it opens.
    if (tab.closedAt === null && tab.page.ensure()) {
      this.start();
    }
    tab.page.show(rawBounds);
    this.bounds = rawBounds;
    this.watch(window);
    this.screen.show(window);
    return this.state();
  }

  hide(): void {
    this.bounds = null;
    for (const tab of this.tabs) {
      tab.page.hide();
    }
    this.screen.hide();
    void this.clipboard.release();
  }

  go(raw: unknown): GoResult {
    const address = typedAddress(raw);
    if (address === null) {
      return 'refused';
    }
    this.pendingStart = null;
    this.reopen(this.active);
    this.active.page.load(address);
    return 'opened';
  }

  step(raw: unknown): void {
    const tab = this.active;
    const closedAt = tab.closedAt;
    if (closedAt !== null) {
      // Only Reload brings back a page that closed itself, at its address or the start address.
      if (raw === 'reload') {
        this.reopen(tab);
        const address = closedAt === '' ? startAddress(this.env) : closedAt;
        if (address !== null) {
          tab.page.load(address);
        }
      }
      return;
    }
    if (raw !== 'continue') {
      tab.page.step(raw);
      return;
    }
    const start = this.pendingStart;
    this.pendingStart = null;
    if (start !== null && tab.page.isOpen()) {
      tab.page.load(start);
    }
  }

  selectTab(raw: unknown): void {
    const tab = this.tabs.find((each) => each.id === raw);
    if (tab !== undefined) {
      this.activate(tab);
    }
  }

  closeTab(raw: unknown): void {
    const tab = this.tabs.find((each) => each.id === raw);
    if (tab === undefined || this.tabs.length === 1) {
      return;
    }
    tab.page.close();
    this.remove(tab);
  }

  /** A tab after the others, with its page; the page itself is made when it is first needed. */
  private addTab(): Tab {
    const tab: Tab = {
      id: this.nextTabId,
      closedAt: null,
      page: new BrowserPage(this.window, {
        partition: GLASSHOUSE_PARTITION,
        userAgent: (base) => glasshouseUserAgent(base, app.getVersion()),
        // Camera, microphone, location, notifications and the rest are refused without a prompt.
        permissions: new Set(),
        refuseClientCertificates: false,
        configureSession,
        configurePage: (contents) => {
          this.configurePage(contents);
        },
        // A download is refused; nothing is saved, and the app's window says so.
        onDownload: () => {
          this.refuse('download');
        },
        onChange: () => {
          this.publish();
        },
        onCrash: () => {
          void this.clipboard.release();
        },
        onClosed: (address) => {
          this.closed(tab, address);
        },
        onNewWindow: (address) => {
          this.openTab(address);
        },
      }),
    };
    this.nextTabId += 1;
    this.tabs.push(tab);
    return tab;
  }

  /** A page asked for a new window: the address opens in a new tab, which is shown. */
  private openTab(address: string): void {
    const tab = this.addTab();
    tab.page.ensure();
    tab.page.load(address);
    this.activate(tab);
  }

  /** Shows this tab's page in the box, in place of the one shown. */
  private activate(tab: Tab): void {
    if (tab !== this.active) {
      this.active.page.hide();
      this.active = tab;
    }
    if (this.bounds !== null) {
      tab.page.show(this.bounds);
    }
    this.publish();
  }

  /** Takes a tab out; the tab before it, or else the one after, is shown in its place. */
  private remove(tab: Tab): void {
    const index = this.tabs.indexOf(tab);
    this.tabs.splice(index, 1);
    const next = this.tabs[index - 1] ?? this.tabs[0];
    if (tab === this.active && next !== undefined) {
      this.activate(next);
    } else {
      this.publish();
    }
  }

  /**
   * A page that closed itself is not made again on its own: one that closes itself as it loads
   * would do so for ever. With other tabs open its tab goes; else it shows as stopped, and Reload
   * makes it again.
   */
  private closed(tab: Tab, address: string): void {
    void this.clipboard.release();
    if (this.tabs.length > 1) {
      this.remove(tab);
      return;
    }
    tab.closedAt = address;
    this.publish();
  }

  /** Makes a new page for one that closed itself, in the box the page was last shown in. */
  private reopen(tab: Tab): void {
    if (tab.closedAt === null) {
      return;
    }
    tab.closedAt = null;
    tab.page.ensure();
    tab.page.show(this.bounds);
  }

  /** A new page opens the start address, or waits with it while the notice about the screenshot shows. */
  private start(): void {
    const start = startAddress(this.env);
    if (start !== null && this.screenshot === 'open') {
      // The person reads the notice about the screenshot first; the page asks to go on.
      this.pendingStart = start;
    } else if (start !== null) {
      this.active.page.load(start);
    }
  }

  /** Restricted mode's listeners on the page: shortcuts, the clipboard and print. */
  private configurePage(contents: WebContents): void {
    contents.on('before-input-event', (event, input) => {
      const action = refusedShortcut(input, this.platform);
      if (action !== null) {
        event.preventDefault();
        this.refuse(action);
      }
    });
    contents.on('input-event', (_event, input) => {
      // The clipboard is read at the first sign of the page (a hover); a click or a key means it has the focus.
      if (isFocusInput(input.type)) {
        this.clipboard.engage();
      } else {
        this.clipboard.take();
      }
    });
    contents.on('console-message', (event) => {
      if (/Ignored call to 'print\(\)'/.test(event.message)) {
        this.refuse('print');
      }
    });
  }

  /** The clipboard goes back at each moment the page may stop having the focus. */
  private watch(window: BrowserWindow): void {
    if (this.watched.has(window)) {
      return;
    }
    this.watched.add(window);
    const release = (): void => {
      void this.clipboard.release();
    };
    // Another app, or another window of the app, has the focus; or the window is going away.
    window.on('blur', release);
    window.on('close', release);
    // A click or a key in the app's own window (the address bar) means the page is not focused.
    window.webContents.on('input-event', (_event, input) => {
      if (isFocusInput(input.type)) {
        release();
      }
    });
  }

  private refuse(action: BlockedAction): void {
    this.blocked = action;
    if (this.blockedTimer !== null) {
      clearTimeout(this.blockedTimer);
    }
    this.blockedTimer = setTimeout(() => {
      this.blocked = null;
      this.blockedTimer = null;
      this.publish();
    }, BLOCKED_NOTICE_MS);
    this.blockedTimer.unref();
    this.publish();
  }

  private publish(): void {
    const window = this.window();
    if (window !== null && !window.isDestroyed()) {
      window.webContents.send(GLASSHOUSE_STATE_CHANNEL, this.state());
    }
  }
}
