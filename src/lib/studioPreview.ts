import { defaultChatSettings, type AgentProfile, type Chat, type ChatSearchHit, type KbCollection, type LuPreview, type MemoryFact, type Persona, type PluginRow } from "../types";

export function previewHash(): string {
  if (typeof window === "undefined") return "";
  return window.location.hash.replace("#", "");
}

export const previewPersonas: Persona[] = [
  {
    id: "ue5",
    name: "UE5 C++ tutor",
    prompt: "Explain Unreal Engine 5 C++ with the file and function you mean.",
  },
  {
    id: "blender",
    name: "Blender helper",
    prompt: "Help with Blender modeling and export settings.",
  },
];

export const previewAgents: AgentProfile[] = [
  {
    id: "gameplay",
    name: "UE5 gameplay",
    modelId: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
    provider: "local",
    prompt: "You write gameplay notes for an Unreal project.",
    tools: ["calculator", "search_knowledge"],
  },
  {
    id: "research",
    name: "Research helper",
    modelId: "gpt-4o-mini",
    provider: "openai",
    prompt: "You look things up and return a short answer.",
    tools: ["web_search"],
  },
];

export const previewMemories: MemoryFact[] = [
  { id: "m1", agentId: "", text: "Uses Unreal 5.4", createdAt: "2026-12-02T00:00:00.000Z" },
  { id: "m2", agentId: "", text: "Prefers dark theme", createdAt: "2026-12-02T00:01:00.000Z" },
];

export const previewCollections: KbCollection[] = [{ id: "ue5-kb", name: "UE5 project" }];

export const previewPlugins: PluginRow[] = [
  { id: "calculator", name: "Calculator", kind: "calculator", enabled: true, approval: "No approval", detail: "Math with + - * / and parentheses." },
  { id: "weather", name: "Weather", kind: "weather", enabled: false, approval: "No approval", detail: "Looks up the current weather for a place name." },
  { id: "shell", name: "Shell", kind: "shell", enabled: true, approval: "Each call", detail: "Runs a command only after you allow that exact command." },
  { id: "files", name: "Files", kind: "files", enabled: true, approval: "Reads need no approval. A write still asks.", detail: "Reads folders you approved." },
  { id: "desktop", name: "Desktop", kind: "desktop", enabled: true, approval: "Each call", detail: "Click, type, and keys use the desktop approval card." },
  { id: "fs", name: "filesystem", kind: "mcp", enabled: true, approval: "Each call when a tool writes, deletes, or runs a command", detail: "npx server" },
];

export const previewMove: LuPreview = {
  files: [
    {
      from: "C:\\Users\\Johno\\AppData\\Roaming\\Locally Uncensored\\models\\qwen2.5-7b-q4_k_m.gguf",
      to: "C:\\Users\\Johno\\AppData\\Roaming\\app.central-llm-interface\\models\\chat\\qwen2.5-7b-q4_k_m.gguf",
      bytes: 4_700_000_000,
      kind: "chat",
    },
    {
      from: "C:\\Users\\Johno\\AppData\\Roaming\\Locally Uncensored\\models\\mmproj-qwen.gguf",
      to: "C:\\Users\\Johno\\AppData\\Roaming\\app.central-llm-interface\\models\\vision\\mmproj-qwen.gguf",
      bytes: 1_100_000_000,
      kind: "vision",
    },
  ],
  folders: [
    { path: "C:\\Users\\Johno\\AppData\\Roaming\\Locally Uncensored\\models", bytes: 5_800_000_000 },
    { path: "C:\\Users\\Johno\\AppData\\Roaming\\locally-uncensored\\models", bytes: 0 },
  ],
};

export const previewSearch: ChatSearchHit[] = [
  { chatId: "preview-chat", title: "Shopping list", snippet: "…eggs, butter, salmon $12.99…" },
];

export function viewChat(chat: Chat): Chat {
  const copy = structuredClone(chat);
  const hash = previewHash();
  if (hash === "persona-preview") copy.settings.personaId = "ue5";
  if (hash === "agent-preview") copy.settings.agentId = "gameplay";
  if (hash === "kb-preview") {
    copy.settings.kbCollectionId = "ue5-kb";
    copy.messages = [
      {
        id: "kb-user",
        role: "user",
        content: "Where does the character move each frame?",
        attachments: [],
        createdAt: "2026-12-02T01:00:00.000Z",
        toolSteps: [],
      },
      {
        id: "kb-assistant",
        role: "assistant",
        content: "Tick moves the character every frame. Player.cpp § Tick",
        attachments: [],
        createdAt: "2026-12-02T01:00:02.000Z",
        provider: "local",
        modelId: copy.modelId,
        toolSteps: [],
        status: "done",
      },
    ];
  }
  if (hash === "subagents-preview") {
    copy.messages = [
      {
        id: "sub-user",
        role: "user",
        content: "Compare a UE5 Tick function with a Blender FBX export.",
        attachments: [],
        createdAt: "2026-12-02T01:10:00.000Z",
        toolSteps: [],
      },
      {
        id: "sub-assistant",
        role: "assistant",
        content: "Tick runs every frame in Player.cpp. The Blender helper exports the mesh as FBX with scale 1.",
        attachments: [],
        createdAt: "2026-12-02T01:10:08.000Z",
        provider: "local",
        modelId: copy.modelId,
        status: "done",
        toolSteps: [
          {
            id: "sub-1",
            name: "subagent",
            arguments: "UE5 C++ tutor",
            status: "done",
            result: "Tick moves the character every frame.",
            children: [
              { id: "sub-1a", name: "search_knowledge", arguments: "Tick", status: "done", result: "Player.cpp § Tick" },
            ],
          },
          {
            id: "sub-2",
            name: "subagent",
            arguments: "Blender helper",
            status: "done",
            result: "Export the selected objects as FBX.",
            children: [{ id: "sub-2a", name: "calculator", arguments: "1 * 1", status: "done", result: "1" }],
          },
        ],
      },
    ];
  }
  if (!copy.settings.personaId) copy.settings = { ...defaultChatSettings(), ...copy.settings };
  return copy;
}
