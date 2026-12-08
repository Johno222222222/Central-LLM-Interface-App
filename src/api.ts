import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { estimateTokens } from "./lib/chatText";
import {
  previewAgents,
  previewCollections,
  previewMemories,
  previewMove,
  previewPersonas,
  previewPlugins,
  previewSearch,
  viewChat,
} from "./lib/studioPreview";
import {
  defaultChatSettings,
  type AppSettings,
  type Attachment,
  type CatalogModel,
  type Chat,
  type ChatDelta,
  type ChatDone,
  type ChatMessage,
  type ChatSettings,
  type CodeProposal,
  type CodeCheckpoint,
  type RuleEntry,
  type SkillSummary,
  type ChatSummary,
  type ScreenId,
  type ProviderId,
  type ProviderStatus,
  type ComfyStatus,
  type CreateProgress,
  type CreateRun,
  type LibraryItem,
  type RuntimeStatus,
  type SendStarted,
  type StoredWorkflow,
  type ToolStep,
  type HfRepo,
  type WeightFile,
  type BenchBoard,
  type BenchResult,
  type BenchStatus,
  type Persona,
  type AgentProfile,
  type MemoryFact,
  type KbCollection,
  type PluginRow,
  type LuPreview,
  type ChatSearchHit,
  type DiscoveredMcpServer,
  type McpServerConfig,
  type Project,
  type ScheduledTask,
  type ModelDownloadProgress,
  type BackupSummary,
  type RestoreSummary,
  type ContextLimitNotice,
  type SmartContextUpgradeNotice,
  type StreamResetNotice,
  type ContinuedChatStarted,
  type GpuTelemetry,
  type EngineBridgeStatus,
  type KbPreset,
  type MountPresetResult,
  type NightShiftItem,
  type NightShiftStatus,
} from "./types";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

type Listener = {
  onDelta: (event: ChatDelta) => void;
  onDone: (event: ChatDone) => void;
  onToolStep?: (event: { chatId: string; messageId: string; step: ToolStep }) => void;
  onApproval?: (event: { callId: string }) => void;
  onStreamReset?: (event: StreamResetNotice) => void;
  onSmartContextUpgrade?: (event: SmartContextUpgradeNotice) => void;
  onContextLimitReached?: (event: ContextLimitNotice) => void;
};

const listeners = new Set<Listener>();

export async function subscribe(listener: Listener): Promise<() => void> {
  if (!isTauri()) {
    listeners.add(listener);
    return () => listeners.delete(listener);
  }
  const unDelta: UnlistenFn = await listen<ChatDelta>("chat-delta", (event) => {
    listener.onDelta(event.payload);
  });
  const unDone: UnlistenFn = await listen<ChatDone>("chat-done", (event) => {
    listener.onDone(event.payload);
  });
  const unStep: UnlistenFn = await listen<{ chatId: string; messageId: string; step: ToolStep }>(
    "tool-step",
    (event) => listener.onToolStep?.(event.payload),
  );
  const unApproval: UnlistenFn = await listen<{ callId: string }>("tool-approval", (event) => {
    listener.onApproval?.(event.payload);
  });
  const unReset: UnlistenFn = await listen<StreamResetNotice>("chat-stream-reset", (event) => {
    listener.onStreamReset?.(event.payload);
  });
  const unUpgrade: UnlistenFn = await listen<SmartContextUpgradeNotice>(
    "smart-context-upgraded",
    (event) => listener.onSmartContextUpgrade?.(event.payload),
  );
  const unLimit: UnlistenFn = await listen<ContextLimitNotice>(
    "context-limit-reached",
    (event) => listener.onContextLimitReached?.(event.payload),
  );
  return () => {
    unDelta();
    unDone();
    unStep();
    unApproval();
    unReset();
    unUpgrade();
    unLimit();
  };
}

export const api = {
  getSettings,
  saveSettings,
  providerStatus,
  saveProviderKey,
  clearProviderKey,
  testProvider,
  runtimeStatus,
  restartRuntime,
  setModelsDir,
  listModels,
  toggleModelPin,
  setModelDisplayName,
  gpuTelemetry,
  refreshHosted,
  unloadAll,
  listChats,
  getChat,
  createChat,
  deleteChat,
  updateChatModel,
  updateChatSettings,
  setMessagePlanState,
  stageAttachment,
  stageAttachmentBytes,
  sendMessage,
  editMessage,
  regenerateMessage,
  switchMessageBranch,
  branchChat,
  saveFeedback,
  exportFeedback,
  setModelContext,
  summarizeAndContinueChat,
  stopGeneration,
  setUiState,
  resolveToolApproval,
  stopDesktop,
  detectLuFolder,
  webSearchStatus,
  saveWebSearchKey,
  clearWebSearchKey,
  testWebSearch,
  comfyStatus,
  importWorkflow,
  listWorkflows,
  deleteWorkflow,
  setWorkflowTags,
  setWorkflowSubMode,
  listCreateRuns,
  runWorkflow,
  cancelCreateRun,
  installNodePack,
  previewFile,
  previewMedia,
  openInEditor,
  revealInFolder,
  createDebugLog,
  listLibrary,
  deleteLibraryFile,
  listVoices,
  transcribeWav,
  speakText,
  importWorkflowFolder,
  moveWorkflow,
  listWeightFiles,
  searchHub,
  hubModel,
  downloadModel,
  cancelModelDownload,
  deleteOllamaModel,
  deleteLocalModel,
  listHfCache,
  listBenchmarkResults,
  benchmarkBoard,
  benchmarkStatus,
  startBenchmark,
  cancelBenchmark,
  clearBenchmarkResults,
  listCodeTree,
  readCodeFile,
  proposeCodeBlockApply,
  listCodeEdits,
  resolveCodeEdit,
  listCodeCheckpoints,
  undoLastCodeEdit,
  listPlugins,
  discoverLocalMcpServers,
  importLocalMcpServers,
  listProjects,
  saveProject,
  deleteProject,
  setChatProject,
  listSchedules,
  saveSchedule,
  deleteSchedule,
  runScheduleNow,
  createBackup,
  restoreBackup,
  listPersonas,
  savePersona,
  deletePersona,
  listAgents,
  saveAgent,
  deleteAgent,
  listMemories,
  saveMemory,
  deleteMemory,
  searchChats,
  listCollections,
  saveCollection,
  deleteCollection,
  indexKnowledge,
  addWatchedKbFolder,
  listRules,
  saveRule,
  deleteRule,
  listDiscoveredSkills,
  learnRule,
  engineBridgeStatus,
  listKbPresets,
  mountKbPreset,
  listNightShift,
  enqueueNightShift,
  deleteNightShift,
  clearFinishedNightShift,
  nightShiftStatus,
  runNightShiftNow,
  stopNightShift,
  previewLuMove,
  moveLuModels,
  deleteLuFolders,
};

const studioMemory = previewMemories.map((fact) => ({ ...fact }));
const studioPersonas = previewPersonas.map((persona) => ({ ...persona }));
const studioAgents = previewAgents.map((agent) => ({ ...agent }));
const studioCollections = previewCollections.map((collection) => ({ ...collection }));
const studioProjects: Project[] = [];
const studioSchedules: ScheduledTask[] = [];
const studioNightShift: NightShiftItem[] = [
  {
    id: "preview-ns-1",
    title: "Audit GASPALS UE 5.8 logs & GAS attributes",
    prompt: "Inspect GASPALS-1.3 Saved/Logs for warnings or compile errors and summarize next steps.",
    provider: "local",
    modelId: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
    projectId: "",
    status: "queued",
    resultSummary: "",
    chatId: "",
    createdAt: "2026-12-02T03:00:00.000Z",
    startedAt: "",
    finishedAt: "",
  },
];
const studioKbPresets: KbPreset[] = [
  {
    id: "johno-fps-notes",
    name: "JOHNO FPS Notes & Planning",
    description: "GDDs, poly-count guides, and optimization notes",
    path: "D:\\JOHNO FPS VIDEO GAME PROJECT\\GAME NOTES & PLANNING",
    exists: true,
    mounted: true,
    collectionId: "preset-johno-fps-notes",
    chunkCount: 42,
  },
  {
    id: "rpg-backup-rules",
    name: "RPG Logic & Architecture Rules",
    description: "Core RPG systems, rules, and design documentation",
    path: "D:\\RPG GAME - BACKUP LOGIC AND RULES",
    exists: true,
    mounted: false,
    collectionId: "",
    chunkCount: 0,
  },
  {
    id: "blender-kb",
    name: "Blender 5.3 Knowledge Base",
    description: "Blender 5.3 Python API examples and RST docs (up to 200 files)",
    path: "C:\\Users\\borna\\agent-workspace\\BLENDER-knowledge-base",
    exists: true,
    mounted: false,
    collectionId: "",
    chunkCount: 0,
  },
  {
    id: "ue5-kb",
    name: "UE 5.8 Knowledge Base",
    description: "Unreal Engine 5 offline docs & C++ headers (up to 200 files)",
    path: "C:\\Users\\borna\\agent-workspace\\UE5-knowledge-base",
    exists: true,
    mounted: false,
    collectionId: "",
    chunkCount: 0,
  },
];
let previewNightShiftRunning = false;
const studioRules: RuleEntry[] = [
  {
    id: "preview-rule-1",
    name: "UE5 5.8 GAS Safety",
    scope: "glob",
    projectId: "",
    globPattern: "*.cpp, *.h",
    content: "Always null-check UAbilitySystemComponent and use GameplayTags via RequestGameplayTag.",
    enabled: true,
    createdAt: "2026-12-01T12:00:00.000Z",
  },
];

async function switchMessageBranch(chatId: string, messageId: string, delta: number): Promise<Chat> {
  if (!isTauri()) {
    void messageId;
    void delta;
    return structuredClone(mustChat(chatId));
  }
  return invoke("switch_message_branch", { chatId, messageId, delta });
}

async function listCodeCheckpoints(chatId: string): Promise<CodeCheckpoint[]> {
  if (!isTauri()) return [];
  return invoke("list_code_checkpoints", { chatId });
}

async function undoLastCodeEdit(chatId: string): Promise<string> {
  if (!isTauri()) return "Restored preview file from shadow checkpoint.";
  return invoke("undo_last_code_edit", { chatId });
}

async function listRules(): Promise<RuleEntry[]> {
  if (!isTauri()) return studioRules.map((r) => ({ ...r }));
  return invoke("list_rules");
}

async function saveRule(rule: RuleEntry): Promise<RuleEntry> {
  if (!isTauri()) {
    const next = { ...rule, id: rule.id || crypto.randomUUID(), createdAt: rule.createdAt || new Date().toISOString() };
    const idx = studioRules.findIndex((r) => r.id === next.id);
    if (idx >= 0) studioRules[idx] = next;
    else studioRules.push(next);
    return next;
  }
  return invoke("save_rule", { rule });
}

async function deleteRule(id: string): Promise<void> {
  if (!isTauri()) {
    const idx = studioRules.findIndex((r) => r.id === id);
    if (idx >= 0) studioRules.splice(idx, 1);
    return;
  }
  await invoke("delete_rule", { id });
}

async function listDiscoveredSkills(workspace?: string): Promise<SkillSummary[]> {
  if (!isTauri()) {
    void workspace;
    return [
      {
        id: "Antigravity:unreal-58-cpp-gas-blueprint",
        name: "unreal-58-cpp-gas-blueprint",
        description: "Guides Unreal Engine 5.8 C++ UBT compilation, GAS AttributeSets, GameplayTags, and Blueprint wiring.",
        path: "C:\\Users\\borna\\.gemini\\config\\skills\\unreal-58-cpp-gas-blueprint\\SKILL.md",
        source: "Antigravity",
      },
      {
        id: "Antigravity:unreal-58-mcp-worldbuilding",
        name: "unreal-58-mcp-worldbuilding",
        description: "Guides UE 5.8 worldbuilding, Blender 5.3 FBX export/import, and look-dev via unreal-mcp.",
        path: "C:\\Users\\borna\\.gemini\\config\\skills\\unreal-58-mcp-worldbuilding\\SKILL.md",
        source: "Antigravity",
      },
    ];
  }
  return invoke("list_discovered_skills", { workspace: workspace || null });
}

async function learnRule(chatId: string, text: string, scope?: string): Promise<RuleEntry> {
  if (!isTauri()) {
    const rule: RuleEntry = {
      id: crypto.randomUUID(),
      name: text.slice(0, 42),
      scope: scope || "global",
      projectId: "",
      globPattern: "",
      content: text,
      enabled: true,
      createdAt: new Date().toISOString(),
    };
    studioRules.push(rule);
    return rule;
  }
  return invoke("learn_rule", { chatId, text, scope: scope || null });
}

async function addWatchedKbFolder(collectionId: string, folderPath: string): Promise<number> {
  if (!isTauri()) {
    const col = studioCollections.find((c) => c.id === collectionId);
    if (col) {
      col.watchedPaths = [...(col.watchedPaths ?? []), folderPath];
    }
    return 12;
  }
  return invoke("add_watched_kb_folder", { collectionId, folderPath });
}

async function discoverLocalMcpServers(): Promise<DiscoveredMcpServer[]> {
  if (!isTauri()) {
    return [
      {
        name: "blender-mcp",
        command: "uvx.exe",
        args: ["blender-mcp"],
        url: "",
        transport: "stdio",
        source: "mcp_config.json",
        alreadyImported: false,
      },
      {
        name: "unreal-mcp",
        command: "",
        args: [],
        url: "http://127.0.0.1:8000/mcp",
        transport: "http",
        source: "mcp_config.json",
        alreadyImported: false,
      },
    ];
  }
  return invoke("discover_local_mcp_servers");
}

async function importLocalMcpServers(servers: McpServerConfig[]): Promise<AppSettings> {
  if (!isTauri()) {
    for (const incoming of servers) {
      const idx = preview.settings.mcpServers.findIndex(
        (item) => item.name.toLowerCase() === incoming.name.toLowerCase(),
      );
      if (idx >= 0) preview.settings.mcpServers[idx] = incoming;
      else preview.settings.mcpServers.push(incoming);
    }
    return structuredClone(preview.settings);
  }
  return invoke("import_local_mcp_servers", { servers });
}

async function listProjects(): Promise<Project[]> {
  if (!isTauri()) return studioProjects.map((project) => ({ ...project }));
  return invoke("list_projects");
}

async function saveProject(project: Project): Promise<Project> {
  if (!isTauri()) {
    const next = { ...project, id: project.id || crypto.randomUUID(), updatedAt: new Date().toISOString() };
    const idx = studioProjects.findIndex((item) => item.id === next.id);
    if (idx >= 0) studioProjects[idx] = next;
    else studioProjects.unshift(next);
    return next;
  }
  return invoke("save_project", { project });
}

async function deleteProject(id: string): Promise<void> {
  if (!isTauri()) {
    const idx = studioProjects.findIndex((item) => item.id === id);
    if (idx >= 0) studioProjects.splice(idx, 1);
    for (const c of preview.chats) {
      if (c.projectId === id) c.projectId = "";
    }
    return;
  }
  await invoke("delete_project", { id });
}

async function setChatProject(chatId: string, projectId: string): Promise<Chat> {
  if (!isTauri()) {
    const chat = mustChat(chatId);
    chat.projectId = projectId;
    return structuredClone(chat);
  }
  return invoke("set_chat_project", { chatId, projectId });
}

async function listSchedules(): Promise<ScheduledTask[]> {
  if (!isTauri()) return studioSchedules.map((task) => ({ ...task }));
  return invoke("list_schedules");
}

async function saveSchedule(task: ScheduledTask): Promise<ScheduledTask> {
  if (!isTauri()) {
    const next = { ...task, id: task.id || crypto.randomUUID(), createdAt: task.createdAt || new Date().toISOString() };
    const idx = studioSchedules.findIndex((item) => item.id === next.id);
    if (idx >= 0) studioSchedules[idx] = next;
    else studioSchedules.push(next);
    return next;
  }
  return invoke("save_schedule", { task });
}

async function deleteSchedule(id: string): Promise<void> {
  if (!isTauri()) {
    const idx = studioSchedules.findIndex((item) => item.id === id);
    if (idx >= 0) studioSchedules.splice(idx, 1);
    return;
  }
  await invoke("delete_schedule", { id });
}

async function runScheduleNow(id: string): Promise<ScheduledTask> {
  if (!isTauri()) {
    const found = studioSchedules.find((item) => item.id === id);
    if (!found) throw new Error("Schedule not found.");
    found.lastRunAt = new Date().toISOString();
    found.lastStatus = "done";
    found.lastOutput = "Preview run complete.";
    return { ...found };
  }
  return invoke("run_schedule_now", { id });
}

async function createBackup(path: string): Promise<BackupSummary> {
  if (!isTauri()) {
    return { path, bytes: 4096, fileCount: 2, createdAt: new Date().toISOString() };
  }
  return invoke("create_backup", { path });
}

async function restoreBackup(path: string): Promise<RestoreSummary> {
  if (!isTauri()) {
    return { backupPath: path, rollbackPath: "studio.db.bak", restoredWorkflows: 0 };
  }
  return invoke("restore_backup", { path });
}

async function cancelModelDownload(): Promise<void> {
  if (!isTauri()) return;
  await invoke("cancel_model_download");
}

export async function onModelDownloadProgress(
  handler: (progress: ModelDownloadProgress) => void,
): Promise<() => void> {
  if (!isTauri()) return () => {};
  return listen<ModelDownloadProgress>("model-download-progress", (event) => handler(event.payload));
}

export async function onScheduleUpdated(handler: () => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  return listen("schedule-updated", () => handler());
}

async function listPlugins(): Promise<PluginRow[]> {
  if (!isTauri()) {
    const saved = preview.settings.mcpServers.map((server) => ({
      id: server.id,
      name: server.name,
      kind: "mcp",
      enabled: server.enabled,
      approval: "Each call when a tool writes, deletes, or runs a command",
      detail: `${server.command} ${server.args.join(" ")}`.trim(),
    }));
    const builtin = previewPlugins
      .filter((row) => row.kind !== "mcp")
      .map((row) => {
        if (row.id === "calculator") return { ...row, enabled: preview.settings.calculatorEnabled };
        if (row.id === "weather") return { ...row, enabled: preview.settings.weatherEnabled };
        return row;
      });
    const extra = preview.settings.mcpServers.length > 0 ? saved : previewPlugins.filter((row) => row.kind === "mcp");
    return [...builtin, ...extra];
  }
  return invoke("list_plugins");
}

async function listPersonas(): Promise<Persona[]> {
  if (!isTauri()) return studioPersonas.map((persona) => ({ ...persona }));
  return invoke("list_personas");
}

async function savePersona(persona: Persona): Promise<Persona> {
  if (!isTauri()) {
    const next = { ...persona, id: persona.id || crypto.randomUUID() };
    const index = studioPersonas.findIndex((item) => item.id === next.id);
    if (index >= 0) studioPersonas[index] = next;
    else studioPersonas.push(next);
    return next;
  }
  return invoke("save_persona", { persona });
}

async function deletePersona(id: string): Promise<void> {
  if (!isTauri()) {
    const index = studioPersonas.findIndex((item) => item.id === id);
    if (index >= 0) studioPersonas.splice(index, 1);
    return;
  }
  await invoke("delete_persona", { id });
}

async function listAgents(): Promise<AgentProfile[]> {
  if (!isTauri()) return studioAgents.map((agent) => ({ ...agent, tools: [...agent.tools] }));
  return invoke("list_agents");
}

async function saveAgent(agent: AgentProfile): Promise<AgentProfile> {
  if (!isTauri()) {
    const next = { ...agent, id: agent.id || crypto.randomUUID(), tools: [...agent.tools] };
    const index = studioAgents.findIndex((item) => item.id === next.id);
    if (index >= 0) studioAgents[index] = next;
    else studioAgents.push(next);
    if (typeof window !== "undefined") {
      window.dispatchEvent(new CustomEvent("cllm-models-changed"));
    }
    return next;
  }
  return invoke("save_agent", { agent });
}

async function deleteAgent(id: string): Promise<void> {
  if (!isTauri()) {
    const index = studioAgents.findIndex((item) => item.id === id);
    if (index >= 0) studioAgents.splice(index, 1);
    if (typeof window !== "undefined") {
      window.dispatchEvent(new CustomEvent("cllm-models-changed"));
    }
    return;
  }
  await invoke("delete_agent", { id });
}

async function listMemories(agentId = ""): Promise<MemoryFact[]> {
  if (!isTauri()) return studioMemory.filter((fact) => fact.agentId === agentId).map((fact) => ({ ...fact }));
  return invoke("list_memories", { agentId });
}

async function saveMemory(fact: MemoryFact): Promise<MemoryFact> {
  if (!isTauri()) {
    const next = { ...fact, id: fact.id || crypto.randomUUID(), createdAt: fact.createdAt || new Date().toISOString() };
    const index = studioMemory.findIndex((item) => item.id === next.id);
    if (index >= 0) studioMemory[index] = next;
    else studioMemory.push(next);
    return next;
  }
  return invoke("save_memory", { fact });
}

async function deleteMemory(id: string): Promise<void> {
  if (!isTauri()) {
    const index = studioMemory.findIndex((item) => item.id === id);
    if (index >= 0) studioMemory.splice(index, 1);
    return;
  }
  await invoke("delete_memory", { id });
}

async function searchChats(query: string): Promise<ChatSearchHit[]> {
  if (!isTauri()) {
    const needle = query.trim().toLowerCase();
    if (!needle) return [];
    return previewSearch.filter((hit) => `${hit.title} ${hit.snippet}`.toLowerCase().includes(needle) || needle.includes("salmon"));
  }
  return invoke("search_chats", { query });
}

async function listCollections(): Promise<KbCollection[]> {
  if (!isTauri()) return studioCollections.map((collection) => ({ ...collection }));
  return invoke("list_collections");
}

async function saveCollection(collection: KbCollection): Promise<KbCollection> {
  if (!isTauri()) {
    const next = { ...collection, id: collection.id || crypto.randomUUID() };
    const index = studioCollections.findIndex((item) => item.id === next.id);
    if (index >= 0) studioCollections[index] = next;
    else studioCollections.push(next);
    return next;
  }
  return invoke("save_collection", { collection });
}

async function deleteCollection(id: string): Promise<void> {
  if (!isTauri()) {
    const index = studioCollections.findIndex((item) => item.id === id);
    if (index >= 0) studioCollections.splice(index, 1);
    return;
  }
  await invoke("delete_collection", { id });
}

async function indexKnowledge(collectionId: string, paths: string[]): Promise<number> {
  if (!isTauri()) return paths.length || 2;
  return invoke("index_knowledge", { collectionId, paths });
}

async function previewLuMove(): Promise<LuPreview> {
  if (!isTauri()) return structuredClone(previewMove);
  return invoke("preview_lu_move");
}

async function moveLuModels(): Promise<LuPreview> {
  if (!isTauri()) {
    return { files: [], folders: previewMove.folders.map((folder) => ({ ...folder, bytes: 0 })) };
  }
  return invoke("move_lu_models");
}

async function deleteLuFolders(paths: string[]): Promise<LuPreview> {
  if (!isTauri()) return { files: [], folders: [] };
  return invoke("delete_lu_folders", { paths });
}

async function getSettings(): Promise<AppSettings> {
  if (!isTauri()) return structuredClone(preview.settings);
  return invoke("get_settings");
}

async function saveSettings(settings: AppSettings): Promise<AppSettings> {
  if (!isTauri()) {
    preview.settings = structuredClone(settings);
    return structuredClone(preview.settings);
  }
  return invoke("save_settings", { settings });
}

async function providerStatus(): Promise<ProviderStatus[]> {
  if (!isTauri()) return structuredClone(preview.providers);
  return invoke("provider_status");
}

async function saveProviderKey(provider: ProviderId, secret: string): Promise<void> {
  if (!isTauri()) {
    if (!secret.trim()) throw new Error("Enter a key before saving.");
    const row = preview.providers.find((item) => item.provider === provider);
    if (row) row.saved = true;
    preview.keys.set(provider, secret);
    return;
  }
  await invoke("save_provider_key", { provider, secret });
}

async function clearProviderKey(provider: ProviderId): Promise<void> {
  if (!isTauri()) {
    const row = preview.providers.find((item) => item.provider === provider);
    if (row) row.saved = false;
    preview.keys.delete(provider);
    return;
  }
  await invoke("clear_provider_key", { provider });
}

async function testProvider(provider: ProviderId, draft?: string): Promise<string> {
  if (!isTauri()) {
    if (provider === "ollama") {
      if (!preview.settings.ollamaEnabled) throw new Error("Ollama is turned off in Settings.");
      return "Ollama is not running. Start the Ollama app, then try again.";
    }
    const key = draft?.trim() || preview.keys.get(provider) || "";
    if (!key) throw new Error(`Add a ${provider} key in Settings first.`);
    if (provider === "ollama-cloud" && key.includes("credit")) {
      throw new Error("Ollama Cloud needs credits before this can run. Add credits on ollama.com, or use a local model.");
    }
    if (key.includes("bad") || key.length < 8) {
      throw new Error("That key was rejected. Check it and try again.");
    }
    return `Connected to ${provider}.`;
  }
  return invoke("test_provider", { provider, draft: draft ?? null });
}

async function runtimeStatus(): Promise<RuntimeStatus> {
  if (!isTauri()) return structuredClone(preview.runtime);
  return invoke("runtime_status");
}

async function restartRuntime(): Promise<RuntimeStatus> {
  if (!isTauri()) return runtimeStatus();
  return invoke("restart_runtime");
}

async function setModelsDir(path: string): Promise<AppSettings> {
  if (!isTauri()) {
    preview.settings.modelsDir = path;
    return structuredClone(preview.settings);
  }
  return invoke("set_models_dir", { path });
}

const PREVIEW_ALIAS_STORAGE_KEY = "cllm-preview-model-aliases";

function loadPreviewAliases(): Record<string, string> {
  if (typeof window === "undefined") return {};
  try {
    const raw = window.localStorage.getItem(PREVIEW_ALIAS_STORAGE_KEY);
    return raw ? (JSON.parse(raw) as Record<string, string>) : {};
  } catch {
    return {};
  }
}

function savePreviewAliases(map: Record<string, string>): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(PREVIEW_ALIAS_STORAGE_KEY, JSON.stringify(map));
  } catch {
    // Ignore storage quota errors in sandbox
  }
}

async function listModels(): Promise<CatalogModel[]> {
  if (!isTauri()) {
    const aliases = loadPreviewAliases();
    return preview.models.map((model) => ({
      ...structuredClone(model),
      displayName: aliases[model.id] ?? model.displayName ?? "",
    }));
  }
  return invoke("list_models");
}

async function toggleModelPin(modelId: string, pinned: boolean): Promise<void> {
  if (!isTauri()) {
    for (const model of preview.models) {
      if (model.id === modelId || `${model.provider}:${model.id}` === modelId) {
        model.pinned = pinned;
      }
    }
    if (typeof window !== "undefined") {
      window.dispatchEvent(new CustomEvent("cllm-models-changed"));
    }
    return;
  }
  await invoke("toggle_model_pin", { modelId, pinned });
}

async function setModelDisplayName(modelId: string, displayName: string): Promise<string> {
  const trimmed = displayName.trim().slice(0, 120);
  if (!isTauri()) {
    const aliases = loadPreviewAliases();
    if (trimmed) aliases[modelId] = trimmed;
    else delete aliases[modelId];
    savePreviewAliases(aliases);
    for (const model of preview.models) {
      if (model.id === modelId || `${model.provider}:${model.id}` === modelId) {
        model.displayName = trimmed;
      }
    }
    if (typeof window !== "undefined") {
      window.dispatchEvent(new CustomEvent("cllm-models-changed"));
    }
    return trimmed;
  }
  return invoke<string>("set_model_display_name", { modelId, displayName: trimmed });
}

async function gpuTelemetry(): Promise<GpuTelemetry> {
  if (!isTauri()) {
    const loaded = preview.models.find((m) => m.loaded);
    const aliases = loadPreviewAliases();
    const loadedName = loaded ? aliases[loaded.id] || loaded.displayName || loaded.name : "";
    return {
      vramTotalMib: 12288,
      vramUsedMib: loaded ? 6120 : 1240,
      llamaVramMib: loaded ? 5480 : 0,
      loadedModel: loadedName,
      kvQuant: loaded?.kvQuant ?? "",
      llamaRunning: Boolean(loaded),
      comfyConnected: true,
    };
  }
  return invoke("gpu_telemetry");
}

async function proposeCodeBlockApply(chatId: string, path: string, content: string): Promise<string> {
  if (!isTauri()) {
    return `Proposed edit preview for ${path} (${content.length} chars).`;
  }
  return invoke("propose_code_block_apply", { chatId, path, content });
}

async function refreshHosted(provider: ProviderId): Promise<CatalogModel[]> {
  if (!isTauri()) return listModels();
  return invoke("refresh_hosted_models", { provider });
}

async function unloadAll(): Promise<string> {
  if (!isTauri()) return "No models are loaded.";
  return invoke("unload_all_models");
}

async function listChats(): Promise<ChatSummary[]> {
  if (!isTauri()) return preview.chats.map((chat) => summarize(viewChat(chat)));
  return invoke("list_chats");
}

async function getChat(id: string): Promise<Chat> {
  if (!isTauri()) {
    const chat = preview.chats.find((item) => item.id === id);
    if (!chat) throw new Error("That chat is not on this computer.");
    return viewChat(chat);
  }
  return invoke("get_chat", { id });
}

async function createChat(provider: ProviderId, modelId: string, projectId?: string): Promise<Chat> {
  if (!isTauri()) {
    const chat: Chat = {
      id: crypto.randomUUID(),
      title: "New chat",
      createdAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
      modelId,
      provider,
      messages: [],
      settings: defaultChatSettings(),
      contextUsed: 0,
      contextLimit: provider === "local" ? localContext(modelId) : 128000,
      projectId: projectId || "",
    };
    preview.chats.unshift(chat);
    return structuredClone(chat);
  }
  return invoke("create_chat", { provider, modelId, projectId: projectId || null });
}

async function setMessagePlanState(messageId: string, planState: string): Promise<void> {
  if (!isTauri()) {
    for (const chat of preview.chats) {
      const msg = chat.messages.find((item) => item.id === messageId);
      if (msg) msg.planState = planState;
    }
    return;
  }
  await invoke("set_message_plan_state", { messageId, planState });
}

async function deleteChat(id: string): Promise<void> {
  if (!isTauri()) {
    preview.chats = preview.chats.filter((chat) => chat.id !== id);
    return;
  }
  await invoke("delete_chat", { id });
}

async function updateChatModel(id: string, provider: ProviderId, modelId: string): Promise<Chat> {
  if (!isTauri()) {
    const chat = mustChat(id);
    chat.provider = provider;
    chat.modelId = modelId;
    chat.contextLimit = provider === "local" ? localContext(modelId) : 128000;
    chat.updatedAt = new Date().toISOString();
    return structuredClone(chat);
  }
  return invoke("update_chat_model", { id, provider, modelId });
}

async function updateChatSettings(id: string, settings: ChatSettings): Promise<void> {
  if (!isTauri()) {
    mustChat(id).settings = structuredClone(settings);
    return;
  }
  await invoke("update_chat_settings", { id, settings });
}

async function stageAttachment(sourcePath: string): Promise<Attachment> {
  if (!isTauri()) {
    return { name: sourcePath.split(/[/\\]/).pop() || "image", path: sourcePath, mime: "image/png" };
  }
  return invoke("stage_attachment", { sourcePath });
}

async function stageAttachmentBytes(name: string, mime: string, dataBase64: string): Promise<Attachment> {
  if (!isTauri()) {
    return { name, path: `data:${mime};base64,${dataBase64}`, mime };
  }
  return invoke("stage_attachment_bytes", { name, mime, dataBase64 });
}

async function sendMessage(
  chatId: string,
  content: string,
  attachmentPaths: string[],
): Promise<SendStarted> {
  if (!isTauri()) return previewSend(chatId, content, attachmentPaths);
  return invoke("send_message", { chatId, content, attachmentPaths });
}

async function summarizeAndContinueChat(chatId: string, replayLast = true): Promise<ContinuedChatStarted> {
  if (!isTauri()) {
    const source = mustChat(chatId);
    const created = await createChat(source.provider, source.modelId, source.projectId);
    const live = mustChat(created.id);
    live.title = `${source.title.replace(/ \(continued\)$/i, "").trim() || "Continued chat"} (continued)`;
    live.settings = structuredClone(source.settings);
    if (!replayLast) {
      const handover = message("user", "Context handover from earlier in this conversation:\n\nSummary of prior messages.", []);
      const ack = message("assistant", "Got it — I have the context summary above and am ready to continue.", []);
      ack.provider = source.provider;
      ack.modelId = source.modelId;
      live.messages.push(handover, ack);
      return { chat: await getChat(created.id), started: null };
    }
    const lastUser = [...source.messages].reverse().find((m) => m.role === "user");
    const started = await previewSend(created.id, lastUser?.content || "Continue from summary.", []);
    return { chat: await getChat(created.id), started };
  }
  return invoke("summarize_and_continue_chat", { chatId, replayLast });
}

async function resolveToolApproval(
  callId: string,
  approved: boolean,
  choice?: "allow" | "deny" | "allow_all" | "stop",
): Promise<void> {
  if (!isTauri()) return;
  await invoke("resolve_tool_approval", {
    callId,
    approved,
    choice: choice ?? (approved ? "allow" : "deny"),
  });
}

async function stopDesktop(): Promise<void> {
  if (!isTauri()) return;
  await invoke("stop_desktop");
}

export async function onDesktopSession(handler: (active: boolean) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  return listen<{ active: boolean }>("desktop-session", (event) => handler(Boolean(event.payload.active)));
}

async function detectLuFolder(): Promise<string | null> {
  if (!isTauri()) return null;
  return invoke("detect_lu_folder");
}

async function webSearchStatus(): Promise<boolean> {
  if (!isTauri()) return preview.webSearch;
  return invoke("web_search_status");
}

async function saveWebSearchKey(secret: string): Promise<void> {
  if (!isTauri()) {
    if (!secret.trim()) throw new Error("Enter a key before saving.");
    preview.webSearch = true;
    return;
  }
  await invoke("save_web_search_key", { secret });
}

async function clearWebSearchKey(): Promise<void> {
  if (!isTauri()) {
    preview.webSearch = false;
    return;
  }
  await invoke("clear_web_search_key");
}

async function comfyStatus(): Promise<ComfyStatus> {
  if (!isTauri()) {
    return {
      connected: true,
      detail: "Connected to ComfyUI at http://127.0.0.1:8188.",
      nodeCount: 12,
    };
  }
  return invoke("comfy_status");
}

async function importWorkflow(path: string): Promise<StoredWorkflow> {
  if (!isTauri()) throw new Error("Import a workflow from the Windows app.");
  return invoke("import_workflow", { path });
}

async function listWorkflows(): Promise<StoredWorkflow[]> {
  if (!isTauri()) return structuredClone(previewWorkflows);
  return invoke("list_workflows");
}

async function deleteWorkflow(id: string): Promise<void> {
  if (!isTauri()) {
    previewWorkflows = previewWorkflows.filter((item) => item.id !== id);
    return;
  }
  await invoke("delete_workflow", { id });
}

async function setWorkflowTags(id: string, tags: string[]): Promise<void> {
  if (!isTauri()) {
    const workflow = previewWorkflows.find((item) => item.id === id);
    if (workflow) workflow.tags = tags;
    return;
  }
  await invoke("set_workflow_tags", { id, tags });
}

async function setWorkflowSubMode(id: string, subMode: string): Promise<void> {
  if (!isTauri()) {
    const workflow = previewWorkflows.find((item) => item.id === id);
    if (workflow) workflow.subMode = subMode;
    return;
  }
  await invoke("set_workflow_sub_mode", { id, subMode });
}

async function cancelCreateRun(): Promise<void> {
  if (!isTauri()) return;
  await invoke("cancel_create_run");
}

async function listCreateRuns(workflowId: string): Promise<CreateRun[]> {
  if (!isTauri()) {
    if (workflowId !== "preview-upscale" && workflowId !== "preview-edit") return [];
    return [
      {
        id: "preview-run",
        workflowId,
        status: "done",
        error: "",
        createdAt: "2026-12-01T12:00:00.000Z",
        outputs: [{ filename: "image_00003_.png", kind: "image", path: previewImage }],
      },
    ];
  }
  return invoke("list_create_runs", { workflowId });
}

async function runWorkflow(
  workflowId: string,
  values: { nodeId: string; name: string; value: unknown }[],
  subfolder?: string,
): Promise<CreateRun> {
  if (!isTauri()) throw new Error("ComfyUI Desktop is not running. Start it, then try Create again.");
  return invoke("run_workflow", { workflowId, values, subfolder: subfolder || null });
}

async function installNodePack(gitUrl: string): Promise<string> {
  if (!isTauri()) throw new Error("Node packs install from the Windows app.");
  return invoke("install_node_pack", { gitUrl });
}

async function createDebugLog(): Promise<string> {
  if (!isTauri()) return "create-debug.log";
  return invoke("create_debug_log");
}

async function listLibrary(kind: string): Promise<LibraryItem[]> {
  if (!isTauri()) {
    if (kind !== "image") return [];
    return [
      { filename: "Qwen_image_2.1_00009.png", path: previewImage, kind: "image", modified: "2026-12-01T12:00:00.000Z" },
      { filename: "ComfyUI_00006_.png", path: previewImage, kind: "image", modified: "2026-12-01T11:00:00.000Z" },
    ];
  }
  return invoke("list_library", { kind });
}

async function listVoices(): Promise<{ id: string; label: string; available: boolean; note: string }[]> {
  if (!isTauri()) {
    return [{ id: "en_US-lessac-medium", label: "Piper · Lessac (US English)", available: true, note: "" }];
  }
  return invoke("list_voices");
}

async function transcribeWav(wavBase64: string): Promise<string> {
  if (!isTauri()) return "This is a preview transcript.";
  return invoke("transcribe_wav", { wavBase64 });
}

async function speakText(text: string): Promise<string> {
  if (!isTauri()) throw new Error("Spoken replies run in the Windows app.");
  return invoke("speak_text", { text });
}

async function deleteLibraryFile(path: string): Promise<void> {
  if (!isTauri()) return;
  await invoke("delete_library_file", { path });
}

async function previewMedia(source: string): Promise<{ mime: string; base64: string }> {
  if (!isTauri()) throw new Error("File preview runs in the Windows app.");
  return invoke("preview_media", { source });
}

async function previewFile(path: string): Promise<{ mime: string; base64: string }> {
  if (!isTauri()) throw new Error("File preview runs in the Windows app.");
  return invoke("preview_file", { path });
}

async function openInEditor(path: string): Promise<void> {
  if (!isTauri()) return;
  await invoke("open_in_editor", { path });
}

async function revealInFolder(path: string): Promise<void> {
  if (!isTauri()) return;
  await invoke("reveal_in_folder", { path });
}

async function importWorkflowFolder(path: string): Promise<StoredWorkflow[]> {
  if (!isTauri()) throw new Error("Import runs in the Windows app.");
  return invoke("import_workflow_folder", { path });
}

async function moveWorkflow(id: string, direction: number): Promise<void> {
  if (!isTauri()) return;
  await invoke("move_workflow", { id, direction });
}

async function listCodeTree(chatId: string, path = ""): Promise<{ name: string; path: string; dir: boolean }[]> {
  if (!isTauri()) {
    if (path.replace(/\/$/, "") === "Source") {
      return [{ name: "GameMode.cpp", path: "Source/GameMode.cpp", dir: false }];
    }
    return [
      { name: "Source", path: "Source/", dir: true },
      { name: "Content", path: "Content/", dir: true },
      { name: "README.md", path: "README.md", dir: false },
    ];
  }
  return invoke("list_code_tree", { chatId, path });
}

async function readCodeFile(chatId: string, path: string): Promise<string> {
  if (!isTauri()) return "void AGameMode::StartPlay()\n{\n    Super::StartPlay();\n}\n";
  return invoke("read_code_file", { chatId, path });
}

async function listCodeEdits(chatId: string): Promise<CodeProposal[]> {
  if (!isTauri()) return [];
  return invoke("list_code_edits", { chatId });
}

async function resolveCodeEdit(chatId: string, editId: string, accept: boolean, hunks: number[]): Promise<string> {
  if (!isTauri()) return accept ? "Wrote the preview file." : "Rejected the edit.";
  return invoke("resolve_code_edit", { chatId, editId, accept, hunks });
}

async function listWeightFiles(): Promise<WeightFile[]> {
  if (!isTauri()) {
    return [
      {
        kind: "checkpoints",
        name: "qwen_image_2.1_bf16.safetensors",
        path: "C:\\Users\\borna\\AppData\\Local\\Comfy-Desktop\\ComfyUI-Shared\\models\\diffusion_models\\qwen_image_2.1_bf16.safetensors",
        sizeBytes: 6_400_000_000,
      },
    ];
  }
  return invoke("list_weight_files");
}

async function searchHub(query: string, categories: string[] = [], limit = 50): Promise<HfRepo[]> {
  if (!isTauri()) {
    const needle = `${query} ${categories.join(" ")}`.trim().toLowerCase();
    if (!needle) throw new Error("Type a model name or pick a filter.");
    const many = [
      "Qwen/Qwen2.5-Coder-7B-Instruct-GGUF",
      "Qwen/Qwen2.5-7B-Instruct-GGUF",
      "bartowski/Llama-3.1-8B-Instruct-GGUF",
      "unsloth/gemma-2-2b-it-GGUF",
      "mistralai/Mistral-7B-Instruct-v0.3-GGUF",
      "deepseek-ai/DeepSeek-R1-Distill-Qwen-7B-GGUF",
    ];
    return many.slice(0, Math.min(many.length, Math.max(4, Math.ceil(limit / 20)))).map((id, index) => ({
      id,
      downloads: 2_000_000 - index * 100_000,
      pipeline: "text-generation",
      categories: categories.length ? categories : ["Coding"],
      files: [{ name: "model-q4_k_m.gguf", sizeBytes: 4_000_000_000, quant: "Q4_K_M", vision: false }],
      defaultFile: "model-q4_k_m.gguf",
    }));
  }
  return invoke("search_hub", { query, categories, limit });
}

async function hubModel(repo: string): Promise<HfRepo> {
  if (!isTauri()) {
    const found = (await searchHub(repo))[0];
    if (!found) throw new Error("Hugging Face did not return that model.");
    return found;
  }
  return invoke("hub_model", { repo });
}

async function deleteLocalModel(name: string): Promise<number> {
  if (!isTauri()) {
    const found = preview.models.find((model) => model.provider === "local" && model.id === name);
    preview.models = preview.models.filter((model) => !(model.provider === "local" && model.id === name));
    return found?.sizeBytes ?? 0;
  }
  return invoke("delete_local_model", { name });
}

async function listBenchmarkResults(): Promise<BenchResult[]> {
  if (!isTauri()) return structuredClone(preview.benchmarks);
  return invoke("list_benchmark_results");
}

async function benchmarkBoard(): Promise<BenchBoard> {
  if (!isTauri()) {
    const qwen = preview.benchmarks.find((row) => row.task === "coding" && row.status === "done");
    return {
      winners: qwen
        ? [{ task: "coding", provider: qwen.provider, modelId: qwen.modelId, modelName: qwen.modelName, genTps: qwen.genTps }]
        : [],
      summaries: qwen ? [`Fastest for coding: ${qwen.modelName} (${Math.round(qwen.genTps)} tok/s).`] : [],
    };
  }
  return invoke("list_benchmark_winners");
}

async function benchmarkStatus(): Promise<BenchStatus> {
  if (!isTauri()) return { running: false, label: "" };
  return invoke("benchmark_status");
}

async function startBenchmark(
  models: { provider: string; modelId: string; seesImages: boolean }[],
  includeCloud: boolean,
): Promise<string> {
  if (!isTauri()) {
    const first = models[0];
    if (!first) throw new Error("Pick at least one model.");
    preview.benchmarks.unshift({
      id: `preview-${preview.benchmarks.length + 1}`,
      createdAt: new Date().toISOString(),
      batchId: "preview",
      provider: first.provider,
      modelId: first.modelId,
      modelName: first.modelId,
      task: "coding",
      status: "done",
      loadMs: 800,
      ttftMs: 420,
      promptTokens: 18,
      completionTokens: 24,
      promptTps: 90,
      genTps: 42,
      vramMib: 7200,
      toolOk: null,
      error: "",
    });
    return "preview";
  }
  return invoke("start_benchmark", { models, includeCloud });
}

async function cancelBenchmark(): Promise<void> {
  if (!isTauri()) return;
  await invoke("cancel_benchmark");
}

async function clearBenchmarkResults(): Promise<void> {
  if (!isTauri()) {
    preview.benchmarks = [];
    return;
  }
  await invoke("clear_benchmark_results");
}

async function listHfCache(): Promise<import("./types").HfCacheView> {
  if (!isTauri()) {
    return { path: "C:\\Users\\borna\\.cache\\huggingface\\hub", bytes: 0, repos: [] };
  }
  return invoke("list_hf_cache");
}

async function deleteOllamaModel(name: string): Promise<void> {
  if (!isTauri()) {
    preview.models = preview.models.filter((model) => !(model.provider === "ollama" && model.name === name));
    return;
  }
  await invoke("delete_ollama_model", { name });
}

async function downloadModel(repo: string, file: string): Promise<string> {
  if (!isTauri()) {
    const name = file.split("/").pop() || file;
    preview.models.unshift({
      id: name,
      name,
      provider: "local",
      family: "Qwen",
      contextLimit: 32768,
      installed: true,
      path: `${preview.settings.modelsDir}\\${name}`,
      loaded: false,
      keySaved: true,
      sourceLabel: "App folder",
      sizeBytes: 4_700_000_000,
    });
    return `${preview.settings.modelsDir}\\${name}`;
  }
  return invoke("download_model", { repo, file });
}

export async function onBenchProgress(handler: (event: { status: string; modelName: string; task: string }) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  const unlisten = await listen<{ status: string; modelName: string; task: string }>("bench-progress", (event) => handler(event.payload));
  return unlisten;
}

export async function onCreateProgress(handler: (event: CreateProgress) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  const unlisten = await listen<CreateProgress>("create-progress", (event) => handler(event.payload));
  return unlisten;
}

async function testWebSearch(): Promise<string> {
  if (!isTauri()) {
    if (!preview.webSearch) throw new Error("Add a Brave Search key in Settings first.");
    return "Brave Search answered.";
  }
  return invoke("test_web_search");
}

async function editMessage(chatId: string, messageId: string, content: string): Promise<SendStarted> {
  if (!isTauri()) return previewEdit(chatId, messageId, content);
  return invoke("edit_message", { chatId, messageId, content });
}

async function regenerateMessage(
  chatId: string,
  messageId: string,
  modelId?: string,
  provider?: ProviderId,
): Promise<SendStarted> {
  if (!isTauri()) return previewRegenerate(chatId, messageId, modelId, provider);
  return invoke("regenerate_message", { chatId, messageId, modelId, provider });
}

async function branchChat(chatId: string, messageId: string): Promise<Chat> {
  if (!isTauri()) return previewBranch(chatId, messageId);
  return invoke("branch_chat", { chatId, messageId });
}

async function saveFeedback(
  chatId: string,
  messageId: string,
  rating: "up" | "down",
  note: string,
): Promise<void> {
  if (!isTauri()) {
    preview.feedback.push({ chatId, messageId, rating, note, modelId: mustChat(chatId).modelId });
    return;
  }
  await invoke("save_feedback", { chatId, messageId, rating, note });
}

async function exportFeedback(): Promise<string> {
  if (!isTauri()) return JSON.stringify(preview.feedback, null, 2);
  return invoke("export_feedback");
}

async function setModelContext(modelId: string, context: number): Promise<CatalogModel> {
  if (!isTauri()) {
    const model = preview.models.find((item) => item.id === modelId);
    if (!model) throw new Error("That model is not in a scanned folder.");
    model.contextLimit = context;
    for (const chat of preview.chats) {
      if (chat.modelId === modelId && chat.provider === "local") chat.contextLimit = context;
    }
    return structuredClone(model);
  }
  return invoke("set_model_context", { modelId, context });
}

async function setUiState(screen: string, focus: string): Promise<void> {
  if (!isTauri()) return;
  await invoke("set_ui_state", { screen, focus });
}

export async function onAppNavigate(
  handler: (tab: ScreenId, focus: string) => void,
): Promise<() => void> {
  if (!isTauri()) return () => {};
  const unlisten = await listen<{ tab: ScreenId; focus?: string }>("app-navigate", (event) => {
    handler(event.payload.tab, event.payload.focus ?? "");
  });
  return unlisten;
}

export async function onSettingsChanged(handler: () => void): Promise<() => void> {
  if (!isTauri()) {
    if (typeof window === "undefined") return () => {};
    window.addEventListener("cllm-models-changed", handler);
    return () => window.removeEventListener("cllm-models-changed", handler);
  }
  const unlisten = await listen("app-settings-changed", () => handler());
  return unlisten;
}

export async function onGlobalPttToggle(handler: () => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  const unlisten = await listen("global-ptt-toggle", () => handler());
  return unlisten;
}

export async function onNightShiftUpdated(handler: () => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  const unlisten = await listen("night-shift-updated", () => handler());
  return unlisten;
}

async function engineBridgeStatus(): Promise<EngineBridgeStatus> {
  if (!isTauri()) {
    return {
      comfy: {
        id: "comfy",
        label: "ComfyUI",
        installed: true,
        live: true,
        detail: "Online on :8188",
        endpoint: "http://127.0.0.1:8188",
      },
      blender: {
        id: "blender",
        label: "Blender 5.3",
        installed: true,
        live: false,
        detail: "Headless CLI ready · MCP configured",
        endpoint: "127.0.0.1:9876",
      },
      ue5: {
        id: "ue5",
        label: "UE 5.8",
        installed: true,
        live: false,
        detail: "UE 5.8 + UBT ready",
        endpoint: "http://127.0.0.1:8000/mcp",
      },
      checkedAt: new Date().toISOString(),
    };
  }
  return invoke("engine_bridge_status");
}

async function listKbPresets(): Promise<KbPreset[]> {
  if (!isTauri()) return studioKbPresets.map((p) => ({ ...p }));
  return invoke("list_kb_presets");
}

async function mountKbPreset(presetId: string, chatId?: string): Promise<MountPresetResult> {
  if (!isTauri()) {
    const found = studioKbPresets.find((p) => p.id === presetId);
    if (!found) throw new Error(`Unknown preset: ${presetId}`);
    found.mounted = true;
    found.collectionId = `preset-${found.id}`;
    found.chunkCount = Math.max(found.chunkCount, 28);
    if (!studioCollections.some((c) => c.id === found.collectionId)) {
      studioCollections.push({
        id: found.collectionId,
        name: found.name,
        watchedPaths: [found.path],
      });
    }
    return {
      presetId: found.id,
      collectionId: found.collectionId,
      name: found.name,
      filesIndexed: 14,
      chunksIndexed: found.chunkCount,
      attachedToChat: Boolean(chatId),
    };
  }
  return invoke("mount_kb_preset", { presetId, chatId: chatId || null });
}

async function listNightShift(): Promise<NightShiftItem[]> {
  if (!isTauri()) return studioNightShift.map((item) => ({ ...item }));
  return invoke("list_night_shift");
}

async function enqueueNightShift(item: Partial<NightShiftItem>): Promise<NightShiftItem> {
  const payload: NightShiftItem = {
    id: item.id || "",
    title: item.title || "",
    prompt: item.prompt || "",
    provider: item.provider || "local",
    modelId: item.modelId || "",
    projectId: item.projectId || "",
    status: item.status || "queued",
    resultSummary: item.resultSummary || "",
    chatId: item.chatId || "",
    createdAt: item.createdAt || "",
    startedAt: item.startedAt || "",
    finishedAt: item.finishedAt || "",
  };
  if (!isTauri()) {
    const saved: NightShiftItem = {
      ...payload,
      id: payload.id || crypto.randomUUID(),
      title: payload.title || payload.prompt.slice(0, 48),
      modelId: payload.modelId || "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
      createdAt: new Date().toISOString(),
    };
    studioNightShift.push(saved);
    return { ...saved };
  }
  return invoke("enqueue_night_shift", { item: payload });
}

async function deleteNightShift(id: string): Promise<void> {
  if (!isTauri()) {
    const idx = studioNightShift.findIndex((i) => i.id === id);
    if (idx >= 0) studioNightShift.splice(idx, 1);
    return;
  }
  await invoke("delete_night_shift", { id });
}

async function clearFinishedNightShift(): Promise<number> {
  if (!isTauri()) {
    let removed = 0;
    for (let i = studioNightShift.length - 1; i >= 0; i -= 1) {
      if (["done", "error", "cancelled"].includes(studioNightShift[i].status)) {
        studioNightShift.splice(i, 1);
        removed += 1;
      }
    }
    return removed;
  }
  return invoke("clear_finished_night_shift");
}

async function nightShiftStatus(): Promise<NightShiftStatus> {
  if (!isTauri()) {
    return {
      running: previewNightShiftRunning,
      activeId: "",
      queuedCount: studioNightShift.filter((i) => i.status === "queued").length,
    };
  }
  return invoke("night_shift_status");
}

async function runNightShiftNow(): Promise<NightShiftStatus> {
  if (!isTauri()) {
    previewNightShiftRunning = true;
    const first = studioNightShift.find((i) => i.status === "queued");
    if (first) {
      first.status = "done";
      first.resultSummary = "Completed preview Night-Shift check and wrote Morning Digest.";
      first.finishedAt = new Date().toISOString();
    }
    previewNightShiftRunning = false;
    return nightShiftStatus();
  }
  return invoke("run_night_shift_now");
}

async function stopNightShift(): Promise<void> {
  if (!isTauri()) {
    previewNightShiftRunning = false;
    return;
  }
  await invoke("stop_night_shift");
}

async function stopGeneration(chatId: string): Promise<void> {
  if (!isTauri()) {
    const timer = preview.timers.get(chatId);
    if (timer) window.clearInterval(timer);
    preview.timers.delete(chatId);
    return;
  }
  await invoke("stop_generation", { chatId });
}

function summarize(chat: Chat): ChatSummary {
  return {
    id: chat.id,
    title: chat.title,
    createdAt: chat.createdAt,
    updatedAt: chat.updatedAt,
    modelId: chat.modelId,
    provider: chat.provider,
    contextUsed: chat.contextUsed,
    contextLimit: chat.contextLimit,
  };
}

function mustChat(id: string): Chat {
  const chat = preview.chats.find((item) => item.id === id);
  if (!chat) throw new Error("That chat is not on this computer.");
  return chat;
}

function localContext(modelId: string): number {
  return preview.models.find((model) => model.id === modelId)?.contextLimit ?? preview.settings.contextLength;
}

function previewEdit(chatId: string, messageId: string, content: string): SendStarted {
  const chat = mustChat(chatId);
  const index = chat.messages.findIndex((message) => message.id === messageId);
  if (index < 0) throw new Error("That message is no longer in the chat.");
  chat.messages[index].content = content.trim();
  chat.messages = chat.messages.slice(0, index + 1);
  const assistant = message("assistant", "", []);
  assistant.provider = chat.provider;
  assistant.modelId = chat.modelId;
  chat.messages.push(assistant);
  streamPreview(chat, assistant, "Edited and resent.");
  return { user: chat.messages[index], assistant, title: chat.title };
}

function previewRegenerate(
  chatId: string,
  messageId: string,
  modelId?: string,
  provider?: ProviderId,
): SendStarted {
  const chat = mustChat(chatId);
  if (modelId) {
    chat.modelId = modelId;
    if (provider) chat.provider = provider;
    chat.contextLimit = provider === "local" || !provider ? localContext(modelId) : 128000;
  }
  const index = chat.messages.findIndex((message) => message.id === messageId);
  if (index < 0) throw new Error("That message is no longer in the chat.");
  chat.messages = chat.messages.slice(0, index);
  const user = [...chat.messages].reverse().find((item) => item.role === "user");
  if (!user) throw new Error("There is no message to resend.");
  const assistant = message("assistant", "", []);
  assistant.provider = chat.provider;
  assistant.modelId = chat.modelId;
  chat.messages.push(assistant);
  streamPreview(chat, assistant, "Regenerated reply.");
  return { user, assistant, title: chat.title };
}

function previewBranch(chatId: string, messageId: string): Chat {
  const source = mustChat(chatId);
  const index = source.messages.findIndex((message) => message.id === messageId);
  if (index < 0) throw new Error("That message is no longer in the chat.");
  const chat: Chat = {
    ...structuredClone(source),
    id: crypto.randomUUID(),
    title: `${source.title} (branch)`,
    messages: source.messages.slice(0, index + 1).map((item) => ({ ...item, id: crypto.randomUUID() })),
  };
  preview.chats.unshift(chat);
  return structuredClone(chat);
}

function streamPreview(chat: Chat, assistant: ChatMessage, reply: string) {
  let cursor = 0;
  const timer = window.setInterval(() => {
    const piece = reply.slice(cursor, cursor + 12);
    cursor += 12;
    assistant.content += piece;
    for (const listener of listeners) {
      listener.onDelta({ chatId: chat.id, messageId: assistant.id, text: piece, thinking: "" });
    }
    if (cursor >= reply.length) {
      window.clearInterval(timer);
      preview.timers.delete(chat.id);
      chat.contextUsed = estimateTokens(chat.messages.map((item) => item.content).join(""));
      for (const listener of listeners) {
        listener.onDone({
          chatId: chat.id,
          messageId: assistant.id,
          text: reply,
          thinking: "",
          title: chat.title,
          contextUsed: estimateTokens(reply),
          contextLimit: chat.contextLimit,
          cancelled: false,
          status: "done",
          stopReason: "",
          finishedAt: new Date().toISOString(),
        });
      }
    }
  }, 40);
  preview.timers.set(chat.id, timer);
}

function previewSend(chatId: string, content: string, attachmentPaths: string[]): SendStarted {
  const chat = mustChat(chatId);
  if (!chat.modelId) throw new Error("Pick a model first.");
  const trimmed = content.trim();
  if (!trimmed && attachmentPaths.length === 0) throw new Error("Write a message first.");
  const user = message("user", trimmed, attachmentPaths.map((path) => ({
    name: path.split(/[/\\]/).pop() || "image",
    path,
    mime: "image/png",
  })));
  const assistant = message("assistant", "", []);
  assistant.provider = chat.provider;
  assistant.modelId = chat.modelId;
  chat.messages.push(user, assistant);
  if (chat.title === "New chat") {
    chat.title = trimmed.slice(0, 48) || "New chat";
  }
  const reply = [
    "This preview is answering without a model, so you can see the chat layout.",
    "",
    "A real reply streams from llama-server or a hosted provider. Sampling for that call is top-level on OpenAI-compatible APIs:",
    "",
    "```json",
    '{ "temperature": 0.7, "top_p": 0.95, "max_tokens": 1024 }',
    "```",
  ].join("\n");
  let cursor = 0;
  const timer = window.setInterval(() => {
    const slice = reply.slice(cursor, cursor + 18);
    cursor += 18;
    assistant.content += slice;
    const delta: ChatDelta = { chatId, messageId: assistant.id, text: slice, thinking: "" };
    for (const listener of listeners) listener.onDelta(delta);
    if (cursor >= reply.length) {
      window.clearInterval(timer);
      preview.timers.delete(chatId);
      chat.contextUsed = chat.messages.reduce(
        (sum, item) => sum + estimateTokens(item.content),
        0,
      );
      const done: ChatDone = {
        chatId,
        messageId: assistant.id,
        text: assistant.content,
        thinking: "",
        contextUsed: chat.contextUsed,
        contextLimit: chat.contextLimit,
        cancelled: false,
        title: chat.title,
        status: "done",
        stopReason: "",
        finishedAt: new Date().toISOString(),
      };
      for (const listener of listeners) listener.onDone(done);
    }
  }, 24);
  preview.timers.set(chatId, timer);
  return { user: structuredClone(user), assistant: structuredClone(assistant), title: chat.title };
}

function message(role: string, content: string, attachments: Attachment[]): ChatMessage {
  return {
    id: crypto.randomUUID(),
    role,
    content,
    attachments,
    createdAt: new Date().toISOString(),
    toolSteps: [],
  };
}

const seededReply = [
  "Local GGUF files in the app models folder are served by the bundled llama-server. A hosted model uses the key you saved in Windows Credential Manager.",
  "",
  "Sampling on an OpenAI-compatible call stays at the top level:",
  "",
  "```json",
  '{ "temperature": 0.7, "top_p": 0.95, "max_tokens": 1024 }',
  "```",
  "",
  "Switch models between turns from the picker. This thread stays on this computer.",
].join("\n");

const previewImage =
  "data:image/svg+xml," +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="800" height="480"><rect width="100%" height="100%" fill="#2a211c"/><circle cx="400" cy="230" r="90" fill="#c9843a"/><text x="40" y="60" fill="#f3eadf" font-size="28" font-family="sans-serif">Create result</text></svg>',
  );

let previewWorkflows: StoredWorkflow[] = [
  {
    id: "preview-upscale",
    name: "Image-SeedVR2 (Image Upscale)",
    format: "api",
    kind: "image",
    tags: ["upscale"],
    inputs: [
      { nodeId: "1", name: "image", kind: "image", label: "Image", defaultValue: previewImage, options: [] },
    ],
    outputs: [{ nodeId: "9", kind: "image" }],
    missingNodes: [],
    graphPath: "",
    createdAt: "2026-11-23T12:00:00.000Z",
  },
  {
    id: "preview-edit",
    name: "Image-Qwen 2.1 Turbo (Background Remove)",
    format: "api",
    kind: "image",
    tags: ["edit"],
    inputs: [
      { nodeId: "1", name: "image", kind: "image", label: "Image", defaultValue: previewImage, options: [] },
    ],
    outputs: [{ nodeId: "9", kind: "image" }],
    missingNodes: [],
    graphPath: "",
    createdAt: "2026-11-23T12:00:00.000Z",
  },
  {
    id: "preview-mesh",
    name: "3D-Tripo (Gaussian Splat)",
    format: "api",
    kind: "3d",
    tags: ["sample"],
    inputs: [
      { nodeId: "1", name: "image", kind: "image", label: "Image", defaultValue: "", options: [] },
      { nodeId: "2", name: "batch_size", kind: "number", label: "Batch size", defaultValue: 1, min: 1, max: 8, options: [] },
    ],
    outputs: [{ nodeId: "3", kind: "3d" }],
    missingNodes: [],
    graphPath: "",
    createdAt: "2026-11-23T12:00:00.000Z",
  },
];

const preview = {
  settings: {
    llamaServerUrl: "",
    comfyHost: "127.0.0.1",
    comfyPort: 8188,
    comfyPath: "C:\\Users\\borna\\AppData\\Local\\Comfy-Desktop\\ComfyUI-Installs\\ComfyUI\\ComfyUI",
    imageModelsDir: "",
    videoModelsDir: "",
    loraModelsDir: "",
    comfyModelsDir: "C:\\Users\\borna\\AppData\\Local\\Comfy-Desktop\\ComfyUI-Shared\\models",
    ollamaUrl: "http://127.0.0.1:11434",
    ollamaEnabled: true,
    modelsDir: "C:\\Users\\Johno\\AppData\\Roaming\\app.central-llm-interface\\models",
    outputDir: "C:\\Users\\Johno\\AppData\\Roaming\\app.central-llm-interface\\outputs",
    appearance: "dark",
    contextLength: 8192,
    gpuLayers: 99,
    extraModelDirs: [],
    approvedFolders: [],
    mcpServers: [],
    speakReplies: false,
    voiceAutoSend: true,
    sttModel: "base.en",
    ttsVoice: "en_US-lessac-medium",
    micDevice: "",
    desktopStepCap: 25,
    calculatorEnabled: true,
    weatherEnabled: false,
    memoryAuto: false,
    agentStepCap: 25,
    themePalette: "obsidian-amber",
    globalPttEnabled: true,
    globalPttHotkey: "Ctrl+Shift+Space",
    plannerModelId: "Gemma-4-12B-Vision-Q4_K_M.gguf",
    executorModelId: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
    reviewerModelId: "Agents-A1-4B-Q4_K_M.gguf",
    localSubagentVramSwap: true,
    orchestratorModelId: "Gemma-4-12B-Vision-Q4_K_M.gguf",
    orchestratorProvider: "local",
    defaultOrchestratorMode: false,
    orchestratorStepCap: 200,
  } as AppSettings,
  runtime: {
    mode: "bundled",
    url: "http://127.0.0.1:17860",
    running: false,
    binaryFound: false,
    binaryPath: null,
    detail:
      "The bundled llama-server was not found. The Windows installer includes it. You can also paste a server URL below.",
  } as RuntimeStatus,
  providers: [
    { provider: "ollama-cloud", saved: false },
    { provider: "openai", saved: false },
    { provider: "anthropic", saved: false },
    { provider: "gemini", saved: false },
    { provider: "deepseek", saved: false },
    { provider: "openrouter", saved: false },
  ] as ProviderStatus[],
  keys: new Map<ProviderId, string>(),
  webSearch: false,
  benchmarks: [
    {
      id: "preview-bench-1",
      createdAt: "2026-12-01T10:00:00.000Z",
      batchId: "preview",
      provider: "local",
      modelId: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
      modelName: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
      task: "coding",
      status: "done",
      loadMs: 820,
      ttftMs: 210,
      promptTokens: 64,
      completionTokens: 120,
      promptTps: 310,
      genTps: 74.2,
      vramMib: 5480,
      toolOk: true,
      error: "",
    },
    {
      id: "preview-bench-2",
      createdAt: "2026-12-01T10:02:00.000Z",
      batchId: "preview",
      provider: "local",
      modelId: "Gemma-4-12B-Vision-Q4_K_M.gguf",
      modelName: "Gemma-4-12B-Vision-Q4_K_M.gguf",
      task: "chat",
      status: "done",
      loadMs: 1340,
      ttftMs: 320,
      promptTokens: 64,
      completionTokens: 110,
      promptTps: 215,
      genTps: 48.6,
      vramMib: 8200,
      toolOk: true,
      error: "",
    },
  ] as BenchResult[],
  models: [
    {
      id: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
      name: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
      provider: "local",
      family: "Qwen",
      contextLimit: 32768,
      contextAuto: 32768,
      contextMax: 131072,
      contextQ8Max: 65536,
      kvQuant: "q8_0",
      installed: true,
      path: "C:\\Users\\Johno\\AppData\\Roaming\\app.central-llm-interface\\models\\Qwen2.5-7B-Instruct-Q4_K_M.gguf",
      loaded: true,
      keySaved: true,
      sizeBytes: 4_700_000_000,
      sourceLabel: "App folder",
      chatCapable: true,
      pinned: true,
      tags: ["Coding", "Agent/tools", "Small and fast"],
    },
    {
      id: "Gemma-4-12B-Vision-Q4_K_M.gguf",
      name: "Gemma-4-12B-Vision-Q4_K_M.gguf",
      provider: "local",
      family: "Gemma",
      contextLimit: 16384,
      contextAuto: 16384,
      contextMax: 131072,
      contextQ8Max: 32768,
      mmprojPath: "C:\\Users\\Johno\\AppData\\Roaming\\app.central-llm-interface\\models\\vision\\mmproj-gemma-4.gguf",
      installed: true,
      path: "C:\\Users\\Johno\\AppData\\Roaming\\app.central-llm-interface\\models\\Gemma-4-12B-Vision-Q4_K_M.gguf",
      loaded: false,
      keySaved: true,
      sizeBytes: 7_800_000_000,
      sourceLabel: "App folder",
      chatCapable: true,
      pinned: false,
      tags: ["Sees images", "Reasoning"],
    },
    {
      id: "Agents-A1-4B-Q4_K_M.gguf",
      name: "Agents-A1-4B-Q4_K_M.gguf",
      provider: "local",
      family: "Agents",
      contextLimit: 32768,
      contextAuto: 32768,
      contextMax: 131072,
      contextQ8Max: 65536,
      mmprojPath: "C:\\Users\\Johno\\AppData\\Roaming\\app.central-llm-interface\\models\\vision\\mmproj-a1.gguf",
      installed: true,
      path: "C:\\Users\\Johno\\AppData\\Roaming\\app.central-llm-interface\\models\\Agents-A1-4B-Q4_K_M.gguf",
      loaded: false,
      keySaved: true,
      sizeBytes: 2_500_000_000,
      sourceLabel: "App folder",
      chatCapable: true,
      pinned: false,
      tags: ["Sees images", "Agent/tools", "Small and fast"],
    },
    {
      id: "chatterbox-q8_0.gguf",
      name: "chatterbox-q8_0.gguf",
      provider: "local",
      family: "TTS",
      contextLimit: 8192,
      installed: true,
      path: "C:\\Users\\Johno\\AppData\\Roaming\\app.central-llm-interface\\models\\chatterbox-q8_0.gguf",
      loaded: false,
      keySaved: true,
      sizeBytes: 1_940_000_000,
      sourceLabel: "App folder",
      chatCapable: false,
      tags: ["Not a chat model"],
    },
    {
      id: "qwen2.5:7b",
      name: "qwen2.5:7b",
      provider: "ollama",
      family: "Qwen",
      contextLimit: 8192,
      installed: true,
      path: null,
      loaded: false,
      keySaved: true,
      sourceLabel: "Ollama",
      sizeBytes: 4_700_000_000,
    },
    {
      id: "Llama-3.1-8B-Instruct-Q4_K_M.gguf",
      name: "Llama-3.1-8B-Instruct-Q4_K_M.gguf",
      provider: "local",
      family: "Llama",
      contextLimit: 32768,
      contextAuto: 32768,
      contextMax: 131072,
      installed: true,
      loaded: false,
      keySaved: true,
    },
    hosted("openai", "GPT-4.1", "gpt-4.1"),
    hosted("openai", "GPT-4o", "gpt-4o-mini"),
    hosted("anthropic", "Claude", "claude-sonnet-4-5"),
    hosted("gemini", "Flash", "gemini-2.5-flash"),
    hosted("deepseek", "Chat", "deepseek-chat"),
    hosted("openrouter", "Anthropic", "anthropic/claude-sonnet-4.5"),
  ] as CatalogModel[],
  chats: [
    {
      id: "preview-chat",
      title: "Where replies come from",
      createdAt: "2026-11-23T12:00:00.000Z",
      updatedAt: "2026-11-23T12:04:00.000Z",
      modelId: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
      provider: "local",
      contextUsed: 220,
      contextLimit: 32768,
      settings: { ...defaultChatSettings(), workspace: "C:\\Users\\borna\\Desktop\\UE5 Fantasy RPG Game" },
      messages: [
        {
          id: "preview-user",
          role: "user",
          content: "Where does a local reply come from, and where do API keys live?",
          attachments: [],
          createdAt: "2026-11-23T12:03:00.000Z",
          toolSteps: [],
        },
        {
          id: "preview-assistant",
          role: "assistant",
          content: seededReply,
          attachments: [],
          createdAt: "2026-11-23T12:04:00.000Z",
          provider: "local",
          modelId: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
          toolSteps: [],
        },
      ],
    },
  ] as Chat[],
  timers: new Map<string, number>(),
  feedback: [] as { chatId: string; messageId: string; rating: string; note: string; modelId: string }[],
};

function hosted(provider: ProviderId, family: string, id: string): CatalogModel {
  return {
    id,
    name: id,
    provider,
    family,
    contextLimit: 128000,
    installed: true,
    loaded: false,
    keySaved: false,
  };
}
