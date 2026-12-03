import { existsSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { app, BrowserWindow, clipboard, dialog, ipcMain, shell, systemPreferences } from 'electron';
import started from 'electron-squirrel-startup';
import {
  agentBinaryPath,
  ensureAgentService,
  isInstalledDiskPath,
  registrationDecision,
} from './agent-service';
import {
  SETTINGS_CLAUDE_CODE_CHANNEL,
  SETTINGS_ANSWER_CHANNEL,
  SETTINGS_COLLECTION_CHANNEL,
  SETTINGS_GET_CHANNEL,
  SETTINGS_HARNESS_CHANNEL,
  SETTINGS_REMOVE_KEY_CHANNEL,
  SETTINGS_SAVE_CHANNEL,
  SETTINGS_TEST_CHANNEL,
  SETTINGS_TEST_PROGRESS_CHANNEL,
} from './agent-settings';
import { readAgentStatus } from './agent-socket';
import { NEEDS_MOVE_CHANNEL, STATUS_CHANNEL } from './agent-status';
import { applyChromiumFeatures } from './chromium-features';
import { createChatHandlers } from './chat-calls';
import type { ChatHandlers } from './chat-calls';
import {
  CHAT_DELETE_CHANNEL,
  CHAT_EVENT_CHANNEL,
  CHAT_GET_CHANNEL,
  CHAT_LIST_CHANNEL,
  CHAT_SEND_CHANNEL,
  CHAT_STOP_ALL_CHANNEL,
  CHAT_STOP_CHANNEL,
} from './chat-protocol';
import { createDashboardHandlers } from './dashboard-calls';
import {
  DASHBOARD_DOCUMENT_CHANNEL,
  DASHBOARD_NUMBERS_CHANNEL,
  DASHBOARD_FORGET_ACTIVITY_CHANNEL,
  DASHBOARD_PROJECT_CHANNEL,
  DASHBOARD_SESSIONS_CHANNEL,
  DASHBOARD_SUMMARY_CHANNEL,
} from './dashboard-protocol';
import { createDashboardSetupHandlers } from './dashboard-setup-calls';
import {
  SETUP_CANCEL_CHANNEL,
  SETUP_START_CHANNEL,
  SETUP_STATUS_CHANNEL,
} from './dashboard-setup-protocol';
import { createCopyHandler, createLinkHandler, createPaneHandler } from './external-calls';
import { COPY_TEXT_CHANNEL, OPEN_LINK_CHANNEL, OPEN_PANE_CHANNEL } from './external';
import {
  CAPTURE_USER_DEFAULT,
  GLASSHOUSE_CLOSE_TAB_CHANNEL,
  GLASSHOUSE_GO_CHANNEL,
  GLASSHOUSE_HIDE_CHANNEL,
  GLASSHOUSE_SELECT_TAB_CHANNEL,
  GLASSHOUSE_SHOW_CHANNEL,
  GLASSHOUSE_STEP_CHANNEL,
} from './glasshouse';
import { Glasshouse } from './glasshouse-view';
import {
  LINK_PANEL_CLOSE_CHANNEL,
  LINK_PANEL_GET_CHANNEL,
  LINK_PANEL_HIDE_CHANNEL,
  LINK_PANEL_OPEN_CHANNEL,
  LINK_PANEL_SHOW_CHANNEL,
  LINK_PANEL_STEP_CHANNEL,
} from './link-panel';
import { LinkPanel } from './link-panel-view';
import { createMemoryHandlers } from './memory-calls';
import {
  MEMORY_DELETE_CHANNEL,
  MEMORY_ERASE_CHANNEL,
  MEMORY_ERASING_CHANNEL,
  MEMORY_NODE_CHANNEL,
  MEMORY_PROFILE_CHANNEL,
  MEMORY_VERSION_CHANNEL,
} from './memory-protocol';
import { offerMoveToApplications } from './move-to-applications';
import { createSettingsHandlers } from './settings-calls';
import { createPhoneHandlers } from './phone-calls';
import {
  PHONE_OPEN_CHANNEL,
  PHONE_CLOSE_CHANNEL,
  PHONE_LIST_CHANNEL,
  PHONE_STATUS_CHANNEL,
  PHONE_UNPAIR_CHANNEL,
} from './phone-protocol';

let mainWindow: BrowserWindow | null = null;
let chatHandlers: ChatHandlers | null = null;
const phone = createPhoneHandlers({ env: process.env, platform: process.platform });
let phoneShutdown: Promise<void> | null = null;
let windowClosing = false;
let rendererReplacing = false;
let quitting = false;
let quitReady = false;

function finishPhonePairing(): Promise<void> {
  phoneShutdown ??= phone.close().then((result) => {
    if (!result.ok) console.warn('Could not confirm that phone pairing closed.');
  });
  return phoneShutdown;
}

/** Keep the old renderer's cleanup ahead of any pairing from its replacement. */
function retirePhoneRenderer(): void {
  if (quitting || (!phone.needsClose() && phoneShutdown === null)) return;
  const cleanup = finishPhonePairing();
  void cleanup.then(() => {
    if (!quitting && !windowClosing && phoneShutdown === cleanup) phoneShutdown = null;
  });
}

let needsMove = false;
// A second launch has nothing to open until the first one has finished starting.
let startupDone = false;

const moveDeclinedMarker = () => path.join(app.getPath('userData'), 'move-declined');

// A packaged app outside Applications asks whether to move itself there. Electron's own call
// shows no dialog, so the question is ours. Returns `true` when the app is moving and this run
// must stop.
const moveToApplications = (): Promise<boolean> => {
  return offerMoveToApplications({
    isEligible: () =>
      process.platform === 'darwin' &&
      app.isPackaged &&
      !app.isInApplicationsFolder() &&
      !isInstalledDiskPath(process.resourcesPath),
    isDeclined: () => existsSync(moveDeclinedMarker()),
    markDeclined: () => {
      writeFileSync(moveDeclinedMarker(), '');
    },
    ask: async () => {
      const { response } = await dialog.showMessageBox({
        type: 'question',
        message: 'Move Construct Browser to the Applications folder?',
        detail: 'The agent starts at login only when the app is installed in Applications.',
        buttons: ['Move to Applications', 'Not now'],
        defaultId: 0,
        cancelId: 1,
      });
      return response === 0;
    },
    move: (conflictHandler) => app.moveToApplicationsFolder({ conflictHandler }),
  });
};

// On first start the agent registers itself as a login service. A failure leaves the window
// on `stopped`, so it is logged and the app goes on. From a place macOS removes later, nothing
// is registered and the window tells the user to move the app.
const registerAgent = async () => {
  const binary = agentBinaryPath({
    packaged: app.isPackaged,
    resourcesPath: process.resourcesPath,
    appPath: app.getAppPath(),
  });
  const decision = registrationDecision(app.isPackaged, process.env, binary, process.platform);
  if (decision === 'skip-development') {
    console.info('agent registration skipped: development run');
    return;
  }
  if (decision === 'skip-transient-path') {
    needsMove = true;
    console.warn(
      `agent registration skipped: the app runs from ${binary}; move it to Applications`,
    );
    return;
  }
  try {
    console.info(await ensureAgentService(binary, process.env));
  } catch (error) {
    console.error(error);
  }
};

const createWindow = () => {
  const window = new BrowserWindow({
    width: 960,
    height: 640,
    minWidth: 720,
    minHeight: 480,
    webPreferences: {
      preload: path.join(__dirname, 'preload.cjs'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
    },
  });
  window.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  window.webContents.on('will-navigate', (event) => {
    event.preventDefault();
  });
  window.webContents.on('did-start-loading', () => {
    rendererReplacing = true;
    retirePhoneRenderer();
  });
  window.webContents.on('did-stop-loading', () => {
    rendererReplacing = window.webContents.isCrashed();
  });
  window.webContents.on('render-process-gone', () => {
    rendererReplacing = true;
    retirePhoneRenderer();
  });
  window.on('close', (event) => {
    const alreadyClosing = windowClosing;
    windowClosing = true;
    if (quitReady || (phoneShutdown === null && !phone.needsClose())) return;
    event.preventDefault();
    if (alreadyClosing) return;
    void finishPhonePairing().then(() => {
      if (!quitting && !window.isDestroyed()) window.destroy();
    });
  });
  window.on('closed', () => {
    mainWindow = null;
    windowClosing = false;
    // A forced window destruction can skip the close event.
    retirePhoneRenderer();
    // The window is gone, and so is the one who wanted the answer.
    chatHandlers?.close();
  });

  if (MAIN_WINDOW_VITE_DEV_SERVER_URL) {
    void window.loadURL(MAIN_WINDOW_VITE_DEV_SERVER_URL);
  } else {
    void window.loadFile(path.join(__dirname, `../renderer/${MAIN_WINDOW_VITE_NAME}/index.html`));
  }
  mainWindow = window;
};

// A second launch focuses the window of the first one (or opens one, on macOS, where the app
// can stay alive without a window) and quits.
function startApp(): void {
  app.on('second-instance', () => {
    if (!startupDone || quitting) {
      return;
    }
    if (mainWindow === null) {
      createWindow();
      return;
    }
    if (mainWindow.isMinimized()) {
      mainWindow.restore();
    }
    mainWindow.focus();
  });

  void app.whenReady().then(async () => {
    app.on('before-quit', (event) => {
      quitting = true;
      if (quitReady || (phoneShutdown === null && !phone.needsClose())) return;
      event.preventDefault();
      void finishPhonePairing().then(() => {
        if (quitReady) return;
        quitReady = true;
        app.quit();
      });
    });
    ipcMain.handle(PHONE_OPEN_CHANNEL, ({ sender }) => {
      if (
        sender !== mainWindow?.webContents ||
        windowClosing ||
        rendererReplacing ||
        quitting ||
        phoneShutdown !== null
      ) {
        return { ok: false, error: 'The pairing window is closing.' };
      }
      return phone.open();
    });
    ipcMain.handle(PHONE_CLOSE_CHANNEL, () => phone.close());
    ipcMain.handle(PHONE_STATUS_CHANNEL, () => phone.status());
    ipcMain.handle(PHONE_LIST_CHANNEL, (_event, after: unknown) => phone.list(after));
    ipcMain.handle(PHONE_UNPAIR_CHANNEL, (_event, id: unknown) => phone.unpair(id));
    ipcMain.handle(NEEDS_MOVE_CHANNEL, () => needsMove);
    ipcMain.handle(STATUS_CHANNEL, () => readAgentStatus(process.env, process.platform));
    const settings = createSettingsHandlers(
      { env: process.env, platform: process.platform },
      (progress) => {
        if (mainWindow !== null && !mainWindow.isDestroyed()) {
          mainWindow.webContents.send(SETTINGS_TEST_PROGRESS_CHANNEL, progress);
        }
      },
    );
    ipcMain.handle(SETTINGS_GET_CHANNEL, () => settings.get());
    ipcMain.handle(SETTINGS_SAVE_CHANNEL, (_event, input: unknown) => settings.save(input));
    ipcMain.handle(SETTINGS_TEST_CHANNEL, (_event, input: unknown) => settings.test(input));
    ipcMain.handle(SETTINGS_REMOVE_KEY_CHANNEL, () => settings.removeKey());
    // The answer's events go to the window that is open; with no window there is no one to tell.
    const chat = createChatHandlers({ env: process.env, platform: process.platform }, (event) => {
      if (mainWindow !== null && !mainWindow.isDestroyed()) {
        mainWindow.webContents.send(CHAT_EVENT_CHANNEL, event);
      }
    });
    chatHandlers = chat;
    ipcMain.handle(CHAT_LIST_CHANNEL, () => chat.list());
    ipcMain.handle(CHAT_GET_CHANNEL, (_event, conversation: unknown) => chat.get(conversation));
    ipcMain.handle(CHAT_DELETE_CHANNEL, (_event, which: unknown) => chat.remove(which));
    ipcMain.handle(CHAT_SEND_CHANNEL, (_event, input: unknown) => chat.send(input));
    ipcMain.handle(CHAT_STOP_CHANNEL, (_event, call: unknown) => chat.stop(call));
    ipcMain.handle(CHAT_STOP_ALL_CHANNEL, () => chat.stopAll());
    app.on('before-quit', chat.close);
    const dashboard = createDashboardHandlers({ env: process.env, platform: process.platform });
    ipcMain.handle(DASHBOARD_NUMBERS_CHANNEL, (_event, input: unknown) => dashboard.numbers(input));
    ipcMain.handle(DASHBOARD_SESSIONS_CHANNEL, (_event, input: unknown) =>
      dashboard.sessions(input),
    );
    ipcMain.handle(DASHBOARD_SUMMARY_CHANNEL, (_event, input: unknown) => dashboard.summary(input));
    ipcMain.handle(DASHBOARD_DOCUMENT_CHANNEL, () => dashboard.document());
    ipcMain.handle(DASHBOARD_PROJECT_CHANNEL, (_event, change: unknown) =>
      dashboard.project(change),
    );
    ipcMain.handle(DASHBOARD_FORGET_ACTIVITY_CHANNEL, (_event, activity: unknown) =>
      dashboard.forgetActivity(activity),
    );
    const memory = createMemoryHandlers({ env: process.env, platform: process.platform });
    ipcMain.handle(MEMORY_PROFILE_CHANNEL, () => memory.profile());
    ipcMain.handle(MEMORY_NODE_CHANNEL, (_event, factId: unknown) => memory.node(factId));
    ipcMain.handle(MEMORY_VERSION_CHANNEL, () => memory.version());
    ipcMain.handle(MEMORY_DELETE_CHANNEL, (_event, factId: unknown) => memory.remove(factId));
    ipcMain.handle(MEMORY_ERASE_CHANNEL, () => memory.erase());
    ipcMain.handle(MEMORY_ERASING_CHANNEL, () => memory.erasing());
    const setup = createDashboardSetupHandlers({ env: process.env, platform: process.platform });
    ipcMain.handle(SETUP_START_CHANNEL, () => setup.start());
    ipcMain.handle(SETUP_STATUS_CHANNEL, () => setup.status());
    ipcMain.handle(SETUP_CANCEL_CHANNEL, () => setup.cancel());
    // The window never opens a page itself: a link of an answer comes here, and only a web address
    // goes on to the system browser.
    const openLink = createLinkHandler((address) => shell.openExternal(address));
    ipcMain.handle(OPEN_LINK_CHANNEL, (_event, url: unknown) => openLink(url));
    // A pane of System Settings is asked for by name; the address is made here, from a fixed list.
    const openPane = createPaneHandler((address) => shell.openExternal(address));
    ipcMain.handle(OPEN_PANE_CHANNEL, (_event, pane: unknown) => openPane(pane));
    // The window never touches the clipboard itself: the main process writes plain text for it.
    const copyText = createCopyHandler((text) => {
      clipboard.writeText(text);
    });
    ipcMain.handle(COPY_TEXT_CHANNEL, (_event, text: unknown) => copyText(text));
    ipcMain.handle(SETTINGS_HARNESS_CHANNEL, (_event, harness: unknown) =>
      settings.saveHarness(harness),
    );
    ipcMain.handle(SETTINGS_CLAUDE_CODE_CHANNEL, () => settings.checkClaudeCode());
    ipcMain.handle(SETTINGS_COLLECTION_CHANNEL, (_event, input: unknown) =>
      settings.saveCollection(input),
    );
    ipcMain.handle(SETTINGS_ANSWER_CHANNEL, (_event, answer: unknown) =>
      settings.answerCollection(answer),
    );
    // The web page of the Glasshouse page is made when the page is first opened, and stays.
    const glasshouse = new Glasshouse(
      () => mainWindow,
      process.env,
      process.platform,
      process.platform === 'darwin' &&
        systemPreferences.getUserDefault(CAPTURE_USER_DEFAULT, 'boolean'),
    );
    ipcMain.handle(GLASSHOUSE_SHOW_CHANNEL, (_event, bounds: unknown) => glasshouse.show(bounds));
    ipcMain.handle(GLASSHOUSE_HIDE_CHANNEL, () => {
      glasshouse.hide();
    });
    ipcMain.handle(GLASSHOUSE_GO_CHANNEL, (_event, address: unknown) => glasshouse.go(address));
    ipcMain.handle(GLASSHOUSE_STEP_CHANNEL, (_event, step: unknown) => {
      glasshouse.step(step);
    });
    ipcMain.handle(GLASSHOUSE_SELECT_TAB_CHANNEL, (_event, id: unknown) => {
      glasshouse.selectTab(id);
    });
    ipcMain.handle(GLASSHOUSE_CLOSE_TAB_CHANNEL, (_event, id: unknown) => {
      glasshouse.closeTab(id);
    });
    // A link of a chat answer opens beside the chat; the page is made by the first link, and goes
    // when the person closes the panel.
    const linkPanel = new LinkPanel(() => mainWindow);
    ipcMain.handle(LINK_PANEL_OPEN_CHANNEL, (_event, url: unknown) => linkPanel.open(url));
    ipcMain.handle(LINK_PANEL_SHOW_CHANNEL, (_event, bounds: unknown) => linkPanel.show(bounds));
    ipcMain.handle(LINK_PANEL_HIDE_CHANNEL, () => {
      linkPanel.hide();
    });
    ipcMain.handle(LINK_PANEL_STEP_CHANNEL, (_event, step: unknown) => {
      linkPanel.step(step);
    });
    ipcMain.handle(LINK_PANEL_CLOSE_CHANNEL, () => {
      linkPanel.close();
    });
    ipcMain.handle(LINK_PANEL_GET_CHANNEL, () => linkPanel.state());
    // The handlers come first: a second launch can open a window while the dialog is up.
    if (await moveToApplications()) {
      return;
    }
    void registerAgent();
    createWindow();
    startupDone = true;

    app.on('activate', () => {
      if (!quitting && BrowserWindow.getAllWindows().length === 0) {
        createWindow();
      }
    });
  });
}

// A Chromium switch counts only before the app is ready.
applyChromiumFeatures(app.commandLine, process.platform);

// Squirrel runs the app only to create or remove shortcuts on Windows; it must not start a window.
if (started || !app.requestSingleInstanceLock()) {
  app.quit();
} else {
  startApp();
}

// The agent is its own process and keeps running when the app quits.
app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') {
    app.quit();
  }
});
