import { useEffect, useState } from "react";
import { api, onNightShiftUpdated } from "../api";
import type { CatalogModel, NightShiftItem, NightShiftStatus, Project } from "../types";

export function NightShiftDrawer({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}) {
  const [items, setItems] = useState<NightShiftItem[]>([]);
  const [status, setStatus] = useState<NightShiftStatus>({ running: false, activeId: "", queuedCount: 0 });
  const [models, setModels] = useState<CatalogModel[]>([]);
  const [projects, setProjects] = useState<Project[]>([]);
  const [title, setTitle] = useState("");
  const [prompt, setPrompt] = useState("");
  const [modelId, setModelId] = useState("");
  const [projectId, setProjectId] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function refresh() {
    try {
      const [list, st] = await Promise.all([api.listNightShift(), api.nightShiftStatus()]);
      setItems(list);
      setStatus(st);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Could not load Night-Shift queue.");
    }
  }

  useEffect(() => {
    if (!open) return;
    void refresh();
    void api
      .listModels()
      .then((catalog) => {
        const chatModels = catalog.filter((m) => m.installed && m.chatCapable !== false);
        setModels(chatModels);
        if (chatModels.length > 0) {
          const local = chatModels.find((m) => m.provider === "local") ?? chatModels[0];
          setModelId((current) => current || local.id);
        }
      })
      .catch(() => undefined);
    void api.listProjects().then(setProjects).catch(() => undefined);
    let stop = () => {};
    void onNightShiftUpdated(() => void refresh()).then((un) => {
      stop = un;
    });
    return () => stop();
  }, [open]);

  if (!open) return null;

  async function addJob() {
    if (!prompt.trim()) {
      setError("Write a prompt or goal before queueing.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const chosen = models.find((m) => m.id === modelId);
      await api.enqueueNightShift({
        title: title.trim() || prompt.trim().slice(0, 48),
        prompt: prompt.trim(),
        provider: chosen?.provider ?? "local",
        modelId: chosen?.id ?? modelId,
        projectId,
      });
      setTitle("");
      setPrompt("");
      await refresh();
      window.dispatchEvent(new CustomEvent("cllm-night-shift-changed"));
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Could not enqueue goal.");
    } finally {
      setBusy(false);
    }
  }

  async function startQueue() {
    setBusy(true);
    setError(null);
    try {
      const next = await api.runNightShiftNow();
      setStatus(next);
      await refresh();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Could not start Night-Shift queue.");
    } finally {
      setBusy(false);
    }
  }

  async function stopQueue() {
    await api.stopNightShift();
    await refresh();
  }

  async function clearDone() {
    await api.clearFinishedNightShift();
    await refresh();
    window.dispatchEvent(new CustomEvent("cllm-night-shift-changed"));
  }

  async function removeJob(id: string) {
    await api.deleteNightShift(id);
    await refresh();
    window.dispatchEvent(new CustomEvent("cllm-night-shift-changed"));
  }

  function jumpToChat(chatId: string) {
    window.dispatchEvent(new CustomEvent("cllm-navigate", { detail: { tab: "chat", focus: chatId } }));
    onClose();
  }

  const queuedCount = items.filter((i) => i.status === "queued").length;
  const finishedCount = items.filter((i) => ["done", "error", "cancelled"].includes(i.status)).length;

  return (
    <div className="drawer-backdrop" onClick={onClose}>
      <aside
        className="night-shift-drawer"
        role="dialog"
        aria-label="Night-Shift Sequential GPU Goal Queue"
        onClick={(event) => event.stopPropagation()}
      >
        <div className="drawer-header">
          <div>
            <h2>Night-Shift Queue</h2>
            <p className="hint">
              Runs queued goals one-by-one within your 12 GB GPU budget (ComfyUI VRAM swap, Blender 5.3 pipeline, UE 5.8 logs &amp; KB) and creates a Morning Digest chat.
            </p>
          </div>
          <button type="button" className="secondary small" onClick={onClose}>
            Close
          </button>
        </div>

        <div className="night-shift-form">
          <label className="field">
            Goal title
            <input
              placeholder="e.g. Clean AR-15 mesh + check GASPALS logs"
              value={title}
              onChange={(event) => setTitle(event.target.value)}
            />
          </label>
          <label className="field">
            Goal prompt
            <textarea
              rows={3}
              placeholder="Describe the overnight task. Safe Engine Bridge, KB, and ComfyUI tools run automatically."
              value={prompt}
              onChange={(event) => setPrompt(event.target.value)}
            />
          </label>
          <div className="night-shift-selects">
            <label className="field">
              Model
              <select value={modelId} onChange={(event) => setModelId(event.target.value)}>
                {models.map((m) => (
                  <option key={`${m.provider}:${m.id}`} value={m.id}>
                    {m.name} ({m.provider})
                  </option>
                ))}
              </select>
            </label>
            <label className="field">
              Project (optional)
              <select value={projectId} onChange={(event) => setProjectId(event.target.value)}>
                <option value="">None</option>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <div className="button-row">
            <button type="button" className="primary" disabled={busy} onClick={() => void addJob()}>
              Add to Night-Shift
            </button>
            {status.running ? (
              <button type="button" className="secondary" onClick={() => void stopQueue()}>
                Stop after current
              </button>
            ) : (
              <button
                type="button"
                className="secondary"
                disabled={busy || queuedCount === 0}
                onClick={() => void startQueue()}
              >
                Run Queue Now ({queuedCount})
              </button>
            )}
            {finishedCount > 0 ? (
              <button type="button" className="secondary" onClick={() => void clearDone()}>
                Clear Finished
              </button>
            ) : null}
          </div>
          {error ? <p className="status-bad">{error}</p> : null}
        </div>

        <div className="night-shift-list">
          <h3>Queued &amp; Completed Jobs ({items.length})</h3>
          {items.length === 0 ? (
            <p className="hint">No Night-Shift jobs yet. Queue goals above before stepping away.</p>
          ) : (
            items.map((item) => (
              <div key={item.id} className={`ns-job-card ${item.status}`}>
                <div className="ns-job-top">
                  <strong>{item.title}</strong>
                  <span className={`ns-status-pill ${item.status}`}>{item.status}</span>
                </div>
                <p className="ns-job-prompt">{item.prompt}</p>
                <div className="ns-job-meta">
                  <span>{item.modelId || "Auto local"}</span>
                  <div className="ns-job-actions">
                    {item.chatId ? (
                      <button
                        type="button"
                        className="secondary small"
                        onClick={() => jumpToChat(item.chatId)}
                      >
                        Open Chat
                      </button>
                    ) : null}
                    {item.status !== "running" ? (
                      <button
                        type="button"
                        className="secondary small"
                        onClick={() => void removeJob(item.id)}
                      >
                        Remove
                      </button>
                    ) : null}
                  </div>
                </div>
                {item.resultSummary ? <p className="ns-job-summary">{item.resultSummary}</p> : null}
              </div>
            ))
          )}
        </div>
      </aside>
    </div>
  );
}
