import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ContextLimitModal } from "./ContextLimitModal";
import { defaultChatSettings, type CatalogModel, type Chat, type ContextLimitNotice } from "../types";

const sampleChat: Chat = {
  id: "chat-1",
  title: "Long Unreal refactor",
  createdAt: "2026-12-02T00:00:00Z",
  updatedAt: "2026-12-02T00:00:00Z",
  modelId: "gemma-4-12B-Q4_K_M.gguf",
  provider: "local",
  messages: [],
  settings: defaultChatSettings(),
  contextUsed: 32000,
  contextLimit: 32768,
  projectId: "proj-1",
};

const sampleNotice: ContextLimitNotice = {
  chatId: "chat-1",
  messageId: "msg-1",
  modelId: "gemma-4-12B-Q4_K_M.gguf",
  contextLimit: 32768,
  kvQuant: "q8_0",
  vramMib: 12288,
  modelMax: 131072,
  reason: "This local model is at its safe 12 GB VRAM context ceiling (32K tokens with q8_0 KV cache).",
};

const cloudModel: CatalogModel = {
  id: "gpt-4.1-mini",
  name: "gpt-4.1-mini",
  provider: "openai",
  family: "OpenAI",
  contextLimit: 128000,
  installed: true,
  loaded: false,
  keySaved: true,
  chatCapable: true,
};

describe("ContextLimitModal", () => {
  it("renders all three recovery options when a cloud model key is saved", () => {
    const html = renderToStaticMarkup(
      <ContextLimitModal
        notice={sampleNotice}
        chat={sampleChat}
        models={[cloudModel]}
        busy={false}
        onSummarizeContinue={vi.fn()}
        onFreshChat={vi.fn()}
        onSwitchCloud={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    expect(html).toContain("Context limit reached");
    expect(html).toContain("q8_0 KV cache");
    expect(html).toContain("12 GB GPU");
    expect(html).toContain("Summarize &amp; continue");
    expect(html).toContain("Start a fresh chat");
    expect(html).toContain("Switch &amp; continue");
    expect(html).toContain("gpt-4.1-mini");
  });

  it("shows Settings shortcut when no cloud provider key is configured", () => {
    const unsavedCloud: CatalogModel = { ...cloudModel, keySaved: false };
    const html = renderToStaticMarkup(
      <ContextLimitModal
        notice={sampleNotice}
        chat={sampleChat}
        models={[unsavedCloud]}
        busy={false}
        onSummarizeContinue={vi.fn()}
        onFreshChat={vi.fn()}
        onSwitchCloud={vi.fn()}
        onOpenSettings={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    expect(html).toContain("No cloud API keys saved yet");
    expect(html).toContain("Open Settings");
  });
});
