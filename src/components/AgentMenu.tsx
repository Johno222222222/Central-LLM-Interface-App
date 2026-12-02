import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { previewAgents, previewHash } from "../lib/studioPreview";
import { usePopoverDismiss } from "../lib/usePopoverDismiss";
import type { AgentProfile } from "../types";

const TOOL_NAMES = [
  "comfy",
  "code",
  "mcp",
  "web_search",
  "web_fetch",
  "files",
  "shell",
  "calculator",
  "weather",
  "search_knowledge",
];

function emptyDraft(): AgentProfile {
  return {
    id: "",
    name: "",
    modelId: "",
    provider: "local",
    prompt: "",
    tools: [],
  };
}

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
  const [draft, setDraft] = useState<AgentProfile>(emptyDraft);
  const [notice, setNotice] = useState("");
  const btnRef = useRef<HTMLButtonElement>(null);
  const popRef = useRef<HTMLDivElement>(null);

  usePopoverDismiss([btnRef, popRef], open, () => setOpen(false));

  useEffect(() => {
    void api.listAgents().then(setAgents).catch(() => setAgents([]));
  }, [open]);

  const selected = agents.find((agent) => agent.id === agentId);

  async function save() {
    setNotice("");
    if (!draft.name.trim()) {
      if (agentId) {
        setOpen(false);
        return;
      }
      setNotice("Enter an agent name first, or click Close.");
      return;
    }
    try {
      const saved = await api.saveAgent({ ...draft, name: draft.name.trim() });
      setAgents(await api.listAgents());
      onChange(saved.id);
      setDraft(emptyDraft());
      setOpen(false);
    } catch (reason) {
      setNotice(typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "Could not save agent.");
    }
  }

  async function remove() {
    if (!agentId) return;
    setNotice("");
    try {
      await api.deleteAgent(agentId);
      setAgents(await api.listAgents());
      onChange("");
      setDraft(emptyDraft());
      setOpen(false);
    } catch (reason) {
      setNotice(typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "Could not delete agent.");
    }
  }

  return (
    <>
      <button
        ref={btnRef}
        type="button"
        className={agentId ? "chip on" : "chip"}
        disabled={disabled}
        onClick={() => setOpen((value) => !value)}
      >
        {selected ? selected.name : "Agent"}
      </button>
      {open ? (
        <div ref={popRef} className="popover tools-menu" role="dialog" aria-label="Agents">
          {agents.map((agent) => (
            <div key={agent.id} className="choice-row">
              <button
                type="button"
                className={agent.id === agentId ? "choice on" : "choice"}
                onClick={() => {
                  onChange(agent.id === agentId ? "" : agent.id);
                  setOpen(false);
                }}
              >
                {agent.name}
                <small>{agent.modelId || "Current model"}</small>
              </button>
              <button
                type="button"
                className="secondary row-btn"
                onClick={() => {
                  setDraft({ ...agent });
                  setNotice("");
                }}
              >
                Edit
              </button>
            </div>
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
          <p className="hint">Leave tools unchecked to allow every tool enabled in the chat, or check specific tools to restrict this agent.</p>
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
          {notice ? <p className="hint">{notice}</p> : null}
          <div className="choice-row">
            <button type="button" className="primary" onClick={() => void save()}>
              Save
            </button>
            <button
              type="button"
              className="secondary"
              disabled={!agentId}
              onClick={() => void remove()}
            >
              Delete
            </button>
            <button type="button" className="secondary" onClick={() => setOpen(false)}>
              Close
            </button>
          </div>
        </div>
      ) : null}
    </>
  );
}
