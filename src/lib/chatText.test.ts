import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { NAV } from "../types";
import { assistantErrorText, chatPickerModels, cycleEffort, formatContext, formatElapsed, groupModels, splitToolJson } from "./chatText";
import type { CatalogModel } from "../types";

describe("context meter", () => {
  it("matches the spec example", () => {
    expect(formatContext(118_800, 256_000)).toBe("118.8K/256K");
    expect(formatContext(8192, 8192)).toBe("8.2K/8.2K");
  });

  it("formats a reply duration", () => {
    expect(formatElapsed(0)).toBe("0:00");
    expect(formatElapsed(3200)).toBe("0:03");
    expect(formatElapsed(65_000)).toBe("1:05");
  });
});

describe("reasoning effort", () => {
  it("cycles default, low, medium, high", () => {
    expect(cycleEffort("default")).toBe("low");
    expect(cycleEffort("low")).toBe("medium");
    expect(cycleEffort("medium")).toBe("high");
    expect(cycleEffort("high")).toBe("default");
  });
});

describe("tool call collapse", () => {
  it("groups consecutive code_read json blocks into one row", () => {
    const text = [
      "Let me look.",
      "```json",
      '{"action":"code_read","path":"GameModes/WorldSettings.h"}',
      "```",
      "```json",
      '{"action":"code_read","path":"GameModes/WorldSettings.cpp"}',
      "```",
    ].join("\n");
    const parts = splitToolJson(text);
    expect(parts[0]).toEqual({ kind: "text", text: "Let me look." });
    expect(parts[1]).toMatchObject({ kind: "reads", title: "Read 2 files" });
  });
});

describe("chat errors", () => {
  it("puts the server error in an empty bubble and keeps a partial reply", () => {
    expect(assistantErrorText("", "error", "unknown model architecture: 'qwen35'")).toBe(
      "unknown model architecture: 'qwen35'",
    );
    expect(assistantErrorText("partial", "error", "llama-server returned an empty reply.")).toBe(
      "partial\n\nllama-server returned an empty reply.",
    );
    expect(assistantErrorText("done", "done", "ignored")).toBe("done");
  });

  it("hides GGUFs that are not chat models", () => {
    const models = [
      model("local", "Qwen", "Qwen3.5-9B.Q4_K_M.gguf"),
      { ...model("local", "TTS", "chatterbox-q8_0.gguf"), chatCapable: false },
    ];
    expect(chatPickerModels(models).map((item) => item.id)).toEqual(["Qwen3.5-9B.Q4_K_M.gguf"]);
    const broken = { ...model("local", "Rhea", "Rhea-4B.gguf"), tags: ["Incomplete file"] };
    expect(chatPickerModels([broken]).map((item) => item.id)).toEqual(["Rhea-4B.gguf"]);
    expect(broken.tags).toContain("Incomplete file");
  });
});

describe("model picker groups", () => {
  it("groups by provider and family with local first", () => {
    const models: CatalogModel[] = [
      model("openai", "GPT-4o", "gpt-4o"),
      model("local", "Qwen", "qwen.gguf"),
      model("local", "Llama", "llama.gguf"),
      model("openai", "GPT-4o", "gpt-4o-mini"),
    ];
    const groups = groupModels(models);
    expect(groups.map((group) => `${group.provider}:${group.family}`)).toEqual([
      "local:Llama",
      "local:Qwen",
      "openai:GPT-4o",
    ]);
    expect(groups[2].models.map((item) => item.id)).toEqual(["gpt-4o", "gpt-4o-mini"]);
  });
});

describe("navigation", () => {
  it("has the v0.1 menu and no Compare or Voice tab", () => {
    expect(NAV.map((item) => item.label)).toEqual([
      "Chat",
      "Create",
      "Benchmark",
      "Models",
      "Settings",
    ]);
    expect(NAV.some((item) => item.id === "benchmark" && item.soon)).toBe(false);
    const labels = NAV.map((item) => item.label).join(" ");
    expect(labels).not.toContain("Compare");
    expect(labels).not.toContain("Voice");
  });
});

describe("CI", () => {
  it("builds only on Windows", () => {
    const yaml = readFileSync(new URL("../../.github/workflows/ci.yml", import.meta.url), "utf8");
    expect(yaml).toContain("windows-latest");
    expect(yaml).not.toContain("macos-latest");
    expect(yaml).not.toContain("ubuntu-latest");
    expect(yaml).toContain("upload-artifact");
    expect(yaml).toContain("cuda-13.5");
  });
});

describe("installer", () => {
  it("stops the running app before NSIS replaces llama.dll", () => {
    const config = readFileSync(new URL("../../src-tauri/tauri.conf.json", import.meta.url), "utf8");
    const hooks = readFileSync(new URL("../../src-tauri/nsis/hooks.nsh", import.meta.url), "utf8");
    expect(config).toContain('"installerHooks": "nsis/hooks.nsh"');
    expect(hooks).toContain("NSIS_HOOK_PREINSTALL");
    expect(hooks).toContain("NSIS_HOOK_PREUNINSTALL");
    expect(hooks).toContain("taskkill.exe");
    expect(hooks).toContain("/IM llama-server.exe");
    expect(hooks).toContain("Sleep 2000");
  });
});

function model(provider: CatalogModel["provider"], family: string, id: string): CatalogModel {
  return {
    id,
    name: id,
    provider,
    family,
    contextLimit: 8192,
    installed: true,
    loaded: false,
    keySaved: provider === "local",
  };
}
