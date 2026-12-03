import { describe, expect, it } from "vitest";
import { BUILTIN_SLASH_COMMANDS, computeSlashSuggestions } from "./SlashCommandMenu";
import type { AgentProfile, SkillSummary } from "../types";

describe("SlashCommandMenu suggestions", () => {
  const agents: AgentProfile[] = [
    { id: "a1", name: "Quality Control & Auditor", modelId: "Agents-A1-4B-Q4_K_M.gguf", provider: "local", prompt: "Audit.", tools: [] },
    { id: "a2", name: "Code & Systems Engineer", modelId: "Qwen3.5-9B.Q4_K_M.gguf", provider: "local", prompt: "Code.", tools: [] },
  ];
  const skills: SkillSummary[] = [
    { id: "debugging-root-cause", name: "debugging-root-cause", description: "Debugging loop", source: "App", path: "SKILL.md" },
    { id: "unreal-58-cpp-gas-blueprint", name: "unreal-58-cpp-gas-blueprint", description: "UE 5.8 C++ & GAS", source: "Antigravity", path: "SKILL.md" },
  ];

  it("shows all commands on bare '/' and filters by command prefix", () => {
    expect(computeSlashSuggestions("/", agents, skills).length).toBe(BUILTIN_SLASH_COMMANDS.length);
    const rev = computeSlashSuggestions("/rev", agents, skills);
    expect(rev.map((s) => s.command)).toEqual(["/review"]);
    expect(computeSlashSuggestions("hello /plan", agents, skills)).toEqual([]);
  });

  it("autocompletes saved agents and discovered skills dynamically", () => {
    const ag = computeSlashSuggestions("/agent qual", agents, skills);
    expect(ag.map((s) => s.title)).toEqual(["/agent Quality Control & Auditor"]);
    const sk = computeSlashSuggestions("/skill debug", agents, skills);
    expect(sk.map((s) => s.title)).toEqual(["/skill debugging-root-cause"]);
  });
});
