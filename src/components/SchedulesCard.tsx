import { useEffect, useState } from "react";
import { api, onScheduleUpdated } from "../api";
import { chatPickerModels } from "../lib/chatText";
import type { AppSettings, CatalogModel, Project, ScheduledTask } from "../types";
import { PillSelect } from "./PillSelect";

export function SchedulesCard({
  settings,
  onChange,
  onNotice,
}: {
  settings: AppSettings;
  onChange: (settings: AppSettings) => void;
  onNotice: (text: string) => void;
}) {
  const [tasks, setTasks] = useState<ScheduledTask[]>([]);
  const [models, setModels] = useState<CatalogModel[]>([]);
  const [projects, setProjects] = useState<Project[]>([]);
  const [name, setName] = useState("");
  const [prompt, setPrompt] = useState("");
  const [scheduleKind, setScheduleKind] = useState<"interval" | "daily">("interval");
  const [intervalMinutes, setIntervalMinutes] = useState(60);
  const [dailyTime, setDailyTime] = useState("09:00");
  const [modelKey, setModelKey] = useState("");
  const [projectId, setProjectId] = useState("");
  const [orchestratorMode, setOrchestratorMode] = useState(false);
  const [runningId, setRunningId] = useState<string | null>(null);

  async function reload() {
    const [nextTasks, catalog, nextProjects] = await Promise.all([
      api.listSchedules(),
      api.listModels(),
      api.listProjects(),
    ]);
    setTasks(nextTasks);
    const usable = chatPickerModels(catalog);
    setModels(usable);
    setProjects(nextProjects);
    setModelKey((current) => {
      if (current) return current;
      const first = usable.find((m) => m.provider === "local") ?? usable[0];
      return first ? `${first.provider}::${first.id}` : "";
    });
  }

  useEffect(() => {
    void reload().catch(() => undefined);
    let stop = () => {};
    void onScheduleUpdated(() => {
      void api.listSchedules().then(setTasks).catch(() => undefined);
    }).then((unlisten) => {
      stop = unlisten;
    });
    return () => stop();
  }, []);

  async function addTask() {
    if (!name.trim() || !prompt.trim() || !modelKey) {
      onNotice("Fill in a name, prompt, and model for the scheduled task.");
      return;
    }
    const [provider, ...rest] = modelKey.split("::");
    const modelId = rest.join("::");
    try {
      await api.saveSchedule({
        id: "",
        name: name.trim(),
        prompt: prompt.trim(),
        scheduleKind,
        intervalMinutes: Math.max(5, intervalMinutes),
        dailyTime,
        provider: provider || "local",
        modelId,
        projectId,
        agentId: "",
        enabled: true,
        lastRunAt: "",
        lastStatus: "",
        lastOutput: "",
        lastChatId: "",
        createdAt: "",
        orchestratorMode,
      });
      setName("");
      setPrompt("");
      setOrchestratorMode(false);
      await reload();
      onNotice("Scheduled task saved.");
    } catch (reason) {
      onNotice(reason instanceof Error ? reason.message : "Could not save scheduled task.");
    }
  }

  async function toggleEnabled(task: ScheduledTask) {
    try {
      await api.saveSchedule({ ...task, enabled: !task.enabled });
      setTasks(await api.listSchedules());
    } catch (reason) {
      onNotice(reason instanceof Error ? reason.message : "Could not update schedule.");
    }
  }

  async function runNow(task: ScheduledTask) {
    setRunningId(task.id);
    try {
      const updated = await api.runScheduleNow(task.id);
      setTasks(await api.listSchedules());
      onNotice(`"${updated.name}" finished (${updated.lastStatus || "done"}).`);
    } catch (reason) {
      onNotice(reason instanceof Error ? reason.message : "Scheduled run failed.");
    } finally {
      setRunningId(null);
    }
  }

  async function remove(id: string) {
    try {
      await api.deleteSchedule(id);
      setTasks(await api.listSchedules());
    } catch (reason) {
      onNotice(reason instanceof Error ? reason.message : "Could not delete schedule.");
    }
  }

  return (
    <section className="card" data-setting="schedules">
      <h2>Scheduled tasks &amp; system tray</h2>
      <p className="hint">
        Recurring tasks run in the background. Standard schedules stay strictly read-only; enable <strong>Orchestrator Mode</strong> on a schedule to allow autonomous file creation, scripts, ComfyUI batches, and subagents (destructive OS commands remain blocked unattended).
      </p>
      <label className="check">
        <input
          type="checkbox"
          checked={Boolean(settings.minimizeToTray)}
          onChange={(event) => {
            void api
              .saveSettings({ ...settings, minimizeToTray: event.target.checked })
              .then((saved) => {
                onChange(saved);
                onNotice(
                  saved.minimizeToTray
                    ? "Closing the window now hides to the system tray so schedules keep running."
                    : "Closing the window now exits the app.",
                );
              });
          }}
        />
        Minimize to system tray when closing window
      </label>

      {tasks.length === 0 ? (
        <p className="muted">No scheduled tasks yet.</p>
      ) : (
        <div className="schedule-list">
          {tasks.map((task) => (
            <div key={task.id} className="schedule-row">
              <div className="schedule-head">
                <label className="check">
                  <input
                    type="checkbox"
                    checked={task.enabled}
                    onChange={() => void toggleEnabled(task)}
                  />
                  <strong>{task.name}</strong>
                </label>
                <div className="choice-row">
                  <span className="tag-bubble">
                    {task.scheduleKind === "daily"
                      ? `Daily ${task.dailyTime || "09:00"}`
                      : `Every ${task.intervalMinutes} min`}
                  </span>
                  <span className="tag-bubble">{task.modelId}</span>
                  <span className="tag-bubble">
                    {task.orchestratorMode ? "Orchestrator" : "Read-only"}
                  </span>
                  <button
                    type="button"
                    className="secondary row-btn"
                    disabled={runningId === task.id}
                    onClick={() => void runNow(task)}
                  >
                    {runningId === task.id ? "Running…" : "Run now"}
                  </button>
                  <button
                    type="button"
                    className="secondary row-btn"
                    onClick={() => void remove(task.id)}
                  >
                    Delete
                  </button>
                </div>
              </div>
              <p className="hint">{task.prompt}</p>
              {task.lastRunAt ? (
                <details>
                  <summary className="hint">
                    Last run: {task.lastStatus || "done"} · {new Date(task.lastRunAt).toLocaleString()}
                  </summary>
                  <p>{task.lastOutput || "(no output)"}</p>
                </details>
              ) : null}
            </div>
          ))}
        </div>
      )}

      <div className="schedule-form">
        <h3>Add scheduled task</h3>
        <label className="field">
          Task name
          <input
            aria-label="Scheduled task name"
            placeholder="e.g. Morning project recap"
            value={name}
            onChange={(event) => setName(event.target.value)}
          />
        </label>
        <label className="field">
          Prompt
          <textarea
            aria-label="Scheduled task prompt"
            rows={2}
            placeholder="Summarize recent notes and open tasks."
            value={prompt}
            onChange={(event) => setPrompt(event.target.value)}
          />
        </label>
        <div className="schedule-grid">
          <label className="field">
            Cadence
            <PillSelect
              label="Schedule cadence"
              value={scheduleKind}
              options={[
                { id: "interval", label: "Every N minutes" },
                { id: "daily", label: "Daily at local time" },
              ]}
              onChange={(value) => setScheduleKind(value === "daily" ? "daily" : "interval")}
            />
          </label>
          {scheduleKind === "interval" ? (
            <label className="field">
              Interval (minutes, min 5)
              <input
                type="number"
                min={5}
                max={10080}
                value={intervalMinutes}
                onChange={(event) => setIntervalMinutes(Math.max(5, Number(event.target.value) || 60))}
              />
            </label>
          ) : (
            <label className="field">
              Local time (24h HH:MM)
              <input
                type="time"
                value={dailyTime}
                onChange={(event) => setDailyTime(event.target.value)}
              />
            </label>
          )}
        </div>
        <div className="schedule-grid">
          <label className="field">
            Model
            <PillSelect
              label="Schedule model"
              value={modelKey}
              options={models.map((m) => ({
                id: `${m.provider}::${m.id}`,
                label: `${m.name} (${m.provider})`,
              }))}
              onChange={setModelKey}
            />
          </label>
          <label className="field">
            Project (optional)
            <PillSelect
              label="Schedule project"
              value={projectId}
              options={[
                { id: "", label: "None" },
                ...projects.map((p) => ({ id: p.id, label: p.name })),
              ]}
              onChange={setProjectId}
            />
          </label>
        </div>
        <label className="check">
          <input
            type="checkbox"
            checked={orchestratorMode}
            onChange={(event) => setOrchestratorMode(event.target.checked)}
          />
          Run in Orchestrator Mode (autonomous file writes, ComfyUI, scripts &amp; subagents; destructive OS commands blocked unattended)
        </label>
        <button type="button" className="primary" onClick={() => void addTask()}>
          Add schedule
        </button>
      </div>
    </section>
  );
}
