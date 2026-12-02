import { useEffect, useState, type ReactNode } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { api, isTauri, onCreateProgress } from "../api";
import { MeshView } from "../components/MeshView";
import { SplatView } from "../components/SplatView";
import { PillSelect } from "../components/PillSelect";
import { askConfirm, deleteAfterYes } from "../lib/confirm";
import { isSourceField, resolveSource, type SourceKind } from "../lib/mediaSource";
import type { ComfyStatus, CreateKind, CreateOutput, CreateRun, LibraryItem, Project, StoredWorkflow, WorkflowInput } from "../types";

const HEADERS: { id: CreateKind; label: string }[] = [
  { id: "image", label: "Image" },
  { id: "video", label: "Video" },
  { id: "music", label: "Music" },
  { id: "3d", label: "3D" },
];

const SUB_MODES: Record<CreateKind, { id: string; label: string }[]> = {
  image: [
    { id: "all", label: "All" },
    { id: "generate", label: "Generate" },
    { id: "edit", label: "Edit" },
    { id: "cutout", label: "Cutout" },
    { id: "upscale", label: "Upscale" },
    { id: "pose", label: "Pose" },
  ],
  video: [
    { id: "all", label: "All" },
    { id: "generate", label: "Generate" },
    { id: "control", label: "Control/Transfer" },
    { id: "inpaint", label: "Inpaint/Segment" },
    { id: "upscale", label: "Upscale" },
  ],
  music: [
    { id: "all", label: "All" },
    { id: "generate", label: "Generate" },
  ],
  "3d": [
    { id: "all", label: "All" },
    { id: "mesh", label: "Mesh / GLB" },
    { id: "splat", label: "Gaussian Splat" },
  ],
};

function inferSubMode(workflow: Pick<StoredWorkflow, "kind" | "name" | "subMode">): string {
  if (workflow.subMode && workflow.subMode.trim()) return workflow.subMode;
  const lower = workflow.name.toLowerCase();
  if (workflow.kind === "image") {
    if (lower.includes("upscale") || lower.includes("seedvr")) return "upscale";
    if (lower.includes("background remove") || lower.includes("rembg") || lower.includes("cutout") || lower.includes("segment")) return "cutout";
    if (lower.includes("pose") || lower.includes("sdpose") || lower.includes("depth") || lower.includes("moge") || lower.includes("geometry")) return "pose";
    if (lower.includes("edit") || lower.includes("inpaint")) return "edit";
    return "generate";
  }
  if (workflow.kind === "video") {
    if (lower.includes("upscale") || lower.includes("seedvr") || lower.includes("interpolat") || lower.includes("frame net")) return "upscale";
    if (lower.includes("inpaint") || lower.includes("segment") || lower.includes("sam3")) return "inpaint";
    if (lower.includes("motion transfer") || lower.includes("control") || lower.includes("pose") || lower.includes("sdpose")) return "control";
    return "generate";
  }
  if (workflow.kind === "3d") {
    return lower.includes("splat") || lower.includes("spz") || lower.includes("gaussian") ? "splat" : "mesh";
  }
  return "generate";
}

function isLocalPath(path: string): boolean {
  return /^[a-zA-Z]:[\\/]/.test(path) || path.startsWith("\\\\") || (path.startsWith("/") && !path.startsWith("//"));
}

export function CreateScreen() {
  const [kind, setKind] = useState<CreateKind>(() => {
    const saved = localStorage.getItem("create-kind");
    if (saved === "image" || saved === "video" || saved === "music" || saved === "3d") return saved;
    return "3d";
  });
  const [subMode, setSubMode] = useState("all");
  const [status, setStatus] = useState<ComfyStatus | null>(null);
  const [workflows, setWorkflows] = useState<StoredWorkflow[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [values, setValues] = useState<Record<string, string>>({});
  const [tags, setTags] = useState("");
  const [gitUrl, setGitUrl] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [progress, setProgress] = useState("Idle");
  const [busy, setBusy] = useState(false);
  const [runs, setRuns] = useState<CreateRun[]>([]);
  const [confirmBatch, setConfirmBatch] = useState(false);
  const [confirmInstall, setConfirmInstall] = useState(false);
  const [libraryKind, setLibraryKind] = useState<"image" | "video" | "audio" | "3d">("image");
  const [library, setLibrary] = useState<LibraryItem[]>([]);
  const [outputs, setOutputs] = useState<CreateOutput[]>([]);
  const [shown, setShown] = useState(0);
  const [livePreview, setLivePreview] = useState("");
  const [inputDir, setInputDir] = useState("");
  const [comfyOrigin, setComfyOrigin] = useState("http://127.0.0.1:8188");
  const [compare, setCompare] = useState(false);
  const [projects, setProjects] = useState<Project[]>([]);
  const [projectId, setProjectId] = useState("");
  const selected = workflows.find((item) => item.id === selectedId) ?? null;
  const header = HEADERS.find((item) => item.id === kind) ?? HEADERS[0];
  const subModeOptions = SUB_MODES[kind];
  const visible = workflows.filter(
    (item) => item.kind === kind && (subMode === "all" || inferSubMode(item) === subMode),
  );

  useEffect(() => {
    localStorage.setItem("create-kind", kind);
    setSubMode("all");
  }, [kind]);

  useEffect(() => {
    void refresh();
    let stop = () => {};
    void onCreateProgress((event) => {
      const max = event.max || 1;
      setProgress(`${event.message} ${event.value}/${max}${event.node ? ` · node ${event.node}` : ""}`);
      if (event.previewUrl) setLivePreview(event.previewUrl);
      if (event.status === "done") setLivePreview("");
    }).then((unlisten) => {
      stop = unlisten;
    });
    return () => stop();
  }, []);

  async function refresh() {
    const [nextStatus, nextWorkflows, settings, nextProjects] = await Promise.all([
      api.comfyStatus(),
      api.listWorkflows(),
      api.getSettings(),
      api.listProjects().catch(() => [] as Project[]),
    ]);
    setStatus(nextStatus);
    setWorkflows(nextWorkflows);
    setProjects(nextProjects);
    const root = settings.comfyPath.replace(/[\\/]+$/, "");
    setInputDir(nextStatus.inputDir || (root ? `${root}\\input` : ""));
    const host = settings.comfyHost.trim() || "127.0.0.1";
    setComfyOrigin(`http://${host}:${settings.comfyPort || 8188}`);
  }

  function choose(workflow: StoredWorkflow) {
    setCompare(false);
    setOutputs([]);
    setShown(0);
    setLivePreview("");
    setSelectedId(workflow.id);
    setTags(workflow.tags.join(", "));
    const next: Record<string, string> = {};
    for (const input of workflow.inputs) {
      const key = fieldKey(input);
      const batch = input.name.toLowerCase().includes("batch");
      next[key] = batch ? "1" : stringify(input.defaultValue);
    }
    setValues(next);
    void api.listCreateRuns(workflow.id).then((nextRuns) => {
      setRuns(nextRuns);
      const latest = nextRuns.find((run) => run.status === "done" && run.outputs.length > 0);
      setOutputs(latest?.outputs ?? []);
      setShown(0);
    });
  }

  useEffect(() => {
    void api.listLibrary(libraryKind).then(setLibrary).catch(() => setLibrary([]));
  }, [libraryKind, runs]);

  useEffect(() => {
    if (visible.length === 0) return;
    if (visible.some((item) => item.id === selectedId)) return;
    choose(visible[0]);
  }, [workflows, kind, subMode, selectedId]);

  async function importFile() {
    if (!isTauri()) {
      setNotice("Import runs in the Windows app, against your ComfyUI Desktop install.");
      return;
    }
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ multiple: false, filters: [{ name: "ComfyUI workflow", extensions: ["json"] }] });
    if (typeof picked !== "string") return;
    setNotice(null);
    try {
      const workflow = await api.importWorkflow(picked);
      setWorkflows(await api.listWorkflows());
      setKind((workflow.kind as CreateKind) || "image");
      choose(workflow);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function create(force: boolean) {
    if (!selected) return;
    const batch = selected.inputs.find((input) => input.name.toLowerCase().includes("batch"));
    if (batch && Number(values[fieldKey(batch)] || "1") > 1 && !force) {
      setConfirmBatch(true);
      return;
    }
    setConfirmBatch(false);
    setBusy(true);
    setNotice(null);
    setProgress("Sending the workflow to ComfyUI.");
    try {
      const payload = selected.inputs.flatMap((input) => {
        const value = typedValue(input, values[fieldKey(input)] ?? "");
        const targets = input.targets?.length ? input.targets : [{ nodeId: input.nodeId, name: input.name }];
        return targets.map((target) => ({ nodeId: target.nodeId, name: target.name, value }));
      });
      const activeProject = projects.find((project) => project.id === projectId);
      const result = await api.runWorkflow(selected.id, payload, activeProject?.comfySubfolder || undefined);
      setRuns((list) => [result, ...list]);
      setOutputs(result.outputs);
      setShown(0);
      setLivePreview("");
      setProgress("Create finished.");
    } catch (reason) {
      const message = reason instanceof Error ? reason.message : String(reason);
      setNotice(message);
      setProgress(message);
    } finally {
      setBusy(false);
    }
  }

  async function saveTags() {
    if (!selected) return;
    const next = tags.split(",").map((item) => item.trim()).filter(Boolean);
    await api.setWorkflowTags(selected.id, next);
    setWorkflows((list) => list.map((item) => (item.id === selected.id ? { ...item, tags: next } : item)));
  }

  async function saveSubMode(nextSubMode: string) {
    if (!selected) return;
    await api.setWorkflowSubMode(selected.id, nextSubMode);
    setWorkflows((list) => list.map((item) => (item.id === selected.id ? { ...item, subMode: nextSubMode } : item)));
  }

  async function stopRun() {
    setProgress("Stopping ComfyUI run…");
    try {
      await api.cancelCreateRun();
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function importFolder() {
    if (!isTauri()) {
      setNotice("Import runs in the Windows app.");
      return;
    }
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked !== "string") return;
    try {
      const imported = await api.importWorkflowFolder(picked);
      setWorkflows(await api.listWorkflows());
      setNotice(`Imported ${imported.length} workflow${imported.length === 1 ? "" : "s"}.`);
      if (imported[0]) {
        setKind((imported[0].kind as CreateKind) || "image");
        choose(imported[0]);
      }
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function importComfyFolder() {
    const settings = await api.getSettings();
    const folder = `${settings.comfyPath.replace(/[\\/]+$/, "")}\\user\\default\\workflows`;
    try {
      const imported = await api.importWorkflowFolder(folder);
      setWorkflows(await api.listWorkflows());
      setNotice(`Imported ${imported.length} workflow${imported.length === 1 ? "" : "s"} from ComfyUI.`);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : `No workflows in ${folder}.`);
    }
  }

  async function shift(id: string, direction: number) {
    await api.moveWorkflow(id, direction);
    setWorkflows(await api.listWorkflows());
  }

  async function remove(id: string) {
    await api.deleteWorkflow(id);
    if (selectedId === id) setSelectedId(null);
    setWorkflows(await api.listWorkflows());
  }

  async function install() {
    setConfirmInstall(false);
    try {
      setNotice(await api.installNodePack(gitUrl));
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : String(reason));
    }
  }

  const source = sourceMedia(selected, values, inputDir, comfyOrigin);
  const viewport = outputs[shown] ?? outputs[0] ?? null;
  const live = busy && livePreview && outputs.length === 0;

  return (
    <main className="page create-page">
      <div className="create-top">
        <div className="create-top-copy">
          <div className="create-heading">
            <h1>Create</h1>
            <p className={status?.connected ? "status-ok" : "muted"}>{status?.detail ?? "Checking ComfyUI…"}</p>
          </div>
          <div className="choice-row">
            {HEADERS.map((item) => (
              <button key={item.id} type="button" className={kind === item.id ? "choice on" : "choice"} onClick={() => setKind(item.id)}>
                {item.label}
              </button>
            ))}
          </div>
          <div className="choice-row">
            {subModeOptions.map((item) => (
              <button key={item.id} type="button" className={subMode === item.id ? "choice on" : "choice"} onClick={() => setSubMode(item.id)}>
                {item.label}
              </button>
            ))}
          </div>
        </div>
        <SourcePreview
          source={source}
          compare={compare}
          onCompare={() => source?.path && setCompare((value) => !value)}
        />
      </div>
      <section className="viewport" aria-label="Latest output">
        <div className={compare && source?.path && viewport ? "viewport-compare" : "viewport-stage"}>
          {compare && source?.path ? (
            <figure>
              <SafeMedia path={source.path} fallbackPath={source.localPath} kind={source.kind} busy={false} alt={source.name} compact />
              <figcaption>Source · {source.name}</figcaption>
            </figure>
          ) : null}
          {viewport ? (
            <SafeMedia
              path={viewport.path}
              kind={(viewport.kind === "video" || viewport.kind === "audio" || viewport.kind === "3d" ? viewport.kind : "image")}
              busy={busy}
              alt={viewport.filename}
              mesh={viewport.kind === "3d"}
              filename={viewport.filename}
            />
          ) : live ? (
            <div>
              <p className="hint">Preview (in progress)</p>
              <SafeMedia
                path={livePreview}
                kind={livePreview.includes(".mp4") || livePreview.includes(".webm") ? "video" : livePreview.includes(".mp3") || livePreview.includes(".wav") || livePreview.includes(".flac") ? "audio" : "image"}
                busy
                alt="Preview"
                filename={livePreview}
              />
            </div>
          ) : busy ? (
            <div className="media-placeholder">{progress}</div>
          ) : (
            <p className="muted">The latest image, video, audio, or 3D file for this workflow shows up here.</p>
          )}
        </div>
        {viewport ? (
          <div className="output-row">
            <span>{viewport.filename}</span>
            <button type="button" className="secondary row-btn" onClick={() => void api.revealInFolder(viewport.path)}>
              Reveal in folder
            </button>
            {source?.path ? (
              <button type="button" className="secondary row-btn" onClick={() => setCompare((value) => !value)}>
                {compare ? "Single view" : "Compare"}
              </button>
            ) : null}
          </div>
        ) : live ? (
          <p className="hint">Preview (in progress)</p>
        ) : (
          <p className="hint">{busy ? progress : "No output yet"}</p>
        )}
        {outputs.length > 1 ? (
          <div className="choice-row">
            {outputs.map((item, index) => (
              <button key={`${item.path}-${index}`} type="button" className={index === shown ? "choice on" : "choice"} onClick={() => setShown(index)}>
                {item.filename}
              </button>
            ))}
          </div>
        ) : null}
      </section>
      <div className="create-layout">
        <section className="card">
          <h2>Workflows</h2>
          <div className="button-row import-row">
            <button type="button" className="secondary" onClick={() => void importFile()}>
              Import workflow
            </button>
            <button type="button" className="secondary" onClick={() => void importFolder()}>
              Import folder
            </button>
            <button type="button" className="secondary" onClick={() => void importComfyFolder()}>
              Import ComfyUI workflows
            </button>
          </div>
          {visible.length === 0 ? <p className="muted">No {header.label.toLowerCase()} workflows yet.</p> : null}
          <div className="workflow-list">
            {visible.map((workflow, index) => (
              <ItemRow
                key={workflow.id}
                name={workflow.name}
                selected={workflow.id === selectedId}
                onOpen={() => choose(workflow)}
                actions={
                  <>
                    <button type="button" className="secondary row-btn arrow" disabled={index === 0} onClick={() => void shift(workflow.id, -1)} aria-label="Move up">
                      <ArrowIcon up />
                    </button>
                    <button type="button" className="secondary row-btn arrow" disabled={index === visible.length - 1} onClick={() => void shift(workflow.id, 1)} aria-label="Move down">
                      <ArrowIcon />
                    </button>
                    <button type="button" className="secondary row-btn" onClick={() => void remove(workflow.id)}>Remove</button>
                  </>
                }
              />
            ))}
          </div>
        </section>
        <section className="card">
          {selected ? (
            <>
              <h2>{selected.name}</h2>
              <div className="button-row">
                <button type="button" className="primary" disabled={busy} onClick={() => void create(false)}>
                  {busy ? "Working…" : "Create"}
                </button>
                {busy ? (
                  <button type="button" className="secondary" onClick={() => void stopRun()}>
                    Stop
                  </button>
                ) : null}
              </div>
              <p className="hint">{progress}</p>
              <label className="field">
                Sub-mode slot
                <PillSelect
                  label="Sub-mode slot"
                  value={inferSubMode(selected)}
                  options={SUB_MODES[(selected.kind as CreateKind) in SUB_MODES ? (selected.kind as CreateKind) : "image"].filter((item) => item.id !== "all")}
                  onChange={(value) => void saveSubMode(value)}
                />
              </label>
              {projects.length > 0 ? (
                <label className="field">
                  Output project
                  <PillSelect
                    label="Output project"
                    value={projectId}
                    options={[
                      { id: "", label: "Default Create folder" },
                      ...projects.map((p) => ({
                        id: p.id,
                        label: p.comfySubfolder ? `${p.name} (outputs/create/${p.comfySubfolder})` : p.name,
                      })),
                    ]}
                    onChange={setProjectId}
                  />
                </label>
              ) : null}
              <label className="field">
                Tags
                <input value={tags} onChange={(event) => setTags(event.target.value)} onBlur={() => void saveTags()} />
              </label>
              {selected.missingFiles && selected.missingFiles.length > 0 ? (
                <div className="banner">
                  These model files are not in the list ComfyUI reported: {selected.missingFiles.join(", ")}.
                </div>
              ) : null}
              {selected.missingNodes.length > 0 ? (
                <div className="banner">
                  ComfyUI is missing {selected.missingNodes.join(", ")}. Paste a git URL for that pack if you want it installed into custom_nodes.
                  <label className="field">
                    Node pack URL
                    <input value={gitUrl} placeholder="https://github.com/…" onChange={(event) => setGitUrl(event.target.value)} />
                  </label>
                  <button type="button" className="secondary" onClick={() => setConfirmInstall(true)} disabled={!gitUrl.trim()}>
                    Install pack
                  </button>
                </div>
              ) : null}
              {selected.inputs.filter((input) => !input.advanced).map((input) => (
                <InputField
                  key={fieldKey(input)}
                  input={input}
                  value={values[fieldKey(input)] ?? ""}
                  onChange={(value) => setValues((current) => ({ ...current, [fieldKey(input)]: value }))}
                />
              ))}
              {selected.inputs.some((input) => input.advanced) ? (
                <details>
                  <summary>Advanced</summary>
                  <p className="hint">Model files, and internal fields such as Expression or Viewport State. They are not the main prompt.</p>
                  {selected.inputs.filter((input) => input.advanced).map((input) => (
                    <InputField
                      key={fieldKey(input)}
                      input={input}
                      value={values[fieldKey(input)] ?? ""}
                      onChange={(value) => setValues((current) => ({ ...current, [fieldKey(input)]: value }))}
                    />
                  ))}
                </details>
              ) : null}
              {confirmBatch ? (
                <div className="approval-card">
                  <strong>Batch size is above 1</strong>
                  <p>On a 12 GB card that often runs out of VRAM. Run this workflow anyway?</p>
                  <div className="choice-row">
                    <button type="button" className="primary" onClick={() => void create(true)}>Approve</button>
                    <button type="button" className="secondary" onClick={() => setConfirmBatch(false)}>Deny</button>
                  </div>
                </div>
              ) : null}
              {confirmInstall ? (
                <div className="approval-card">
                  <strong>Install node pack</strong>
                  <p>This clones {gitUrl} into the ComfyUI custom_nodes folder. It does not update ComfyUI itself. Restart Desktop after it finishes.</p>
                  <div className="choice-row">
                    <button type="button" className="primary" onClick={() => void install()}>Approve</button>
                    <button type="button" className="secondary" onClick={() => setConfirmInstall(false)}>Deny</button>
                  </div>
                </div>
              ) : null}
            </>
          ) : (
            <p className="muted">Import a ComfyUI workflow JSON. A graph that saves a mesh or .glb is filed under 3D.</p>
          )}
          {notice ? (
            <div className="banner">
              <p>{notice}</p>
              <button
                type="button"
                className="secondary"
                onClick={() => {
                  void api.createDebugLog().then((path) => api.revealInFolder(path));
                }}
              >
                Open debug log
              </button>
            </div>
          ) : null}
        </section>
        <LibraryPanel
          kind={libraryKind}
          items={library}
          onKind={setLibraryKind}
          onOpen={(item) => {
            setOutputs([{ filename: item.filename, kind: item.kind, path: item.path }]);
            setShown(0);
            setLivePreview("");
          }}
          onDeleted={() => {
            void api.listLibrary(libraryKind).then(setLibrary);
          }}
        />
      </div>
    </main>
  );
}

function InputField({ input, value, onChange }: { input: WorkflowInput; value: string; onChange: (value: string) => void }) {
  if (input.kind === "image" || input.kind === "video" || input.kind === "audio") {
    return (
      <label className="field">
        {input.label}
        <div className="button-row">
          <input value={value} onChange={(event) => onChange(event.target.value)} placeholder="Choose a file" />
          <button
            type="button"
            className="secondary"
            onClick={() => {
              void (async () => {
                if (!isTauri()) return;
                const { open } = await import("@tauri-apps/plugin-dialog");
                const picked = await open({ multiple: false });
                if (typeof picked === "string") onChange(picked);
              })();
            }}
          >
            Browse
          </button>
        </div>
      </label>
    );
  }
  if (input.kind === "text") {
    return (
      <label className="field">
        {input.label}
        <textarea rows={input.name.toLowerCase().includes("prompt") || input.name.toLowerCase().includes("lyric") ? 6 : 3} value={value} onChange={(event) => onChange(event.target.value)} />
      </label>
    );
  }
  if (input.kind === "boolean") {
    return (
      <label className="check">
        <input type="checkbox" checked={value === "true"} onChange={(event) => onChange(event.target.checked ? "true" : "false")} />
        {input.label}
      </label>
    );
  }
  if ((input.kind === "sampler" || input.kind === "model") && input.options.length > 0) {
    return (
      <label className="field">
        {input.label}
        <PillSelect
          label={input.label}
          value={value}
          options={input.options.map((option) => ({ id: option, label: option }))}
          onChange={onChange}
        />
      </label>
    );
  }
  return (
    <label className="field">
      {input.label}
      <div className="button-row">
        <input
          type={input.kind === "number" || input.kind === "seed" ? "number" : "text"}
          min={input.min ?? undefined}
          max={input.max ?? undefined}
          value={value}
          onChange={(event) => onChange(event.target.value)}
        />
        {input.kind === "seed" ? (
          <button type="button" className="secondary" onClick={() => onChange(String(Math.floor(Math.random() * 1_000_000_000)))}>
            Random
          </button>
        ) : null}
      </div>
    </label>
  );
}

function sourceMedia(
  workflow: StoredWorkflow | null,
  form: Record<string, string>,
  inputDir: string,
  comfyOrigin: string,
): { path: string; kind: SourceKind; name: string; localPath: string } | null {
  if (!workflow) return null;
  const media = workflow.inputs.filter((input) => isSourceField(input, form[fieldKey(input)] || stringify(input.defaultValue)));
  if (media.length === 0) return null;
  const filled = media.find((input) => form[fieldKey(input)]?.trim()) ?? media[0];
  const raw = (form[fieldKey(filled)] ?? "").trim();
  const hint = isSourceField(filled, raw || stringify(filled.defaultValue)) || "image";
  const resolved = resolveSource(raw, comfyOrigin, hint);
  if (resolved.mode === "empty") {
    return { path: "", kind: hint, name: filled.label, localPath: "" };
  }
  const localPath = resolved.mode === "file" ? resolved.path : joinInput(inputDir, raw);
  const path = resolved.mode === "url" ? resolved.url : resolved.path;
  return {
    path,
    kind: resolved.kind,
    name: raw ? fileName(raw) : filled.label,
    localPath,
  };
}

function joinInput(inputDir: string, raw: string): string {
  if (!raw || !inputDir) return "";
  if (/^[a-zA-Z]:[\\/]/.test(raw) || raw.startsWith("/") || raw.startsWith("\\\\") || raw.startsWith("http")) return "";
  return `${inputDir}\\${raw.replace(/^.*[\\/]/, "")}`;
}

function fileName(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

function SourcePreview({
  source,
  compare,
  onCompare,
}: {
  source: { path: string; kind: SourceKind; name: string; localPath: string } | null;
  compare: boolean;
  onCompare: () => void;
}) {
  const ready = Boolean(source?.path);
  return (
    <button
      type="button"
      className={ready ? "source-preview" : "source-preview empty"}
      onClick={onCompare}
      disabled={!ready}
      aria-pressed={compare}
      title={ready ? "Show this source beside the output" : undefined}
    >
      <span>Source</span>
      {ready && source ? (
        <SafeMedia path={source.path} fallbackPath={source.localPath} kind={source.kind} busy={false} alt={source.name} compact />
      ) : (
        <em>{source ? "Choose a file" : "No source file"}</em>
      )}
    </button>
  );
}

function ArrowIcon({ up = false }: { up?: boolean }) {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true">
      <path d={up ? "M7 3.2 11.2 9.2H2.8Z" : "M7 10.8 2.8 4.8h8.4Z"} fill="currentColor" />
    </svg>
  );
}

function ItemRow({
  name,
  selected,
  onOpen,
  actions,
}: {
  name: string;
  selected?: boolean;
  onOpen: () => void;
  actions: ReactNode;
}) {
  return (
    <div className="item-row">
      <button type="button" className={selected ? "item-name on" : "item-name"} onClick={onOpen}>
        {name}
      </button>
      <div className="item-actions">{actions}</div>
    </div>
  );
}

function useMediaUrl(path: string, fallbackPath = "") {
  const [url, setUrl] = useState("");
  const [error, setError] = useState("");
  useEffect(() => {
    let cancel = false;
    let objectUrl = "";
    setError("");
    setUrl("");
    if (!path) return;
    if (path.startsWith("data:") || path.startsWith("blob:")) {
      setUrl(path);
      return;
    }
    if (!isTauri()) {
      if (path.startsWith("http")) setUrl(path);
      else setError(`Could not preview ${path}. Preview runs in the Windows app.`);
      return;
    }
    if (isLocalPath(path)) {
      setUrl(convertFileSrc(path));
      return;
    }
    const source = path;
    void api
      .previewMedia(source)
      .catch(async (reason: unknown) => {
        if (fallbackPath && fallbackPath !== source) {
          if (isLocalPath(fallbackPath)) {
            return { directUrl: convertFileSrc(fallbackPath) } as const;
          }
          return api.previewMedia(fallbackPath);
        }
        throw reason;
      })
      .then((file) => {
        if (cancel || !file) return;
        if ("directUrl" in file) {
          setUrl(file.directUrl);
          return;
        }
        const bytes = Uint8Array.from(atob(file.base64), (char) => char.charCodeAt(0));
        objectUrl = URL.createObjectURL(new Blob([bytes], { type: file.mime }));
        setUrl(objectUrl);
      })
      .catch((reason: unknown) => {
        if (cancel) return;
        const message = reason instanceof Error ? reason.message : String(reason);
        setError(message || `Could not preview ${source}.`);
      });
    return () => {
      cancel = true;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [path, fallbackPath]);
  return { url, error };
}

function SafeMedia({
  path,
  fallbackPath = "",
  kind,
  busy,
  alt,
  mesh,
  filename,
  compact = false,
}: {
  path: string;
  fallbackPath?: string;
  kind: "image" | "video" | "audio" | "3d";
  busy: boolean;
  alt: string;
  mesh?: boolean;
  filename?: string;
  compact?: boolean;
}) {
  const media = useMediaUrl(path, fallbackPath);
  const lower = (filename || path).toLowerCase();
  if (media.error) return <div className="media-placeholder">{media.error}</div>;
  if (!media.url) return <div className="media-placeholder">{busy ? "Working…" : path ? "Loading preview…" : "No source file"}</div>;
  if (lower.endsWith(".glb") || lower.endsWith(".gltf")) return <MeshView url={media.url} />;
  if (lower.endsWith(".spz") || lower.endsWith(".ply") || lower.endsWith(".splat")) {
    return <SplatView url={media.url} filename={filename || path} />;
  }
  if (mesh && (lower.endsWith(".obj") || lower.endsWith(".fbx"))) {
    return <p className="hint">This mesh is saved. Use Reveal in folder, or open the rendered video if this workflow made one.</p>;
  }
  if (
    kind === "audio" ||
    lower.endsWith(".mp3") ||
    lower.endsWith(".wav") ||
    lower.endsWith(".flac") ||
    lower.endsWith(".ogg") ||
    lower.endsWith(".m4a")
  ) {
    return (
      <div className="audio-stage">
        {!compact ? <p className="hint">{filename || alt}</p> : null}
        <audio controls src={media.url} style={{ width: "100%", maxWidth: 540 }} />
      </div>
    );
  }
  if (kind === "video" && compact) {
    return <video src={media.url} muted loop autoPlay playsInline />;
  }
  if (kind === "video" || lower.endsWith(".mp4") || lower.endsWith(".webm") || lower.endsWith(".mov")) {
    return <video src={media.url} controls />;
  }
  return <img src={media.url} alt={alt} />;
}

function LibraryPanel({
  kind,
  items,
  onKind,
  onOpen,
  onDeleted,
}: {
  kind: "image" | "video" | "audio" | "3d";
  items: LibraryItem[];
  onKind: (kind: "image" | "video" | "audio" | "3d") => void;
  onOpen: (item: LibraryItem) => void;
  onDeleted: () => void;
}) {
  async function remove(item: LibraryItem) {
    const removed = await deleteAfterYes(
      askConfirm(`Delete ${item.filename}? This removes the file from disk.`, "Delete output"),
      () => api.deleteLibraryFile(item.path),
    );
    if (removed) onDeleted();
  }
  return (
    <section className="card library">
      <h2>Library</h2>
      <PillSelect
        label="Show"
        value={kind}
        options={[
          { id: "image", label: "Image" },
          { id: "video", label: "Video" },
          { id: "audio", label: "Audio" },
          { id: "3d", label: "3D" },
        ]}
        onChange={(id) => onKind(id as "image" | "video" | "audio" | "3d")}
      />
      {items.length === 0 ? <p className="muted">Nothing in this library yet.</p> : null}
      <div className="library-list">
        {items.map((item) => (
          <article key={item.path}>
            <ItemRow
              name={item.filename}
              onOpen={() => onOpen(item)}
              actions={
                <>
                  <button type="button" className="secondary row-btn" onClick={() => void api.revealInFolder(item.path)}>
                    Reveal
                  </button>
                  <button type="button" className="secondary row-btn" onClick={() => void remove(item)}>
                    Delete
                  </button>
                </>
              }
            />
          </article>
        ))}
      </div>
    </section>
  );
}

function fieldKey(input: WorkflowInput) {
  return `${input.nodeId}:${input.name}`;
}

function stringify(value: unknown) {
  if (value == null) return "";
  return typeof value === "string" ? value : String(value);
}

function typedValue(input: WorkflowInput, raw: string) {
  if (input.kind === "boolean") return raw === "true";
  if (input.kind === "number" || input.kind === "seed") {
    const number = Number(raw);
    return Number.isFinite(number) ? number : 0;
  }
  return raw;
}
