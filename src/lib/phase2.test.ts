import { describe, expect, it } from "vitest";
import { api } from "../api";
import { dequeueApproval, enqueueApproval } from "./chatText";
import { defaultChatSettings, TOOL_TOGGLES } from "../types";

describe("Phase 2 v0.9.0 settings & studio API", () => {
  it("enables ComfyUI tool toggle by default and keeps Plan Mode off by default", () => {
    const settings = defaultChatSettings();
    expect(settings.plan).toBe(false);
    expect(settings.tools.comfy).toBe(true);
    expect(TOOL_TOGGLES.some((item) => item.key === "comfy")).toBe(true);
  });

  it("manages Project Hubs and chat assignment in preview mode", async () => {
    const project = await api.saveProject({
      id: "",
      name: "UE5 Fantasy RPG",
      description: "Action RPG",
      workspace: "C:\\Unreal Projects\\FantasyRPG",
      kbCollectionId: "ue5-kb",
      instructions: "Follow GAS best practices.",
      comfySubfolder: "FantasyRPG",
    });
    expect(project.id).toBeTruthy();
    const projects = await api.listProjects();
    expect(projects.some((p) => p.id === project.id)).toBe(true);

    const chat = await api.createChat("local", "Qwen2.5-7B-Instruct-Q4_K_M.gguf", project.id);
    expect(chat.projectId).toBe(project.id);

    await api.deleteProject(project.id);
    const after = await api.listProjects();
    expect(after.some((p) => p.id === project.id)).toBe(false);
  });

  it("discovers and imports local MCP servers with approval rules", async () => {
    const found = await api.discoverLocalMcpServers();
    expect(found.some((srv) => srv.name === "unreal-mcp" && srv.transport === "http")).toBe(true);
    expect(found.some((srv) => srv.name === "blender-mcp" && srv.transport === "stdio")).toBe(true);

    const updated = await api.importLocalMcpServers([
      {
        id: "u1",
        name: "unreal-mcp",
        command: "",
        args: [],
        url: "http://127.0.0.1:8000/mcp",
        approval: "writes",
        enabled: true,
      },
    ]);
    expect(updated.mcpServers.some((srv) => srv.name === "unreal-mcp")).toBe(true);
  });

  it("saves, runs, and deletes scheduled tasks in preview mode", async () => {
    const task = await api.saveSchedule({
      id: "",
      name: "Morning check",
      prompt: "Summarize open items.",
      scheduleKind: "daily",
      intervalMinutes: 60,
      dailyTime: "09:00",
      provider: "local",
      modelId: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
      projectId: "",
      agentId: "",
      enabled: true,
      lastRunAt: "",
      lastStatus: "",
      lastOutput: "",
      lastChatId: "",
      createdAt: "",
    });
    expect(task.id).toBeTruthy();
    const ran = await api.runScheduleNow(task.id);
    expect(ran.lastStatus).toBe("done");
    await api.deleteSchedule(task.id);
    const list = await api.listSchedules();
    expect(list.some((item) => item.id === task.id)).toBe(false);
  });

  it("queues and dequeues concurrent cloud subagent tool approvals in FIFO order", () => {
    let queue: string[] = [];
    queue = enqueueApproval(queue, "helper-1-shell");
    queue = enqueueApproval(queue, "helper-2-mcp");
    queue = enqueueApproval(queue, "helper-1-shell"); // duplicate ignored
    expect(queue).toEqual(["helper-1-shell", "helper-2-mcp"]);

    queue = dequeueApproval(queue, "helper-1-shell");
    expect(queue).toEqual(["helper-2-mcp"]);

    queue = dequeueApproval(queue, "helper-2-mcp");
    expect(queue).toEqual([]);
  });
});
