import { useEffect, useState } from "react";
import { api } from "../api";
import { previewAgents, previewHash } from "../lib/studioPreview";
import type { AgentProfile } from "../types";

const TOOL_NAMES = ["web_search", "files", "shell", "calculator", "weather", "search_knowledge"];

export function AgentMenu({
  agentId,
  disabled,
  onChange,
}: {
  agentId: string;
  disabled: boolean;
  onChange: (agentId: string) => void;
}) {
  const [open, setOpen] = useState(previewHash() === "agent-preview");
  const [agents, setAgents] = useState<AgentProfile[]>(() => (previewHash() === "agent-preview" ? previewAgents : []));
  const [draft, setDraft] = useState<AgentProfile>({
    id: "",
    name: "",
    modelId: "",
    provider: "local",
    prompt: "",
    tools: ["calculator"],
  });

  useEffect(() => {
    void api.listAgents().then(setAgents).catch(() => setAgents([]));
  }, [open]);

  const selected = agents.find((agent) => agent.id === agentId);

  async function save() {
    if (!draft.name.trim()) return;
    const saved = await api.saveAgent({ ...draft, name: draft.name.trim() });
    setAgents(await api.listAgents());
    onChange(saved.id);
    setDraft({ id: "", name: "", modelId: "", provider: "local", prompt: "", tools: ["calculator"] });
  }

  return (
    <>
      <button type="button" className={agentId ? "chip on" : "chip"} disabled={disabled} onClick={() => setOpen((value) => !value)}>
        {selected ? selected.name : "Agent"}
      </button>
      {open ? (
        <div className="popover tools-menu" role="dialog" aria-label="Agents">
          {agents.map((agent) => (
            <button
              key={agent.id}
              type="button"
              className={agent.id === agentId ? "choice on" : "choice"}
              onClick={() => onChange(agent.id === agentId ? "" : agent.id)}
            >
              {agent.name}
              <small>{agent.modelId || "Current model"}</small>
            </button>
          ))}
          <label className="field">
            Name
            <input aria-label="Agent name" value={draft.name} onChange={(event) => setDraft({ ...draft, name: event.target.value })} />
          </label>
          <label className="field">
            Model
            <input aria-label="Agent model" value={draft.modelId} onChange={(event) => setDraft({ ...draft, modelId: event.target.value })} placeholder="Leave empty to use the chat model" />
          </label>
          <label className="field">
            System prompt
            <textarea aria-label="Agent prompt" rows={3} value={draft.prompt} onChange={(event) => setDraft({ ...draft, prompt: event.target.value })} />
          </label>
          <div className="choice-row">
            {TOOL_NAMES.map((name) => (
              <label key={name} className="check">
                <input
                  type="checkbox"
                  checked={draft.tools.includes(name)}
                  onChange={() =>
                    setDraft({
                      ...draft,
                      tools: draft.tools.includes(name) ? draft.tools.filter((item) => item !== name) : [...draft.tools, name],
                    })
                  }
                />
                {name}
              </label>
            ))}
          </div>
          <div className="choice-row">
            <button type="button" className="primary" onClick={() => void save()}>
              Save
            </button>
            <button
              type="button"
              className="secondary"
              disabled={!agentId}
              onClick={() => {
                void api.deleteAgent(agentId).then(() => api.listAgents().then(setAgents));
                onChange("");
              }}
            >
              Delete
            </button>
          </div>
        </div>
      ) : null}
    </>
  );
}
