import { contextBridge, ipcRenderer } from 'electron';
import type { IpcRendererEvent } from 'electron';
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
import type { ModelTestResult, SettingsResult, TestProgress } from './agent-settings';
import type { ClaudeCodeCheck } from './claude-code-protocol';
import {
  DASHBOARD_DOCUMENT_CHANNEL,
  DASHBOARD_NUMBERS_CHANNEL,
  DASHBOARD_FORGET_ACTIVITY_CHANNEL,
  DASHBOARD_PROJECT_CHANNEL,
  DASHBOARD_SESSIONS_CHANNEL,
  DASHBOARD_SUMMARY_CHANNEL,
} from './dashboard-protocol';
import type {
  DashboardResult,
  DocumentResult,
  ForgetActivityResult,
  SessionsResult,
  SummaryResult,
} from './dashboard-protocol';
import {
  SETUP_CANCEL_CHANNEL,
  SETUP_START_CHANNEL,
  SETUP_STATUS_CHANNEL,
} from './dashboard-setup-protocol';
import type { SetupResult } from './dashboard-setup-protocol';
import { COPY_TEXT_CHANNEL, OPEN_LINK_CHANNEL, OPEN_PANE_CHANNEL } from './external';
import {
  GLASSHOUSE_CLOSE_TAB_CHANNEL,
  GLASSHOUSE_GO_CHANNEL,
  GLASSHOUSE_HIDE_CHANNEL,
  GLASSHOUSE_SELECT_TAB_CHANNEL,
  GLASSHOUSE_SHOW_CHANNEL,
  GLASSHOUSE_STATE_CHANNEL,
  GLASSHOUSE_STEP_CHANNEL,
} from './glasshouse';
import type { Bounds, GlasshouseState, GoResult } from './glasshouse';
import {
  LINK_PANEL_CLOSE_CHANNEL,
  LINK_PANEL_GET_CHANNEL,
  LINK_PANEL_HIDE_CHANNEL,
  LINK_PANEL_OPEN_CHANNEL,
  LINK_PANEL_SHOW_CHANNEL,
  LINK_PANEL_STATE_CHANNEL,
  LINK_PANEL_STEP_CHANNEL,
} from './link-panel';
import type { LinkPanelState } from './link-panel';
import {
  MEMORY_DELETE_CHANNEL,
  MEMORY_ERASE_CHANNEL,
  MEMORY_ERASING_CHANNEL,
  MEMORY_NODE_CHANNEL,
  MEMORY_PROFILE_CHANNEL,
  MEMORY_VERSION_CHANNEL,
} from './memory-protocol';
import type {
  EraseResult,
  ErasingResult,
  FactDeleteResult,
  NodeResult,
  ProfileResult,
  VersionResult,
} from './memory-protocol';
import { NEEDS_MOVE_CHANNEL, STATUS_CHANNEL } from './agent-status';
import type { AgentStatus, ConstructAgentApi } from './agent-status';
import {
  PHONE_OPEN_CHANNEL,
  PHONE_CLOSE_CHANNEL,
  PHONE_LIST_CHANNEL,
  PHONE_STATUS_CHANNEL,
  PHONE_UNPAIR_CHANNEL,
} from './phone-protocol';
import type {
  PairingResult,
  PairingStatus,
  PhoneActionResult,
  PhonesResult,
} from './phone-protocol';
import {
  CHAT_DELETE_CHANNEL,
  CHAT_EVENT_CHANNEL,
  CHAT_GET_CHANNEL,
  CHAT_LIST_CHANNEL,
  CHAT_SEND_CHANNEL,
  CHAT_STOP_ALL_CHANNEL,
  CHAT_STOP_CHANNEL,
} from './chat-protocol';
import type { ChatEvent, DeleteResult, GetResult, ListResult, SendResult } from './chat-protocol';

const api: ConstructAgentApi = {
  openPhonePairing: () => ipcRenderer.invoke(PHONE_OPEN_CHANNEL) as Promise<PairingResult>,
  closePhonePairing: () => ipcRenderer.invoke(PHONE_CLOSE_CHANNEL) as Promise<PhoneActionResult>,
  getPhonePairingStatus: () => ipcRenderer.invoke(PHONE_STATUS_CHANNEL) as Promise<PairingStatus>,
  listPhones: (after: string | null) =>
    ipcRenderer.invoke(PHONE_LIST_CHANNEL, after) as Promise<PhonesResult>,
  unpairPhone: (id) => ipcRenderer.invoke(PHONE_UNPAIR_CHANNEL, id) as Promise<PhoneActionResult>,
  getStatus: () => ipcRenderer.invoke(STATUS_CHANNEL) as Promise<AgentStatus>,
  getNeedsMove: () => ipcRenderer.invoke(NEEDS_MOVE_CHANNEL) as Promise<boolean>,
  getSettings: () => ipcRenderer.invoke(SETTINGS_GET_CHANNEL) as Promise<SettingsResult>,
  saveModel: (input) => ipcRenderer.invoke(SETTINGS_SAVE_CHANNEL, input) as Promise<SettingsResult>,
  testModel: (input) =>
    ipcRenderer.invoke(SETTINGS_TEST_CHANNEL, input) as Promise<ModelTestResult>,
  onTestProgress: (listener) => {
    // Only the progress goes through, never Electron's own event object.
    const handler = (_event: IpcRendererEvent, progress: TestProgress): void => {
      listener(progress);
    };
    ipcRenderer.on(SETTINGS_TEST_PROGRESS_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(SETTINGS_TEST_PROGRESS_CHANNEL, handler);
    };
  },
  removeKey: () => ipcRenderer.invoke(SETTINGS_REMOVE_KEY_CHANNEL) as Promise<SettingsResult>,
  listConversations: () => ipcRenderer.invoke(CHAT_LIST_CHANNEL) as Promise<ListResult>,
  getConversation: (conversation) =>
    ipcRenderer.invoke(CHAT_GET_CHANNEL, conversation) as Promise<GetResult>,
  deleteConversation: (which) =>
    ipcRenderer.invoke(CHAT_DELETE_CHANNEL, which) as Promise<DeleteResult>,
  sendMessage: (input) => ipcRenderer.invoke(CHAT_SEND_CHANNEL, input) as Promise<SendResult>,
  stopAnswer: (call) => ipcRenderer.invoke(CHAT_STOP_CHANNEL, call) as Promise<void>,
  stopAllAnswers: () => ipcRenderer.invoke(CHAT_STOP_ALL_CHANNEL) as Promise<void>,
  getDashboardNumbers: (input) =>
    ipcRenderer.invoke(DASHBOARD_NUMBERS_CHANNEL, input) as Promise<DashboardResult>,
  getDashboardDocument: () =>
    ipcRenderer.invoke(DASHBOARD_DOCUMENT_CHANNEL) as Promise<DocumentResult>,
  changeDashboardProject: (change) =>
    ipcRenderer.invoke(DASHBOARD_PROJECT_CHANNEL, change) as Promise<DocumentResult>,
  forgetDashboardActivity: (activity) =>
    ipcRenderer.invoke(
      DASHBOARD_FORGET_ACTIVITY_CHANNEL,
      activity,
    ) as Promise<ForgetActivityResult>,
  getDashboardSessions: (input) =>
    ipcRenderer.invoke(DASHBOARD_SESSIONS_CHANNEL, input) as Promise<SessionsResult>,
  getDashboardSummary: (input) =>
    ipcRenderer.invoke(DASHBOARD_SUMMARY_CHANNEL, input) as Promise<SummaryResult>,
  getMemoryProfile: () => ipcRenderer.invoke(MEMORY_PROFILE_CHANNEL) as Promise<ProfileResult>,
  getMemoryNode: (factId: string) =>
    ipcRenderer.invoke(MEMORY_NODE_CHANNEL, factId) as Promise<NodeResult>,
  getMemoryVersion: () => ipcRenderer.invoke(MEMORY_VERSION_CHANNEL) as Promise<VersionResult>,
  deleteMemoryFact: (factId: string) =>
    ipcRenderer.invoke(MEMORY_DELETE_CHANNEL, factId) as Promise<FactDeleteResult>,
  eraseEverything: () => ipcRenderer.invoke(MEMORY_ERASE_CHANNEL) as Promise<EraseResult>,
  getErasing: () => ipcRenderer.invoke(MEMORY_ERASING_CHANNEL) as Promise<ErasingResult>,
  startDashboardSetup: () => ipcRenderer.invoke(SETUP_START_CHANNEL) as Promise<SetupResult>,
  getDashboardSetup: () => ipcRenderer.invoke(SETUP_STATUS_CHANNEL) as Promise<SetupResult>,
  cancelDashboardSetup: () => ipcRenderer.invoke(SETUP_CANCEL_CHANNEL) as Promise<SetupResult>,
  openLink: (url) => ipcRenderer.invoke(OPEN_LINK_CHANNEL, url) as Promise<boolean>,
  openPane: (pane) => ipcRenderer.invoke(OPEN_PANE_CHANNEL, pane) as Promise<boolean>,
  copyText: (text) => ipcRenderer.invoke(COPY_TEXT_CHANNEL, text) as Promise<boolean>,
  showGlasshouse: (bounds: Bounds) =>
    ipcRenderer.invoke(GLASSHOUSE_SHOW_CHANNEL, bounds) as Promise<GlasshouseState>,
  hideGlasshouse: () => ipcRenderer.invoke(GLASSHOUSE_HIDE_CHANNEL) as Promise<void>,
  goGlasshouse: (address: string) =>
    ipcRenderer.invoke(GLASSHOUSE_GO_CHANNEL, address) as Promise<GoResult>,
  stepGlasshouse: (step) => ipcRenderer.invoke(GLASSHOUSE_STEP_CHANNEL, step) as Promise<void>,
  selectGlasshouseTab: (id) =>
    ipcRenderer.invoke(GLASSHOUSE_SELECT_TAB_CHANNEL, id) as Promise<void>,
  closeGlasshouseTab: (id) => ipcRenderer.invoke(GLASSHOUSE_CLOSE_TAB_CHANNEL, id) as Promise<void>,
  onGlasshouseState: (listener) => {
    // Only the state goes through, never Electron's own event object.
    const handler = (_event: IpcRendererEvent, state: GlasshouseState): void => {
      listener(state);
    };
    ipcRenderer.on(GLASSHOUSE_STATE_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(GLASSHOUSE_STATE_CHANNEL, handler);
    };
  },
  openInPanel: (url) => ipcRenderer.invoke(LINK_PANEL_OPEN_CHANNEL, url) as Promise<boolean>,
  showLinkPanel: (bounds: Bounds) =>
    ipcRenderer.invoke(LINK_PANEL_SHOW_CHANNEL, bounds) as Promise<LinkPanelState>,
  hideLinkPanel: () => ipcRenderer.invoke(LINK_PANEL_HIDE_CHANNEL) as Promise<void>,
  stepLinkPanel: (step) => ipcRenderer.invoke(LINK_PANEL_STEP_CHANNEL, step) as Promise<void>,
  closeLinkPanel: () => ipcRenderer.invoke(LINK_PANEL_CLOSE_CHANNEL) as Promise<void>,
  getLinkPanel: () => ipcRenderer.invoke(LINK_PANEL_GET_CHANNEL) as Promise<LinkPanelState>,
  onLinkPanelState: (listener) => {
    // Only the state goes through, never Electron's own event object.
    const handler = (_event: IpcRendererEvent, state: LinkPanelState): void => {
      listener(state);
    };
    ipcRenderer.on(LINK_PANEL_STATE_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(LINK_PANEL_STATE_CHANNEL, handler);
    };
  },
  onChatEvent: (listener) => {
    // Only the event goes through, never Electron's own event object.
    const handler = (_event: IpcRendererEvent, chatEvent: ChatEvent): void => {
      listener(chatEvent);
    };
    ipcRenderer.on(CHAT_EVENT_CHANNEL, handler);
    return () => {
      ipcRenderer.removeListener(CHAT_EVENT_CHANNEL, handler);
    };
  },
  saveHarness: (harness) =>
    ipcRenderer.invoke(SETTINGS_HARNESS_CHANNEL, harness) as Promise<SettingsResult>,
  checkClaudeCode: () =>
    ipcRenderer.invoke(SETTINGS_CLAUDE_CODE_CHANNEL) as Promise<ClaudeCodeCheck>,
  saveCollection: (input) =>
    ipcRenderer.invoke(SETTINGS_COLLECTION_CHANNEL, input) as Promise<SettingsResult>,
  answerCollection: (answer) =>
    ipcRenderer.invoke(SETTINGS_ANSWER_CHANNEL, answer) as Promise<SettingsResult>,
};

contextBridge.exposeInMainWorld('constructAgent', api);
