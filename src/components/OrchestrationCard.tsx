import { useEffect, useMemo, useState } from "react";
import { api, onSettingsChanged } from "../api";
import { chatPickerModels } from "../lib/chatText";
import { modelDisplayName } from "../lib/modelCatalog";
import type { AgentProfile, AppSettings, CatalogModel } from "../types";
import { PillSelect } from "./PillSelect";

const TOOL_CHOICES: { id: string; label: string }[] = [
  { id: "code_read", label: "code_read" },
  { id: "code_list", label: "code_list" },
  { id: "code_search", label: "code_search" },
  { id: "code_outline", label: "code_outline" },
  { id: "code_patch", label: "code_patch" },
  { id: "code_edit", label: "code_edit" },
  { id: "list_comfy_workflows", label: "list_comfy_workflows" },
  { id: "run_comfy_workflow", label: "run_comfy_workflow" },
  { id: "search_local_assets", label: "search_local_assets" },
  { id: "blender_process_mesh", label: "blender_process_mesh" },
  { id: "ue5_check_build_and_logs", label: "ue5_check_build_and_logs" },
  { id: "search_knowledge", label: "search_knowledge" },
  { id: "read_skill", label: "read_skill" },
  { id: "shell", label: "shell" },
  { id: "files", label: "files" },
  { id: "file_write", label: "file_write" },
  { id: "file_download", label: "file_download" },
  { id: "desktop_screenshot", label: "desktop_screenshot" },
  { id: "desktop_click", label: "desktop_click" },
  { id: "desktop_type", label: "desktop_type" },
  { id: "desktop_key", label: "desktop_key" },
  { id: "desktop_scroll", label: "desktop_scroll" },
  { id: "desktop_windows", label: "desktop_windows" },
  { id: "desktop_open", label: "desktop_open" },
  { id: "desktop_wait", label: "desktop_wait" },
  { id: "web_search", label: "web_search" },
  { id: "web_fetch", label: "web_fetch" },
  { id: "mcp", label: "mcp" },
];

function blankAgent(): AgentProfile {
  return {
    id: "",
    name: "",
    modelId: "",
    provider: "local",
    prompt: "",
    tools: [],
  };
}

export function OrchestrationCard({
  settings,
  onChange,
  onNotice,
}: {
  settings: AppSettings;
  onChange: (next: AppSettings) => void;
  onNotice: (text: string) => void;
}) {
  const [models, setModels] = useState<CatalogModel[]>([]);
  const [agents, setAgents] = useState<AgentProfile[]>([]);
  const [editing, setEditing] = useState<AgentProfile | null>(null);

  async function refreshAll() {
    const [catalog, agentList] = await Promise.all([
      api.listModels().catch(() => []),
      api.listAgents().catch(() => []),
    ]);
    setModels(catalog);
    setAgents(agentList);
  }

  useEffect(() => {
    void refreshAll();
    let stop = () => {};
    void onSettingsChanged(() => {
      void refreshAll();
    }).then((unlisten) => {
      stop = unlisten;
    });
    return () => stop();
  }, []);

  const pickerModels = useMemo(() => chatPickerModels(models), [models]);

  const roleOptions = useMemo(
    () => [
      { id: "", label: "Use current chat model", short: "Current chat model" },
      ...pickerModels.map((model) => ({
        id: model.id,
        label: `${modelDisplayName(model, true)} (${model.provider === "local" ? "Local" : model.provider})`,
        short: modelDisplayName(model, true),
      })),
    ],
    [pickerModels],
  );

  async function persist(patch: Partial<AppSettings>, message?: string) {
    try {
      const saved = await api.saveSettings({ ...settings, ...patch });
      onChange(saved);
      if (message) onNotice(message);
    } catch (reason) {
      onNotice(reason instanceof Error ? reason.message : "Could not save orchestration setting.");
    }
  }

  async function saveAgentDraft() {
    if (!editing || !editing.name.trim()) {
      onNotice("Enter a specialist agent name first.");
      return;
    }
    try {
      const matched = models.find((m) => m.id === editing.modelId);
      const saved = await api.saveAgent({
        ...editing,
        name: editing.name.trim(),
        provider: matched?.provider ?? (editing.provider || "local"),
      });
      setEditing(null);
      setAgents(await api.listAgents());
      onNotice(`Saved specialist agent "${saved.name}".`);
    } catch (reason) {
      onNotice(reason instanceof Error ? reason.message : "Could not save specialist agent.");
    }
  }

  async function removeAgent(agent: AgentProfile) {
    try {
      await api.deleteAgent(agent.id);
      setAgents(await api.listAgents());
      if (editing?.id === agent.id) setEditing(null);
      onNotice(`Removed agent "${agent.name}".`);
    } catch (reason) {
      onNotice(reason instanceof Error ? reason.message : "Could not delete specialist agent.");
    }
  }

  function resolveModelLabel(modelId: string): string {
    if (!modelId) return "Current chat model";
    const found = models.find((m) => m.id === modelId);
    return found ? modelDisplayName(found, true) : modelId;
  }

  return (
    <section className="card settings-card-full" data-setting="orchestration">
      <div className="orchestration-head">
        <div>
          <h2>Orchestration, Specialist Handoffs &amp; Agents</h2>
          <p className="hint">
            Route Plan, Execute, and Quality-Control reviews to specialized models, and manage the Specialist Agents your Orchestrator can invoke or hand off to.
          </p>
        </div>
        <button
          type="button"
          className="secondary small"
          onClick={() => setEditing(blankAgent())}
        >
          + New agent
        </button>
      </div>

      <div className="orchestrator-banner-box">
        <div className="orchestrator-banner-head">
          <div>
            <strong>Orchestrator Mode (Autonomous Single Point of Contact)</strong>
            <p className="hint">
              One main model plans, executes, delegates to specialist subagents, runs ComfyUI/scripts/downloads, and controls mouse &amp; keyboard via Windows UI Automation + screenshot grid. Destructive OS commands still prompt for confirmation.
            </p>
          </div>
        </div>
        <label className="check">
          <input
            type="checkbox"
            checked={Boolean(settings.defaultOrchestratorMode)}
            onChange={(event) =>
              void persist(
                { defaultOrchestratorMode: event.target.checked },
                event.target.checked
                  ? "New chats will start in Orchestrator Mode by default."
                  : "New chats will start in standard Chat mode.",
              )
            }
          />
          Default all new chats to Orchestrator Mode (Unrestricted + Destructive OS Guard)
        </label>
        <div className="orchestration-selects-2">
          <label className="field">
            Main Orchestrator Model (Local or Cloud)
            <PillSelect
              label="Main Orchestrator Model"
              value={settings.orchestratorModelId || ""}
              options={roleOptions}
              onChange={(id) => {
                const matched = models.find((m) => m.id === id);
                void persist(
                  {
                    orchestratorModelId: id,
                    orchestratorProvider: matched?.provider ?? "",
                  },
                  id
                    ? `Main Orchestrator set to ${matched ? modelDisplayName(matched, true) : id}.`
                    : "Orchestrator will use the active chat model.",
                );
              }}
            />
            <span className="hint">Provider-agnostic: pick your strongest local agentic model (e.g. Gemma 4 12B) or any cloud model.</span>
          </label>
          <label className="field">
            Orchestrator Step Budget (25–500)
            <input
              type="number"
              min={25}
              max={500}
              value={settings.orchestratorStepCap ?? 200}
              onChange={(event) => {
                const cap = Math.min(500, Math.max(25, Number(event.target.value) || 200));
                void persist({ orchestratorStepCap: cap }, `Orchestrator step cap set to ${cap}.`);
              }}
            />
            <span className="hint">Tool &amp; subagent calls allowed per Orchestrator turn before pausing (default 200).</span>
          </label>
        </div>
      </div>

      <label className="check">
        <input
          type="checkbox"
          checked={settings.localSubagentVramSwap !== false}
          onChange={(event) =>
            void persist(
              { localSubagentVramSwap: event.target.checked },
              event.target.checked
                ? "Local specialist sub-agents can swap GPU VRAM sequentially."
                : "Local sub-agents will stay on the active loaded model.",
            )
          }
        />
        Allow local sub-agents to swap 12 GB VRAM to specialist local GGUF models (slower ~5–10s per handoff, higher specialist accuracy)
      </label>

      <div className="orchestration-selects">
        <label className="field">
          Plan Mode Model (Planner)
          <PillSelect
            label="Plan Mode Model"
            value={settings.plannerModelId || ""}
            options={roleOptions}
            onChange={(id) => void persist({ plannerModelId: id }, "Updated Plan Mode specialist model.")}
          />
          <span className="hint">Auto-selected when clicking Plan or running /plan.</span>
        </label>
        <label className="field">
          Approve &amp; Execute Model (Executor)
          <PillSelect
            label="Execute Model"
            value={settings.executorModelId || ""}
            options={roleOptions}
            onChange={(id) => void persist({ executorModelId: id }, "Updated Plan Execute specialist model.")}
          />
          <span className="hint">Auto-handoff target when clicking Approve &amp; Execute on a Plan card.</span>
        </label>
        <label className="field">
          Quality-Control Reviewer (/review)
          <PillSelect
            label="Reviewer Model"
            value={settings.reviewerModelId || ""}
            options={roleOptions}
            onChange={(id) => void persist({ reviewerModelId: id }, "Updated /review specialist model.")}
          />
          <span className="hint">Auto-selected for read-only /review quality-control audits.</span>
        </label>
      </div>

      {agents.length > 0 ? (
        <div className="agent-roster-grid">
          {agents.map((agent) => (
            <div key={agent.id} className="agent-roster-card">
              <div className="agent-roster-top">
                <strong>{agent.name}</strong>
                <div className="button-row">
                  <button
                    type="button"
                    className="secondary small"
                    onClick={() => setEditing({ ...agent, tools: [...agent.tools] })}
                  >
                    Edit
                  </button>
                  <button
                    type="button"
                    className="secondary small"
                    onClick={() => void removeAgent(agent)}
                  >
                    Delete
                  </button>
                </div>
              </div>
              <span className="tag-bubble" title={agent.modelId || undefined}>
                {resolveModelLabel(agent.modelId)}
              </span>
              <p className="hint agent-roster-prompt">{agent.prompt}</p>
              <span className="hint">
                {agent.tools.length === 0 ? "All enabled chat tools" : `${agent.tools.length} scoped tool${agent.tools.length === 1 ? "" : "s"}`}
              </span>
            </div>
          ))}
        </div>
      ) : (
        <p className="hint">No saved specialist agents yet. Click &ldquo;+ New agent&rdquo; to create one.</p>
      )}

      {editing ? (
        <div className="agent-editor-box">
          <h3>{editing.id ? `Edit ${editing.name}` : "New Specialist Agent"}</h3>
          <div className="settings-inline-fields">
            <label className="field">
              Agent Name
              <input
                value={editing.name}
                placeholder="e.g. UE5 GAS Debugger"
                onChange={(event) => setEditing({ ...editing, name: event.target.value })}
              />
            </label>
            <label className="field">
              Assigned Specialist Model
              <PillSelect
                label="Assigned model"
                value={editing.modelId}
                options={roleOptions}
                onChange={(id) => {
                  const found = models.find((m) => m.id === id);
                  setEditing({
                    ...editing,
                    modelId: id,
                    provider: found?.provider ?? "local",
                  });
                }}
              />
            </label>
          </div>
          <label className="field">
            System Prompt
            <textarea
              rows={3}
              value={editing.prompt}
              placeholder="Role instructions, constraints, and verification expectations…"
              onChange={(event) => setEditing({ ...editing, prompt: event.target.value })}
            />
          </label>
          <div className="field">
            <span>Allowed Tools (leave all unchecked to allow every enabled chat tool)</span>
            <div className="choice-row">
              {TOOL_CHOICES.map((tool) => (
                <label key={tool.id} className="check">
                  <input
                    type="checkbox"
                    checked={editing.tools.includes(tool.id)}
                    onChange={() =>
                      setEditing({
                        ...editing,
                        tools: editing.tools.includes(tool.id)
                          ? editing.tools.filter((item) => item !== tool.id)
                          : [...editing.tools, tool.id],
                      })
                    }
                  />
                  {tool.label}
                </label>
              ))}
            </div>
          </div>
          <div className="button-row">
            <button type="button" className="primary small" onClick={() => void saveAgentDraft()}>
              Save agent
            </button>
            <button type="button" className="secondary small" onClick={() => setEditing(null)}>
              Cancel
            </button>
          </div>
        </div>
      ) : null}
    </section>
  );
}
