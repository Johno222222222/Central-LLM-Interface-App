import type { AgentProfile, SkillSummary } from "../types";

export interface SlashSuggestion {
  id: string;
  command: string;
  insertText: string;
  title: string;
  description: string;
  runImmediately?: boolean;
}

export const BUILTIN_SLASH_COMMANDS: SlashSuggestion[] = [
  {
    id: "cmd-plan",
    command: "/plan",
    insertText: "/plan ",
    title: "/plan <task>",
    description: "Switch to read-only Plan mode (Planner model) and draft an approvable plan",
  },
  {
    id: "cmd-review",
    command: "/review",
    insertText: "/review ",
    title: "/review [focus]",
    description: "Run a read-only Quality-Control audit (Reviewer model) on code, plans, or logs",
  },
  {
    id: "cmd-agent",
    command: "/agent",
    insertText: "/agent ",
    title: "/agent <name> [task]",
    description: "Switch active specialist Agent profile & model (autocomplete below)",
  },
  {
    id: "cmd-skill",
    command: "/skill",
    insertText: "/skill ",
    title: "/skill <name> [task]",
    description: "Load an on-demand SKILL.md playbook into this turn",
  },
  {
    id: "cmd-learn",
    command: "/learn",
    insertText: "/learn ",
    title: "/learn <rule>",
    description: "Distill a permanent lesson into your layered Rules store",
  },
  {
    id: "cmd-compact",
    command: "/compact",
    insertText: "/compact",
    title: "/compact",
    description: "Summarize earlier messages cleanly into a fresh continuation thread",
    runImmediately: true,
  },
  {
    id: "cmd-night",
    command: "/night",
    insertText: "/night ",
    title: "/night <goal>",
    description: "Queue an autonomous task onto the overnight Night-Shift GPU queue",
  },
  {
    id: "cmd-unload",
    command: "/unload",
    insertText: "/unload",
    title: "/unload",
    description: "Unload loaded local GGUF models & free GPU VRAM immediately",
    runImmediately: true,
  },
];

export function computeSlashSuggestions(
  draft: string,
  agents: AgentProfile[],
  skills: SkillSummary[],
): SlashSuggestion[] {
  if (!draft.startsWith("/") || draft.includes("\n")) return [];
  const afterSlash = draft.slice(1);
  const spaceIdx = afterSlash.search(/\s/);

  // `/agent <partial>` autocomplete
  if (/^agent\s+/i.test(afterSlash)) {
    const rest = afterSlash.replace(/^agent\s+/i, "");
    const q = rest.toLowerCase();
    return agents
      .filter((a) => a.name.toLowerCase().includes(q) || !q)
      .slice(0, 6)
      .map((a) => ({
        id: `agent-${a.id}`,
        command: `/agent ${a.name}`,
        insertText: `/agent ${a.name} `,
        title: `/agent ${a.name}`,
        description: a.modelId ? `Specialist · ${a.modelId.replace(/\.gguf$/i, "")}` : "Specialist agent",
      }));
  }

  // `/skill <partial>` autocomplete
  if (/^skill\s+/i.test(afterSlash)) {
    const rest = afterSlash.replace(/^skill\s+/i, "");
    const q = rest.toLowerCase();
    return skills
      .filter((s) => s.name.toLowerCase().includes(q) || s.description.toLowerCase().includes(q) || !q)
      .slice(0, 6)
      .map((s) => ({
        id: `skill-${s.name}`,
        command: `/skill ${s.name}`,
        insertText: `/skill ${s.name} `,
        title: `/skill ${s.name}`,
        description: s.description || `${s.source} SKILL.md`,
      }));
  }

  // Command name prefix matching only while still typing the first token
  if (spaceIdx >= 0) return [];
  const needle = draft.toLowerCase();
  return BUILTIN_SLASH_COMMANDS.filter(
    (item) =>
      item.command.startsWith(needle) ||
      item.description.toLowerCase().includes(afterSlash.toLowerCase()),
  );
}

export function SlashCommandMenu({
  suggestions,
  activeIndex,
  onPick,
  onHover,
}: {
  suggestions: SlashSuggestion[];
  activeIndex: number;
  onPick: (item: SlashSuggestion) => void;
  onHover: (index: number) => void;
}) {
  if (suggestions.length === 0) return null;
  return (
    <div className="slash-menu" role="listbox" aria-label="Slash commands">
      {suggestions.map((item, idx) => (
        <button
          key={item.id}
          type="button"
          role="option"
          aria-selected={idx === activeIndex}
          className={idx === activeIndex ? "slash-item active" : "slash-item"}
          onMouseEnter={() => onHover(idx)}
          onMouseDown={(event) => {
            event.preventDefault();
            onPick(item);
          }}
        >
          <span className="slash-item-cmd">{item.title}</span>
          <span className="slash-item-desc">{item.description}</span>
        </button>
      ))}
    </div>
  );
}
