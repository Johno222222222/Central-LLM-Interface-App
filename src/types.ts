export type ProviderId =
  | "local"
  | "ollama"
  | "ollama-cloud"
  | "openai"
  | "anthropic"
  | "gemini"
  | "deepseek"
  | "openrouter";

export type Effort = "default" | "low" | "medium" | "high";
export type Appearance = "system" | "light" | "dark";
export type ThemePalette = "obsidian-amber" | "midnight-cyan" | "oled-black" | "ue5-slate";
export type ScreenId = "chat" | "create" | "benchmark" | "models" | "settings";

export interface GpuTelemetry {
  vramTotalMib: number;
  vramUsedMib: number;
  llamaVramMib: number;
  loadedModel: string;
  kvQuant: string;
  llamaRunning: boolean;
  comfyConnected: boolean;
}

export interface ChatSettings {
  temperature: number;
  topP: number;
  maxTokens: number;
  thinkBudget?: number;
  customParams: Record<string, unknown>;
  agent: boolean;
  sandbox: boolean;
  code: boolean;
  plan?: boolean;
  desktop: boolean;
  orchestrator?: boolean;
  workspace: string;
  voice: boolean;
  think: boolean;
  effort: Effort;
  tools: ToolToggles;
  personaId: string;
  agentId: string;
  kbCollectionId: string;
  autoRoute?: boolean;
}

export interface CodeProposal {
  id: string;
  path: string;
  diff: string;
  original: string;
  proposed: string;
  hunks: { oldStart: number; lines: { kind: string; text: string }[] }[];
}

export interface ToolToggles {
  webSearch: boolean;
  webFetch: boolean;
  files: boolean;
  shell: boolean;
  screenshot: boolean;
  mcp: boolean;
  comfy?: boolean;
  app: boolean;
  engine?: boolean;
  desktopControl?: boolean;
}

export interface ToolStep {
  id: string;
  name: string;
  arguments: string;
  result?: string;
  status: string;
  startedAt?: string;
  finishedAt?: string;
  preview?: string;
  children?: ToolStep[];
}

export interface McpServerConfig {
  id: string;
  name: string;
  command: string;
  args: string[];
  url?: string;
  headers?: Record<string, string>;
  env?: Record<string, string>;
  approval?: string;
  enabled: boolean;
}

export interface DiscoveredMcpServer {
  name: string;
  command: string;
  args: string[];
  url: string;
  headers?: Record<string, string>;
  env?: Record<string, string>;
  transport: string;
  source: string;
  alreadyImported: boolean;
}

export interface Project {
  id: string;
  name: string;
  description: string;
  workspace: string;
  kbCollectionId: string;
  instructions: string;
  comfySubfolder: string;
  createdAt?: string;
  updatedAt?: string;
}

export interface ScheduledTask {
  id: string;
  name: string;
  prompt: string;
  scheduleKind: "interval" | "daily" | string;
  intervalMinutes: number;
  dailyTime: string;
  provider: string;
  modelId: string;
  projectId: string;
  agentId: string;
  enabled: boolean;
  lastRunAt: string;
  lastStatus: string;
  lastOutput: string;
  lastChatId: string;
  createdAt: string;
  orchestratorMode?: boolean;
}

export interface ModelDownloadProgress {
  repo: string;
  file: string;
  downloadedBytes: number;
  totalBytes: number;
  bytesPerSec: number;
  percent: number;
  status: "downloading" | "done" | "cancelled" | "error" | string;
  message: string;
}

export interface BackupSummary {
  path: string;
  bytes: number;
  fileCount: number;
  createdAt: string;
}

export interface RestoreSummary {
  backupPath: string;
  rollbackPath: string;
  restoredWorkflows: number;
}

export interface AppSettings {
  llamaServerUrl: string;
  comfyHost: string;
  comfyPort: number;
  comfyPath: string;
  imageModelsDir: string;
  videoModelsDir: string;
  loraModelsDir: string;
  comfyModelsDir: string;
  ollamaUrl: string;
  ollamaEnabled: boolean;
  modelsDir: string;
  outputDir: string;
  appearance: Appearance;
  contextLength: number;
  gpuLayers: number;
  extraModelDirs: string[];
  approvedFolders: string[];
  mcpServers: McpServerConfig[];
  speakReplies: boolean;
  voiceAutoSend: boolean;
  sttModel: string;
  ttsVoice: string;
  micDevice: string;
  desktopStepCap: number;
  calculatorEnabled: boolean;
  weatherEnabled: boolean;
  memoryAuto: boolean;
  agentStepCap: number;
  minimizeToTray?: boolean;
  themePalette?: ThemePalette;
  globalPttEnabled?: boolean;
  globalPttHotkey?: string;
  plannerModelId?: string;
  executorModelId?: string;
  reviewerModelId?: string;
  localSubagentVramSwap?: boolean;
  orchestratorModelId?: string;
  orchestratorProvider?: string;
  defaultOrchestratorMode?: boolean;
  orchestratorStepCap?: number;
}

export interface EngineNodeStatus {
  id: string;
  label: string;
  installed: boolean;
  live: boolean;
  detail: string;
  endpoint: string;
}

export interface EngineBridgeStatus {
  comfy: EngineNodeStatus;
  blender: EngineNodeStatus;
  ue5: EngineNodeStatus;
  checkedAt: string;
}

export interface KbPreset {
  id: string;
  name: string;
  description: string;
  path: string;
  exists: boolean;
  mounted: boolean;
  collectionId: string;
  chunkCount: number;
}

export interface MountPresetResult {
  presetId: string;
  collectionId: string;
  name: string;
  filesIndexed: number;
  chunksIndexed: number;
  attachedToChat: boolean;
}

export interface NightShiftItem {
  id: string;
  title: string;
  prompt: string;
  provider: string;
  modelId: string;
  projectId: string;
  status: "queued" | "running" | "done" | "error" | "cancelled" | string;
  resultSummary: string;
  chatId: string;
  createdAt: string;
  startedAt: string;
  finishedAt: string;
}

export interface NightShiftStatus {
  running: boolean;
  activeId: string;
  queuedCount: number;
}

export interface Persona {
  id: string;
  name: string;
  prompt: string;
}

export interface AgentProfile {
  id: string;
  name: string;
  modelId: string;
  provider: string;
  prompt: string;
  tools: string[];
}

export interface MemoryFact {
  id: string;
  agentId: string;
  text: string;
  createdAt: string;
}

export interface KbCollection {
  id: string;
  name: string;
  watchedPaths?: string[];
}

export interface RuleEntry {
  id: string;
  name: string;
  scope: "global" | "project" | "glob" | string;
  projectId: string;
  globPattern: string;
  content: string;
  enabled: boolean;
  createdAt?: string;
}

export interface SkillSummary {
  id: string;
  name: string;
  description: string;
  path: string;
  source: string;
}

export interface CodeCheckpoint {
  id: string;
  path: string;
  existedBefore: boolean;
  previousContent: string;
  createdAt: string;
}

export interface PluginRow {
  id: string;
  name: string;
  kind: string;
  enabled: boolean;
  approval: string;
  detail: string;
}

export interface PlannedFile {
  from: string;
  to: string;
  bytes: number;
  kind: string;
}

export interface FolderSize {
  path: string;
  bytes: number;
}

export interface LuPreview {
  files: PlannedFile[];
  folders: FolderSize[];
}

export interface ChatSearchHit {
  chatId: string;
  title: string;
  snippet: string;
}

export interface Attachment {
  name: string;
  path: string;
  mime: string;
}

export interface ChatMessage {
  id: string;
  role: string;
  content: string;
  thinking?: string;
  attachments: Attachment[];
  createdAt: string;
  provider?: ProviderId;
  modelId?: string;
  toolSteps: ToolStep[];
  status?: string;
  stopReason?: string;
  finishedAt?: string;
  thinkingStartedAt?: string;
  thinkingFinishedAt?: string;
  planMode?: boolean;
  planState?: string;
  ttftMs?: number;
  genTps?: number;
  branchIndex?: number;
  branchCount?: number;
}

export interface ChatSummary {
  id: string;
  title: string;
  createdAt: string;
  updatedAt: string;
  modelId: string;
  provider: ProviderId;
  contextUsed: number;
  contextLimit: number;
  projectId?: string;
}

export interface Chat extends ChatSummary {
  messages: ChatMessage[];
  settings: ChatSettings;
}

export interface CatalogModel {
  id: string;
  name: string;
  provider: ProviderId;
  family: string;
  contextLimit: number;
  installed: boolean;
  path?: string | null;
  loaded: boolean;
  keySaved: boolean;
  sourceLabel?: string;
  contextMax?: number;
  contextAuto?: number;
  mmprojPath?: string | null;
  sizeBytes?: number;
  tags?: string[];
  chatCapable?: boolean;
  kvQuant?: string;
  contextQ8Max?: number;
  pinned?: boolean;
  displayName?: string;
}

export interface HfCacheRepo {
  name: string;
  bytes: number;
}

export interface HfCacheView {
  path: string;
  bytes: number;
  repos: HfCacheRepo[];
}

export interface BenchResult {
  id: string;
  createdAt: string;
  batchId: string;
  provider: string;
  modelId: string;
  modelName: string;
  task: string;
  status: string;
  loadMs: number;
  ttftMs: number;
  promptTokens: number;
  completionTokens: number;
  promptTps: number;
  genTps: number;
  vramMib: number;
  toolOk?: boolean | null;
  error: string;
}

export interface BenchWinner {
  task: string;
  provider: string;
  modelId: string;
  modelName: string;
  genTps: number;
  toolOk?: boolean | null;
}

export interface BenchBoard {
  winners: BenchWinner[];
  summaries: string[];
}

export interface BenchStatus {
  running: boolean;
  label: string;
}

export type CreateKind = "image" | "video" | "music" | "3d";

export interface WorkflowInput {
  nodeId: string;
  name: string;
  kind: string;
  label: string;
  defaultValue: unknown;
  min?: number | null;
  max?: number | null;
  options: string[];
  advanced?: boolean;
  targets?: { nodeId: string; name: string }[];
}

export interface WorkflowOutput {
  nodeId: string;
  kind: string;
}

export interface StoredWorkflow {
  id: string;
  name: string;
  format: string;
  kind: CreateKind | string;
  subMode?: string;
  tags: string[];
  inputs: WorkflowInput[];
  outputs: WorkflowOutput[];
  missingNodes: string[];
  missingFiles?: string[];
  graphPath: string;
  createdAt: string;
}

export interface CreateOutput {
  filename: string;
  kind: string;
  path: string;
  subfolder?: string;
  folderType?: string;
  nodeId?: string;
  classType?: string;
  preview?: boolean;
}

export interface LibraryItem {
  path: string;
  filename: string;
  kind: string;
  modified: string;
}

export interface CreateRun {
  id: string;
  workflowId: string;
  status: string;
  error: string;
  outputs: CreateOutput[];
  createdAt: string;
}

export interface ComfyStatus {
  connected: boolean;
  detail: string;
  nodeCount: number;
  inputDir?: string;
  outputDir?: string;
}

export interface CreateProgress {
  runId: string;
  status: string;
  value: number;
  max: number;
  node: string;
  message: string;
  previewUrl?: string;
}

export interface ProviderStatus {
  provider: ProviderId;
  saved: boolean;
}

export interface RuntimeStatus {
  mode: "bundled" | "custom";
  url: string;
  running: boolean;
  binaryFound: boolean;
  binaryPath?: string | null;
  detail: string;
}

export interface ChatDelta {
  chatId: string;
  messageId: string;
  text: string;
  thinking: string;
}

export interface ChatDone {
  chatId: string;
  messageId: string;
  text: string;
  thinking: string;
  contextUsed: number;
  contextLimit: number;
  error?: string | null;
  cancelled: boolean;
  title: string;
  status?: string;
  stopReason?: string;
  finishedAt?: string;
  thinkingStartedAt?: string;
  thinkingFinishedAt?: string;
  ttftMs?: number;
  genTps?: number;
}

export interface StreamResetNotice {
  chatId: string;
  messageId: string;
  contextLimit: number;
  note: string;
}

export interface SmartContextUpgradeNotice {
  chatId: string;
  modelId: string;
  fromContext: number;
  nextContext: number;
  kvQuant: string;
  note: string;
}

export interface ContextLimitNotice {
  chatId: string;
  messageId: string;
  modelId: string;
  contextLimit: number;
  kvQuant: string;
  vramMib: number;
  modelMax: number;
  reason: string;
}

export interface ContinuedChatStarted {
  chat: Chat;
  started?: SendStarted | null;
}

export interface SendStarted {
  user: ChatMessage;
  assistant: ChatMessage;
  title: string;
}

export interface WeightFile {
  kind: "image" | "video" | "lora" | string;
  name: string;
  path: string;
  sizeBytes: number;
}

export interface HfFile {
  name: string;
  sizeBytes: number;
  quant: string;
  vision: boolean;
}

export interface HfRepo {
  id: string;
  downloads: number;
  pipeline: string;
  categories: string[];
  files: HfFile[];
  defaultFile: string;
}

export const PROVIDERS: { id: ProviderId; label: string; hint: string }[] = [
  { id: "ollama-cloud", label: "Ollama Cloud", hint: "ollama.com · key stays in Windows Credential Manager" },
  { id: "openai", label: "OpenAI", hint: "api.openai.com" },
  { id: "anthropic", label: "Anthropic", hint: "api.anthropic.com" },
  { id: "gemini", label: "Gemini", hint: "Google AI Studio" },
  { id: "deepseek", label: "DeepSeek", hint: "api.deepseek.com" },
  { id: "openrouter", label: "OpenRouter", hint: "Catch-all for other hosted models" },
];

export const NAV: { id: ScreenId; label: string; soon?: boolean }[] = [
  { id: "chat", label: "Chat" },
  { id: "create", label: "Create" },
  { id: "benchmark", label: "Benchmark" },
  { id: "models", label: "Models" },
  { id: "settings", label: "Settings" },
];

export function defaultChatSettings(): ChatSettings {
  return {
    temperature: 0.7,
    topP: 0.95,
    maxTokens: 4096,
    customParams: {},
    agent: false,
    sandbox: false,
    code: false,
    plan: false,
    desktop: false,
    orchestrator: false,
    workspace: "",
    voice: false,
    think: false,
    effort: "default",
    tools: {
      webSearch: false,
      webFetch: false,
      files: false,
      shell: false,
      screenshot: false,
      mcp: false,
      comfy: true,
      app: true,
      engine: true,
      desktopControl: false,
    },
    personaId: "",
    agentId: "",
    kbCollectionId: "",
    autoRoute: false,
  };
}

export const TOOL_TOGGLES: { key: keyof ToolToggles; label: string; hint: string }[] = [
  { key: "webSearch", label: "Web search", hint: "Needs a Brave Search key" },
  { key: "webFetch", label: "Web fetch & download", hint: "Fetch public pages & download files" },
  { key: "files", label: "Files", hint: "Read & write files in approved folders" },
  { key: "shell", label: "Shell", hint: "Run commands (auto in Orchestrator; destructive OS guard active)" },
  { key: "desktopControl", label: "Computer Use", hint: "Hybrid Windows UI Automation + screenshot grid mouse & keyboard" },
  { key: "screenshot", label: "Screenshot", hint: "Capture the primary screen" },
  { key: "comfy", label: "ComfyUI", hint: "Run workflows inline with 12 GB VRAM swap" },
  { key: "engine", label: "Engine Bridge", hint: "Local Asset Vault, headless Blender 5.3 FBX, UE 5.8 UBT/logs" },
  { key: "mcp", label: "MCP", hint: "Servers from Settings" },
  { key: "app", label: "App", hint: "Read this app. Changes ask first" },
];
