export type SourceKind = "image" | "video" | "audio";

export type ResolvedSource =
  | { mode: "empty" }
  | { mode: "url"; url: string; kind: SourceKind }
  | { mode: "file"; path: string; kind: SourceKind };

const VIDEO = /\.(mp4|webm|mov|mkv|m4v)$/i;
const IMAGE = /\.(png|jpe?g|webp|gif|bmp)$/i;
const AUDIO = /\.(mp3|wav|flac|ogg|m4a)$/i;

export function mediaKind(name: string): SourceKind | null {
  const file = name.split(/[\\/]/).pop() || name;
  if (VIDEO.test(file)) return "video";
  if (IMAGE.test(file)) return "image";
  if (AUDIO.test(file)) return "audio";
  return null;
}

export function isSourceField(input: { name: string; kind: string; label?: string; classType?: string }, value: string): SourceKind | null {
  const name = input.name.toLowerCase();
  const label = (input.label || "").toLowerCase();
  const cls = (input.classType || "").toLowerCase();
  const named = name === "file" || name === "upload" || name === "mask" || name.includes("video") || name.includes("image") || name.includes("audio") || label === "file" || label.startsWith("file ");
  const loader = /loadimage|loadvideo|loadaudio|vhs_load|loadimagemask/.test(cls);
  const fromValue = mediaKind(value.trim());
  const blocked = ["text", "prompt", "number", "seed", "boolean", "sampler", "model"].includes(input.kind) && !named && !loader;
  if (blocked) return null;
  if (!named && !loader && input.kind !== "image" && input.kind !== "video" && input.kind !== "audio" && !fromValue) return null;
  if (fromValue) return fromValue;
  if (input.kind === "video" || name.includes("video") || cls.includes("video")) return "video";
  if (input.kind === "audio" || name.includes("audio") || cls.includes("audio")) return "audio";
  return "image";
}

export function resolveSource(raw: string, comfyOrigin: string, kindHint: SourceKind): ResolvedSource {
  const value = raw.trim();
  if (!value) return { mode: "empty" };
  const kind = mediaKind(value) || kindHint;
  if (value.startsWith("data:") || value.startsWith("blob:") || value.startsWith("http://") || value.startsWith("https://")) {
    return { mode: "url", url: value, kind };
  }
  if (/^[a-zA-Z]:[\\/]/.test(value) || value.startsWith("/") || value.startsWith("\\\\")) {
    return { mode: "file", path: value, kind };
  }
  const normalized = value.replace(/\\/g, "/").replace(/^\/+/, "");
  const slash = normalized.lastIndexOf("/");
  const filename = slash >= 0 ? normalized.slice(slash + 1) : normalized;
  const subfolder = slash >= 0 ? normalized.slice(0, slash) : "";
  const origin = (comfyOrigin || "http://127.0.0.1:8188").replace(/\/$/, "");
  const params = new URLSearchParams({ filename, type: "input" });
  if (subfolder) params.set("subfolder", subfolder);
  return { mode: "url", url: `${origin}/view?${params.toString()}`, kind };
}
