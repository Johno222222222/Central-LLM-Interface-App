import type { BenchResult, BenchWinner, CatalogModel, ProviderId } from "../types";

export function isCloudProvider(provider: ProviderId | string): boolean {
  return provider !== "local" && provider !== "ollama";
}

export type ModelRoleFilter =
  | "all"
  | "pinned"
  | "Coding"
  | "Agent/tools"
  | "Sees images"
  | "Reasoning"
  | "Small and fast"
  | "non-chat";

export type ModelSortMode =
  | "recommended"
  | "role"
  | "name"
  | "size-asc"
  | "size-desc"
  | "speed"
  | "context";

export const ROLE_FILTER_CHIPS: { id: ModelRoleFilter; label: string; nonChatOnly?: boolean }[] = [
  { id: "all", label: "All" },
  { id: "pinned", label: "Pinned" },
  { id: "Coding", label: "Coding" },
  { id: "Agent/tools", label: "Agent/tools" },
  { id: "Sees images", label: "Vision" },
  { id: "Reasoning", label: "Reasoning" },
  { id: "Small and fast", label: "Fast" },
  { id: "non-chat", label: "Embed / TTS", nonChatOnly: true },
];

export const MODEL_SORT_OPTIONS: { id: ModelSortMode; label: string }[] = [
  { id: "recommended", label: "Recommended" },
  { id: "role", label: "Function / Role" },
  { id: "name", label: "Name (A–Z)" },
  { id: "size-asc", label: "Size (Smallest)" },
  { id: "size-desc", label: "Size (Largest)" },
  { id: "speed", label: "Speed (tok/s)" },
  { id: "context", label: "Max Context" },
];

export interface SpeedStats {
  genTps: number;
  ttftMs: number;
}

export function modelSpeedKey(provider: string, modelId: string): string {
  return `${provider}:${modelId}`;
}

export function speedMapFromBenchmarks(results: BenchResult[]): Map<string, SpeedStats> {
  const best = new Map<string, SpeedStats>();
  for (const row of results) {
    if (row.status !== "done" || !(row.genTps > 0)) continue;
    const key = modelSpeedKey(row.provider, row.modelId);
    const existing = best.get(key);
    if (!existing || row.genTps > existing.genTps) {
      best.set(key, { genTps: row.genTps, ttftMs: row.ttftMs });
    }
  }
  return best;
}

export function primaryRoleOf(model: CatalogModel): string {
  const tags = model.tags ?? [];
  if (model.chatCapable === false || tags.includes("Embedding") || tags.includes("Not a chat model")) {
    return "Utility / Non-chat";
  }
  if (tags.includes("Coding")) return "Coding";
  if (tags.includes("Agent/tools")) return "Agent/tools";
  if (tags.includes("Sees images") || Boolean(model.mmprojPath)) return "Vision";
  if (tags.includes("Reasoning")) return "Reasoning";
  if (tags.includes("Small and fast")) return "Small and fast";
  return "General";
}

const ROLE_ORDER: Record<string, number> = {
  Coding: 0,
  "Agent/tools": 1,
  Vision: 2,
  Reasoning: 3,
  "Small and fast": 4,
  General: 5,
  "Utility / Non-chat": 6,
};

export function maxContextOf(model: CatalogModel): number {
  return Math.max(model.contextQ8Max ?? 0, model.contextMax ?? 0, model.contextLimit ?? 0);
}

export function matchesModelFilter(
  model: CatalogModel,
  role: ModelRoleFilter,
  query: string,
): boolean {
  const needle = query.trim().toLowerCase();
  if (needle) {
    const haystack = `${model.name} ${model.family} ${model.provider} ${(model.tags ?? []).join(" ")}`.toLowerCase();
    if (!haystack.includes(needle)) return false;
  }
  if (role === "all") return true;
  if (role === "pinned") return Boolean(model.pinned);
  if (role === "non-chat") {
    return (
      model.chatCapable === false ||
      Boolean(model.tags?.some((tag) => tag === "Embedding" || tag === "Not a chat model"))
    );
  }
  if (role === "Sees images") {
    return Boolean(model.mmprojPath) || Boolean(model.tags?.includes("Sees images"));
  }
  return Boolean(model.tags?.includes(role));
}

export function sortCatalogModels(
  models: CatalogModel[],
  sort: ModelSortMode,
  winners: Set<string>,
  speeds: Map<string, SpeedStats>,
): CatalogModel[] {
  const copy = [...models];
  const speedOf = (m: CatalogModel) => speeds.get(modelSpeedKey(m.provider, m.id))?.genTps ?? 0;
  const isWinner = (m: CatalogModel) => winners.has(modelSpeedKey(m.provider, m.id));

  copy.sort((a, b) => {
    // Pinned always float to top in Recommended mode
    if (sort === "recommended") {
      if (Boolean(a.pinned) !== Boolean(b.pinned)) return a.pinned ? -1 : 1;
      if (a.loaded !== b.loaded) return a.loaded ? -1 : 1;
      if (isWinner(a) !== isWinner(b)) return isWinner(a) ? -1 : 1;
      return a.family.localeCompare(b.family) || a.name.localeCompare(b.name);
    }
    if (sort === "role") {
      const ra = ROLE_ORDER[primaryRoleOf(a)] ?? 99;
      const rb = ROLE_ORDER[primaryRoleOf(b)] ?? 99;
      if (ra !== rb) return ra - rb;
      if (Boolean(a.pinned) !== Boolean(b.pinned)) return a.pinned ? -1 : 1;
      return a.name.localeCompare(b.name);
    }
    if (sort === "name") {
      return a.name.localeCompare(b.name);
    }
    if (sort === "size-asc") {
      const sa = a.sizeBytes && a.sizeBytes > 0 ? a.sizeBytes : Number.MAX_SAFE_INTEGER;
      const sb = b.sizeBytes && b.sizeBytes > 0 ? b.sizeBytes : Number.MAX_SAFE_INTEGER;
      if (sa !== sb) return sa - sb;
      return a.name.localeCompare(b.name);
    }
    if (sort === "size-desc") {
      const sa = a.sizeBytes ?? 0;
      const sb = b.sizeBytes ?? 0;
      if (sa !== sb) return sb - sa;
      return a.name.localeCompare(b.name);
    }
    if (sort === "speed") {
      const sa = speedOf(a);
      const sb = speedOf(b);
      if (sa !== sb) return sb - sa;
      if (Boolean(a.pinned) !== Boolean(b.pinned)) return a.pinned ? -1 : 1;
      return a.name.localeCompare(b.name);
    }
    if (sort === "context") {
      const ca = maxContextOf(a);
      const cb = maxContextOf(b);
      if (ca !== cb) return cb - ca;
      return a.name.localeCompare(b.name);
    }
    return a.name.localeCompare(b.name);
  });
  return copy;
}

export function resolveAutoLocalModel(
  models: CatalogModel[],
  winners: BenchWinner[],
  speeds: Map<string, SpeedStats>,
  ctx: { hasImages: boolean; codeMode: boolean; planMode: boolean },
): CatalogModel | null {
  const candidates = models.filter(
    (m) =>
      (m.provider === "local" || m.provider === "ollama") &&
      m.installed &&
      m.chatCapable !== false &&
      !m.tags?.includes("Incomplete file") &&
      !m.tags?.includes("Paired projector"),
  );
  if (candidates.length === 0) return null;

  const speedOf = (m: CatalogModel) => speeds.get(modelSpeedKey(m.provider, m.id))?.genTps ?? 0;
  const winnerTaskFor = (m: CatalogModel, task: string) =>
    winners.some((w) => w.task === task && w.provider === m.provider && w.modelId === m.id);

  if (ctx.hasImages) {
    const vision = candidates.filter(
      (m) => Boolean(m.mmprojPath) || Boolean(m.tags?.includes("Sees images")),
    );
    if (vision.length > 0) {
      return [...vision].sort((a, b) => {
        if (Boolean(a.pinned) !== Boolean(b.pinned)) return a.pinned ? -1 : 1;
        const aa = a.tags?.includes("Agent/tools") ? 1 : 0;
        const ab = b.tags?.includes("Agent/tools") ? 1 : 0;
        if (aa !== ab) return ab - aa;
        if (Boolean(a.mmprojPath) !== Boolean(b.mmprojPath)) return a.mmprojPath ? -1 : 1;
        return speedOf(b) - speedOf(a) || a.name.localeCompare(b.name);
      })[0];
    }
  }

  if (ctx.codeMode || ctx.planMode) {
    const coders = candidates.filter(
      (m) =>
        m.tags?.includes("Coding") ||
        m.tags?.includes("Agent/tools") ||
        winnerTaskFor(m, "coding") ||
        winnerTaskFor(m, "tools"),
    );
    if (coders.length > 0) {
      return [...coders].sort((a, b) => {
        const wa = winnerTaskFor(a, "coding") || winnerTaskFor(a, "tools") ? 1 : 0;
        const wb = winnerTaskFor(b, "coding") || winnerTaskFor(b, "tools") ? 1 : 0;
        if (wa !== wb) return wb - wa;
        if (Boolean(a.pinned) !== Boolean(b.pinned)) return a.pinned ? -1 : 1;
        const ca = a.tags?.includes("Coding") ? 1 : 0;
        const cb = b.tags?.includes("Coding") ? 1 : 0;
        if (ca !== cb) return cb - ca;
        return speedOf(b) - speedOf(a) || a.name.localeCompare(b.name);
      })[0];
    }
  }

  // General chat: prefer pinned -> loaded -> highest speed -> Small and fast
  return [...candidates].sort((a, b) => {
    if (Boolean(a.pinned) !== Boolean(b.pinned)) return a.pinned ? -1 : 1;
    if (a.loaded !== b.loaded) return a.loaded ? -1 : 1;
    const sa = speedOf(a);
    const sb = speedOf(b);
    if (sa !== sb) return sb - sa;
    const fa = a.tags?.includes("Small and fast") ? 1 : 0;
    const fb = b.tags?.includes("Small and fast") ? 1 : 0;
    if (fa !== fb) return fb - fa;
    return a.name.localeCompare(b.name);
  })[0];
}

export function formatShortBytes(bytes?: number): string {
  if (!bytes || bytes <= 0) return "";
  const gb = bytes / 1024 ** 3;
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  return `${Math.max(1, Math.round(bytes / 1024 ** 2))} MB`;
}
