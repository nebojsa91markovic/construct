import { app, dialog, session, WebContentsView } from 'electron';
import type { BrowserWindow, Session, WebContents } from 'electron';
import { problemOf, typedAddress } from './glasshouse';
import type { Bounds, GlasshouseProblem } from './glasshouse';
import { t } from './translation';

/** A box from the window, checked: four finite numbers. */
export const isBounds = (raw: unknown): raw is Bounds => {
  if (typeof raw !== 'object' || raw === null) {
    return false;
  }
  return ['x', 'y', 'width', 'height'].every((key) => {
    const value: unknown = Reflect.get(raw, key);
    return typeof value === 'number' && Number.isFinite(value);
  });
};

/** Where the page is and what it can do, as the bar above it shows. */
export interface BrowserNavigation {
  /** The address the page is on, or the one it is going to. Empty before the first one. */
  readonly address: string;
  /** The page's own title; empty while it has none. */
  readonly title: string;
  readonly loading: boolean;
  readonly canGoBack: boolean;
  readonly canGoForward: boolean;
  readonly problem: GlasshouseProblem | null;
}

export interface BrowserPageOptions {
  /** The partition of the page's session: its own storage, apart from the app's. */
  readonly partition: string;
  /** The User-Agent the page sends, made from the browser's own. */
  readonly userAgent: (base: string) => string;
  /** The permissions the page gets without a prompt; every other one is refused without one. */
  readonly permissions: ReadonlySet<string>;
  /** `true`: a site that asks for a TLS client certificate gets none, and goes on without it. */
  readonly refuseClientCertificates: boolean;
  /** Set-up of the session besides the permissions and the download refusal. */
  readonly configureSession?: (ses: Session) => void;
  /** Listeners of a new page besides the navigation's. */
  readonly configurePage?: (contents: WebContents) => void;
  /** The page asked to download a file. Nothing is saved, whatever the listener does. */
  readonly onDownload: () => void;
  /** Something the navigation is made of changed. */
  readonly onChange: () => void;
  /** The page's process went away; the page shows that it stopped working. */
  readonly onCrash?: () => void;
  /** The page closed itself (`window.close()`) at this address, and is gone. */
  readonly onClosed: (address: string) => void;
  /**
   * The page asked for a new window (a link with a target, `window.open`) at this web address.
   * Without it the address opens in the same page.
   */
  readonly onNewWindow?: (address: string) => void;
}

/** What a view of this kind is told: no preload, no Node, a sandbox and a session of its own. */
const pagePreferences = (ses: Session): Electron.WebPreferences => ({
  session: ses,
  contextIsolation: true,
  nodeIntegration: false,
  sandbox: true,
  // No developer tools for the page, whatever opens them: a shortcut, the menu or a script.
  devTools: false,
  // A page that opens one dialog after another can be stopped, as in a browser.
  safeDialogs: true,
});

// The pages of one partition share its session; the first page made in it sets it up.
const configured = new WeakSet<Session>();

/**
 * One web page of the main process, shown in a box of the app's window: the browser that the
 * Glasshouse page and the link panel are both made of. The window has no connection to the page
 * but the box. It is made on demand and goes when closed; its session is set up once.
 */
export class BrowserPage {
  private view: WebContentsView | null = null;
  private problem: GlasshouseProblem | null = null;
  // What was last asked for: a failed or crashed load is tried again from here.
  private attempt = '';
  private shown = false;

  constructor(
    private readonly window: () => BrowserWindow | null,
    private readonly options: BrowserPageOptions,
  ) {
    if (options.refuseClientCertificates) {
      // Without this, Electron hands the site the first identity of the system's store, unasked.
      app.on('select-client-certificate', (event, contents, _url, _list, callback) => {
        if (this.view !== null && contents === this.view.webContents) {
          event.preventDefault();
          callback();
        }
      });
    }
  }

  isOpen(): boolean {
    return this.view !== null;
  }

  navigation(): BrowserNavigation {
    const contents = this.view?.webContents;
    const history = contents?.navigationHistory;
    return {
      address: contents?.getURL() || this.attempt,
      title: contents?.getTitle() ?? '',
      loading: contents?.isLoading() ?? false,
      canGoBack: history?.canGoBack() ?? false,
      canGoForward: history?.canGoForward() ?? false,
      problem: this.problem,
    };
  }

  /** Makes the page if there is none; `true` when it was made now. */
  ensure(): boolean {
    if (this.view !== null) {
      return false;
    }
    this.view = this.create();
    return true;
  }

  /** Shows the page in this box of the window. The box is in the window's CSS pixels. */
  show(rawBounds: unknown): void {
    const window = this.window();
    const view = this.view;
    if (window === null || window.isDestroyed() || view === null || !isBounds(rawBounds)) {
      return;
    }
    // The window's own page may be zoomed: its CSS pixels are then not the window's.
    const zoom = window.webContents.getZoomFactor();
    view.setBounds({
      x: Math.round(rawBounds.x * zoom),
      y: Math.round(rawBounds.y * zoom),
      width: Math.max(0, Math.round(rawBounds.width * zoom)),
      height: Math.max(0, Math.round(rawBounds.height * zoom)),
    });
    this.shown = true;
    view.setVisible(this.problem === null);
    if (!window.contentView.children.includes(view)) {
      window.contentView.addChildView(view);
    }
  }

  hide(): void {
    this.shown = false;
    this.view?.setVisible(false);
  }

  /** Loads a web address; a refused or failed load shows as the page's problem. */
  load(address: string): void {
    this.attempt = address;
    this.setProblem(null);
    void this.view?.webContents.loadURL(address).catch(() => {
      // A failed load is reported by `did-fail-load`, and one the page's `beforeunload` kept
      // from starting was the person's own answer to the question about leaving.
    });
    this.options.onChange();
  }

  step(raw: unknown): void {
    const contents = this.view?.webContents;
    if (contents === undefined) {
      return;
    }
    if (raw === 'back' || raw === 'forward') {
      // The page it goes to replaces a failed one; a load that fails again sets the problem again.
      this.setProblem(null);
      if (raw === 'back') {
        contents.navigationHistory.goBack();
      } else {
        contents.navigationHistory.goForward();
      }
      this.options.onChange();
    } else if (raw === 'reload') {
      if (this.problem !== null && this.attempt !== '') {
        this.load(this.attempt);
      } else {
        contents.reload();
      }
    }
  }

  /** The page goes, with its history; the next `ensure` makes a new one. */
  close(): void {
    const view = this.drop();
    // Closed without asking the page: `beforeunload` has no say when the person closes it.
    view?.webContents.close();
  }

  private drop(): WebContentsView | null {
    const view = this.view;
    if (view === null) {
      return null;
    }
    this.view = null;
    this.shown = false;
    this.problem = null;
    this.attempt = '';
    const window = this.window();
    if (window !== null && !window.isDestroyed()) {
      window.contentView.removeChildView(view);
    }
    return view;
  }

  private setProblem(problem: GlasshouseProblem | null): void {
    this.problem = problem;
    this.view?.setVisible(this.shown && problem === null);
  }

  /** The session, set up once: the permissions given, none asked for, and no download saved. */
  private session(): Session {
    const ses = session.fromPartition(this.options.partition);
    if (configured.has(ses)) {
      return ses;
    }
    configured.add(ses);
    ses.setUserAgent(this.options.userAgent(ses.getUserAgent()));
    const { permissions } = this.options;
    ses.setPermissionRequestHandler((_contents, permission, callback) => {
      callback(permissions.has(permission));
    });
    ses.setPermissionCheckHandler((_contents, permission) => permissions.has(permission));
    ses.setDevicePermissionHandler(() => false);
    ses.on('will-download', (event) => {
      event.preventDefault();
      this.options.onDownload();
    });
    this.options.configureSession?.(ses);
    return ses;
  }

  private create(): WebContentsView {
    const ses = this.session();
    const view = new WebContentsView({ webPreferences: pagePreferences(ses) });
    const contents = view.webContents;
    contents.setUserAgent(ses.getUserAgent());
    // The events of a page that was closed say nothing about the one shown now.
    const current = (): boolean => this.view === view;
    const changed = (): void => {
      if (current()) {
        this.options.onChange();
      }
    };
    // No window of its own: a web address goes to `onNewWindow`, or opens in the same page.
    contents.setWindowOpenHandler(({ url }) => {
      const address = typedAddress(url);
      if (address !== null && current()) {
        if (this.options.onNewWindow === undefined) {
          this.load(address);
        } else {
          this.options.onNewWindow(address);
        }
      }
      return { action: 'deny' };
    });
    // A page's own navigation and a server's redirect both stop at an address that is not a web one:
    // what Chromium does with such a redirect differs by scheme, and some it hands to the system.
    const guard = (event: { url: string; preventDefault: () => void }): void => {
      if (typedAddress(event.url) === null) {
        event.preventDefault();
      }
    };
    contents.on('will-navigate', guard);
    contents.on('will-redirect', guard);
    // A page with something unsaved asks before it is left, as in a browser; without an answer
    // the next link, Back and Reload would do nothing.
    contents.on('will-prevent-unload', (event) => {
      const window = this.window();
      if (window === null || window.isDestroyed()) {
        event.preventDefault();
        return;
      }
      const choice = dialog.showMessageBoxSync(window, {
        type: 'question',
        message: t('Browser.Leave.Message'),
        detail: t('Browser.Leave.Detail'),
        buttons: [t('Browser.Leave.Leave'), t('Browser.Leave.Stay')],
        defaultId: 0,
        cancelId: 1,
      });
      if (choice === 0) {
        event.preventDefault();
      }
    });
    contents.on('did-fail-load', (_event, code, _description, url, isMainFrame) => {
      if (!current()) {
        return;
      }
      // -3 is a load that another one replaced.
      if (isMainFrame && code !== -3) {
        this.attempt = url;
        this.setProblem(problemOf(code));
      }
      this.options.onChange();
    });
    contents.on('render-process-gone', () => {
      if (current()) {
        this.options.onCrash?.();
        this.setProblem({ kind: 'crashed' });
        this.options.onChange();
      }
    });
    contents.on('destroyed', () => {
      if (current()) {
        const address = this.attempt;
        this.drop();
        this.options.onClosed(address);
      }
    });
    contents.on('did-start-loading', changed);
    contents.on('did-stop-loading', changed);
    contents.on('did-navigate-in-page', changed);
    contents.on('page-title-updated', changed);
    contents.on('did-navigate', () => {
      if (current()) {
        this.attempt = contents.getURL();
        this.options.onChange();
      }
    });
    this.options.configurePage?.(contents);
    return view;
  }
}
