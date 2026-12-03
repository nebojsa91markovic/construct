/**
 * Stand-ins for the parts of Electron that the web page views use (the Glasshouse page's and the
 * link panel's). They keep every listener and handler they are handed, so a test can fire an event
 * at them and read what the view did. Use it from a test as
 * `vi.mock('electron', async () => (await import('./electron-stand-in')).electron)`.
 */

type Listener = (...args: never[]) => unknown;

/** Listeners by event name, and a way to call them as Electron would. */
class Emitter {
  readonly listeners = new Map<string, Listener[]>();

  on = (name: string, listener: Listener): this => {
    this.listeners.set(name, [...(this.listeners.get(name) ?? []), listener]);
    return this;
  };

  /** Calls each listener of `name` with these arguments, and returns the event they were given. */
  fire(name: string, ...args: unknown[]): unknown[] {
    for (const listener of this.listeners.get(name) ?? []) {
      (listener as (...args: unknown[]) => unknown)(...args);
    }
    return args;
  }
}

/** An event whose `preventDefault` is recorded. */
export function standInEvent(fields: Record<string, unknown> = {}) {
  const event = {
    ...fields,
    defaultPrevented: false,
    preventDefault: () => {
      event.defaultPrevented = true;
    },
  };
  return event;
}

export class StandInSession extends Emitter {
  userAgent = 'Mozilla/5.0 Chrome/1.0 Electron/1.0 app/1.0.0';
  permissionRequest:
    | ((contents: unknown, permission: string, grant: (on: boolean) => void) => void)
    | null = null;
  permissionCheck: ((contents: unknown, permission: string) => boolean) | null = null;
  devicePermission: (() => boolean) | null = null;
  readonly webRequest = { onHeadersReceived: () => undefined };

  constructor(readonly partition: string) {
    super();
  }

  getUserAgent = () => this.userAgent;
  setUserAgent = (agent: string) => {
    this.userAgent = agent;
  };
  setPermissionRequestHandler = (handler: StandInSession['permissionRequest']) => {
    this.permissionRequest = handler;
  };
  setPermissionCheckHandler = (handler: StandInSession['permissionCheck']) => {
    this.permissionCheck = handler;
  };
  setDevicePermissionHandler = (handler: StandInSession['devicePermission']) => {
    this.devicePermission = handler;
  };

  /** What the page is told when it asks for `permission`. */
  ask(permission: string): boolean | undefined {
    let granted: boolean | undefined;
    this.permissionRequest?.(null, permission, (on) => {
      granted = on;
    });
    return granted;
  }
}

/** The page of a view: what it was told to load, and the address it is on once it navigated. */
export class StandInContents extends Emitter {
  readonly loaded: string[] = [];
  url = '';
  title = '';
  loading = false;
  closed = false;
  windowOpen: ((details: { url: string }) => { action: string }) | null = null;

  setUserAgent = () => undefined;
  setWindowOpenHandler = (handler: StandInContents['windowOpen']) => {
    this.windowOpen = handler;
  };
  getURL = () => this.url;
  getTitle = () => this.title;
  isLoading = () => this.loading;
  readonly navigationHistory = {
    back: 0,
    forward: 0,
    canGoBack: () => false,
    canGoForward: () => false,
    goBack: () => {
      this.navigationHistory.back += 1;
    },
    goForward: () => {
      this.navigationHistory.forward += 1;
    },
  };
  loadURL = (address: string) => {
    this.loaded.push(address);
    return Promise.resolve();
  };
  reload = () => undefined;
  close = () => {
    this.closed = true;
  };

  /** The page arrives at `url`, as Chromium reports a finished navigation. */
  navigate(url: string): void {
    this.url = url;
    this.fire('did-navigate', standInEvent(), url);
  }
}

export class StandInView {
  readonly webContents = new StandInContents();
  readonly visible: boolean[] = [];
  bounds: unknown = null;

  constructor(readonly options: unknown) {
    made.views.push(this);
  }

  setBounds = (bounds: unknown) => {
    this.bounds = bounds;
  };
  setVisible = (on: boolean) => {
    this.visible.push(on);
  };
}

/** Everything the stand-ins made, for a test to read; `reset` empties it between tests. */
export const made = {
  views: [] as StandInView[],
  sessions: new Map<string, StandInSession>(),
  app: new Emitter(),
  /** The answer the next question about leaving a page gets: 0 leaves, 1 stays. */
  leaveAnswer: 0,
  questions: 0,
  reset(): void {
    made.views.length = 0;
    made.sessions.clear();
    made.app.listeners.clear();
    made.leaveAnswer = 0;
    made.questions = 0;
  },
};

/** A window that records what is added to it, what it is told, and its own listeners. */
export function standInWindow(channel: string) {
  const children: unknown[] = [];
  const sent: unknown[] = [];
  const protection: boolean[] = [];
  const events = new Emitter();
  let destroyed = false;
  const window = {
    zoom: 1,
    setContentProtection: (on: boolean) => protection.push(on),
    isDestroyed: () => destroyed,
    on: events.on,
    webContents: {
      on: () => undefined,
      getZoomFactor: () => window.zoom,
      send: (name: string, state: unknown) => {
        if (name === channel) {
          sent.push(state);
        }
      },
    },
    contentView: {
      children,
      addChildView: (view: unknown) => children.push(view),
      removeChildView: (view: unknown) => children.splice(children.indexOf(view), 1),
    },
  };
  const close = (): void => {
    destroyed = true;
    events.fire('closed');
  };
  return { window, children, sent, protection, close };
}

export const electron = {
  app: { getVersion: () => '1.0.0', on: made.app.on },
  session: {
    fromPartition: (name: string) => {
      const ses = made.sessions.get(name) ?? new StandInSession(name);
      made.sessions.set(name, ses);
      return ses;
    },
  },
  dialog: {
    showMessageBoxSync: () => {
      made.questions += 1;
      return made.leaveAnswer;
    },
  },
  clipboard: { read: () => Promise.resolve([]), clear: () => undefined },
  ClipboardItem: class {},
  WebContentsView: StandInView,
};
