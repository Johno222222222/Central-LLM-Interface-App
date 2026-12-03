import { describe, expect, it } from "vitest";
import type { BenchResult, BenchWinner, CatalogModel } from "../types";
import {
  hasCustomDisplayName,
  isCloudProvider,
  isVisionModel,
  matchesModelFilter,
  modelDisplayName,
  modelSpeedKey,
  pickLargestVisionModel,
  resolveAutoLocalModel,
  sortCatalogModels,
  speedMapFromBenchmarks,
} from "./modelCatalog";

function sampleModel(overrides: Partial<CatalogModel>): CatalogModel {
  return {
    id: "demo.gguf",
    name: "demo.gguf",
    provider: "local",
    family: "Qwen",
    contextLimit: 8192,
    contextMax: 32768,
    installed: true,
    loaded: false,
    keySaved: true,
    chatCapable: true,
    sizeBytes: 4_500_000_000,
    tags: [],
    ...overrides,
  };
}

describe("modelCatalog sorting, filtering, pinning, and auto-router", () => {
  const models: CatalogModel[] = [
    sampleModel({
      id: "Qwen-Coder-14B.gguf",
      name: "Qwen-Coder-14B.gguf",
      sizeBytes: 9_000_000_000,
      contextMax: 65536,
      tags: ["Coding", "Agent/tools"],
    }),
    sampleModel({
      id: "Gemma-Vision-12B.gguf",
      name: "Gemma-Vision-12B.gguf",
      sizeBytes: 7_400_000_000,
      contextMax: 131072,
      mmprojPath: "mmproj-gemma.gguf",
      tags: ["Sees images"],
    }),
    sampleModel({
      id: "Qwen-Fast-4B.gguf",
      name: "Qwen-Fast-4B.gguf",
      sizeBytes: 2_600_000_000,
      contextMax: 32768,
      pinned: true,
      tags: ["Small and fast"],
    }),
    sampleModel({
      id: "nemotron-embed-1b.gguf",
      name: "nemotron-embed-1b.gguf",
      sizeBytes: 800_000_000,
      chatCapable: false,
      tags: ["Embedding"],
    }),
  ];

  const benches: BenchResult[] = [
    {
      id: "1",
      createdAt: "",
      batchId: "b1",
      provider: "local",
      modelId: "Qwen-Fast-4B.gguf",
      modelName: "Qwen-Fast-4B.gguf",
      task: "chat",
      status: "done",
      loadMs: 500,
      ttftMs: 120,
      promptTokens: 20,
      completionTokens: 60,
      promptTps: 200,
      genTps: 92.4,
      vramMib: 3100,
      error: "",
    },
    {
      id: "2",
      createdAt: "",
      batchId: "b1",
      provider: "local",
      modelId: "Qwen-Coder-14B.gguf",
      modelName: "Qwen-Coder-14B.gguf",
      task: "coding",
      status: "done",
      loadMs: 1200,
      ttftMs: 380,
      promptTokens: 40,
      completionTokens: 80,
      promptTps: 120,
      genTps: 44.1,
      vramMib: 9500,
      error: "",
    },
  ];

  const speeds = speedMapFromBenchmarks(benches);
  const winners = new Set<string>([modelSpeedKey("local", "Qwen-Coder-14B.gguf")]);

  it("filters by role, pinned, non-chat, and search query", () => {
    expect(models.filter((m) => matchesModelFilter(m, "pinned", "")).map((m) => m.id)).toEqual([
      "Qwen-Fast-4B.gguf",
    ]);
    expect(models.filter((m) => matchesModelFilter(m, "Sees images", "")).map((m) => m.id)).toEqual([
      "Gemma-Vision-12B.gguf",
    ]);
    expect(models.filter((m) => matchesModelFilter(m, "non-chat", "")).map((m) => m.id)).toEqual([
      "nemotron-embed-1b.gguf",
    ]);
    expect(models.filter((m) => matchesModelFilter(m, "all", "coder")).map((m) => m.id)).toEqual([
      "Qwen-Coder-14B.gguf",
    ]);
  });

  it("sorts by recommended, role, name, size, speed, and context", () => {
    expect(sortCatalogModels(models, "recommended", winners, speeds)[0].id).toBe("Qwen-Fast-4B.gguf");
    expect(sortCatalogModels(models, "role", winners, speeds)[0].id).toBe("Qwen-Coder-14B.gguf");
    expect(sortCatalogModels(models, "name", winners, speeds)[0].id).toBe("Gemma-Vision-12B.gguf");
    expect(sortCatalogModels(models, "size-asc", winners, speeds)[0].id).toBe("nemotron-embed-1b.gguf");
    expect(sortCatalogModels(models, "size-desc", winners, speeds)[0].id).toBe("Qwen-Coder-14B.gguf");
    expect(sortCatalogModels(models, "speed", winners, speeds)[0].id).toBe("Qwen-Fast-4B.gguf");
    expect(sortCatalogModels(models, "context", winners, speeds)[0].id).toBe("Gemma-Vision-12B.gguf");
  });

  it("routes Auto local model to Vision for images, Coding for code mode, and fastest pinned for chat", () => {
    const winnerList: BenchWinner[] = [
      {
        task: "coding",
        provider: "local",
        modelId: "Qwen-Coder-14B.gguf",
        modelName: "Qwen-Coder-14B.gguf",
        genTps: 44.1,
      },
    ];
    expect(
      resolveAutoLocalModel(models, winnerList, speeds, {
        hasImages: true,
        codeMode: false,
        planMode: false,
      })?.id,
    ).toBe("Gemma-Vision-12B.gguf");
    expect(
      resolveAutoLocalModel(models, winnerList, speeds, {
        hasImages: false,
        codeMode: true,
        planMode: false,
      })?.id,
    ).toBe("Qwen-Coder-14B.gguf");
    expect(
      resolveAutoLocalModel(models, winnerList, speeds, {
        hasImages: false,
        codeMode: false,
        planMode: false,
      })?.id,
    ).toBe("Qwen-Fast-4B.gguf");

    // Vision auto-router and pickLargestVisionModel prefer biggest local GGUF vision model
    const visionList: CatalogModel[] = [
      sampleModel({
        id: "Qwen2.5-Omni-3B-Q4_K_M.gguf",
        name: "Qwen2.5-Omni-3B-Q4_K_M.gguf",
        sizeBytes: 2_000_000_000,
        mmprojPath: "mmproj-omni.gguf",
        tags: ["Sees images", "Small and fast"],
      }),
      sampleModel({
        id: "Agents-A1-4B-Q4_K_M.gguf",
        name: "Agents-A1-4B-Q4_K_M.gguf",
        sizeBytes: 2_500_000_000,
        mmprojPath: "mmproj-a1.gguf",
        tags: ["Sees images", "Agent/tools"],
      }),
      sampleModel({
        id: "gemma-4-12B-agentic.gguf",
        name: "gemma-4-12B-agentic.gguf",
        displayName: "Gemma 4 12B Vision Agent",
        sizeBytes: 6_900_000_000,
        mmprojPath: "mmproj-gemma4.gguf",
        tags: ["Sees images", "Agent/tools"],
      }),
      sampleModel({
        id: "gemma4:12b",
        name: "gemma4:12b",
        provider: "ollama",
        sizeBytes: 7_500_000_000,
        mmprojPath: undefined,
        tags: ["Sees images"],
      }),
    ];
    expect(isVisionModel(visionList[0])).toBe(true);
    expect(isVisionModel(models[0])).toBe(false);
    expect(pickLargestVisionModel(visionList)?.id).toBe("gemma-4-12B-agentic.gguf");
    expect(
      resolveAutoLocalModel(visionList, [], new Map(), {
        hasImages: true,
        codeMode: false,
        planMode: false,
      })?.id,
    ).toBe("gemma-4-12B-agentic.gguf");

    // Fallback to Ollama vision when no local GGUF vision model exists
    expect(pickLargestVisionModel([visionList[3]])?.id).toBe("gemma4:12b");

    // Custom display names + fallback + filter matching
    expect(modelDisplayName(visionList[2], true)).toBe("Gemma 4 12B Vision Agent");
    expect(modelDisplayName(visionList[0], true)).toBe("Qwen2.5-Omni-3B-Q4_K_M");
    expect(hasCustomDisplayName(visionList[2])).toBe(true);
    expect(hasCustomDisplayName(visionList[0])).toBe(false);
    expect(matchesModelFilter(visionList[2], "all", "vision agent")).toBe(true);
    expect(matchesModelFilter(visionList[2], "all", "agentic.gguf")).toBe(true);

    expect(isCloudProvider("local")).toBe(false);
    expect(isCloudProvider("ollama")).toBe(false);
    expect(isCloudProvider("openai")).toBe(true);
    expect(isCloudProvider("ollama-cloud")).toBe(true);
  });
});
