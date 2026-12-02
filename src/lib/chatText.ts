import type { CatalogModel, Effort, ProviderId } from "../types";

const EFFORTS: Effort[] = ["default", "low", "medium", "high"];

export function cycleEffort(current: Effort): Effort {
  const index = EFFORTS.indexOf(current);
  return EFFORTS[(index + 1) % EFFORTS.length];
}

export function effortLabel(effort: Effort): string {
  switch (effort) {
    case "low":
      return "Low";
    case "medium":
      return "Medium";
    case "high":
      return "High";
    default:
      return "Default";
  }
}

export function formatElapsed(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  const pad = (value: number) => value.toString().padStart(2, "0");
  if (hours > 0) return `${hours}:${pad(minutes)}:${pad(seconds)}`;
  return `${minutes}:${pad(seconds)}`;
}

export function formatTokens(value: number): string {
  if (value < 1000) return String(Math.max(0, Math.round(value)));
  const tenths = Math.round(value / 100);
  const whole = Math.floor(tenths / 10);
  const frac = tenths % 10;
  return frac === 0 ? `${whole}K` : `${whole}.${frac}K`;
}

export function formatContext(used: number, limit: number): string {
  return `${formatTokens(used)}/${formatTokens(limit)}`;
}

export function estimateTokens(text: string): number {
  if (!text) return 0;
  return Math.ceil(text.length / 4);
}

export interface ModelGroup {
  provider: ProviderId;
  family: string;
  models: CatalogModel[];
}

const PROVIDER_ORDER: ProviderId[] = [
  "local",
  "ollama",
  "ollama-cloud",
  "openai",
  "anthropic",
  "gemini",
  "deepseek",
  "openrouter",
];

export function chatPickerModels(models: CatalogModel[]): CatalogModel[] {
  return models.filter((model) => model.chatCapable !== false);
}

export type ToolBodyPart = { kind: "text"; text: string } | { kind: "reads"; title: string; raw: string };

const TOOL_JSON = /```(?:json)?\s*(\{[\s\S]*?\})\s*```/gi;

function toolPath(block: string): string | null {
  try {
    const value = JSON.parse(block) as { action?: string; name?: string; path?: string };
    const name = value.action || value.name || "";
    if (name !== "code_read" && name !== "code_list") return null;
    return value.path || name;
  } catch {
    return null;
  }
}

export function splitToolJson(markdown: string): ToolBodyPart[] {
  const parts: ToolBodyPart[] = [];
  let cursor = 0;
  let pending: string[] = [];
  let raw = "";
  const flush = () => {
    if (pending.length === 0) return;
    parts.push({
      kind: "reads",
      title: pending.length === 1 ? "Read 1 file" : `Read ${pending.length} files`,
      raw,
    });
    pending = [];
    raw = "";
  };
  for (const match of markdown.matchAll(TOOL_JSON)) {
    const path = toolPath(match[1]);
    const index = match.index ?? 0;
    if (!path) continue;
    if (pending.length === 0) {
      const before = markdown.slice(cursor, index).trim();
      if (before) parts.push({ kind: "text", text: before });
    } else {
      const between = markdown.slice(cursor, index).trim();
      if (between && between !== "```") {
        flush();
        parts.push({ kind: "text", text: between });
      }
    }
    pending.push(path);
    raw = raw ? `${raw}\n${match[0]}` : match[0];
    cursor = index + match[0].length;
  }
  flush();
  const rest = markdown.slice(cursor).trim();
  if (rest) parts.push({ kind: "text", text: rest });
  if (parts.length === 0) parts.push({ kind: "text", text: markdown });
  return parts;
}

export function stripToolJson(markdown: string): string {
  return splitToolJson(markdown)
    .filter((part) => part.kind === "text")
    .map((part) => (part.kind === "text" ? part.text : ""))
    .join("\n\n")
    .trim();
}

export function assistantErrorText(content: string, status: string, error?: string | null): string {
  const problem = error?.trim() ?? "";
  if (status !== "error" || !problem) return content;
  if (!content.trim() || content === problem) return problem;
  if (content.includes(problem)) return content;
  return `${content}\n\n${problem}`;
}

export function groupModels(models: CatalogModel[]): ModelGroup[] {
  const groups = new Map<string, ModelGroup>();
  const ordered = [...models].sort((a, b) => {
    const provider = PROVIDER_ORDER.indexOf(a.provider) - PROVIDER_ORDER.indexOf(b.provider);
    if (provider !== 0) return provider;
    return a.family.localeCompare(b.family) || a.name.localeCompare(b.name);
  });
  for (const model of ordered) {
    const key = `${model.provider}::${model.family}`;
    const existing = groups.get(key);
    if (existing) {
      existing.models.push(model);
    } else {
      groups.set(key, { provider: model.provider, family: model.family, models: [model] });
    }
  }
  return [...groups.values()];
}

export function providerLabel(provider: ProviderId): string {
  switch (provider) {
    case "local":
      return "Local";
    case "ollama":
      return "Ollama";
    case "ollama-cloud":
      return "Ollama Cloud";
    case "openai":
      return "OpenAI";
    case "anthropic":
      return "Anthropic";
    case "gemini":
      return "Gemini";
    case "deepseek":
      return "DeepSeek";
    case "openrouter":
      return "OpenRouter";
  }
}

export function enqueueApproval(queue: string[], id: string): string[] {
  if (!id || queue.includes(id)) return queue;
  return [...queue, id];
}

export function dequeueApproval(queue: string[], id: string): string[] {
  return queue.filter((item) => item !== id);
}
