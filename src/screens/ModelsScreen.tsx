import { useEffect, useMemo, useState, type ReactNode } from "react";
import { api, isTauri, onModelDownloadProgress, onSettingsChanged } from "../api";
import { EditPencilIcon, StarIcon } from "../components/Icons";
import { ModelFilterBar } from "../components/ModelFilterBar";
import { ModelInfoBubble, ModelRenameForm } from "../components/ModelInfoBubble";
import { MoveModelsDialog } from "../components/MoveModelsDialog";
import { PillSelect } from "../components/PillSelect";
import { formatTokens } from "../lib/chatText";
import {
  matchesModelFilter,
  maxContextOf,
  modelDisplayName,
  modelSpeedKey,
  sortCatalogModels,
  speedMapFromBenchmarks,
  type ModelRoleFilter,
  type ModelSortMode,
  type SpeedStats,
} from "../lib/modelCatalog";
import { previewHash } from "../lib/studioPreview";
import type {
  AppSettings,
  BenchBoard,
  BenchResult,
  CatalogModel,
  HfCacheView,
  HfFile,
  HfRepo,
  ModelDownloadProgress,
  WeightFile,
} from "../types";

const CATEGORIES = ["Agent/tools", "Sees images", "Coding", "Reasoning", "Small and fast"];
const BUCKETS = [
  { id: "any", label: "Any size" },
  { id: "under4", label: "Under 4 GB" },
  { id: "4to8", label: "4–8 GB" },
  { id: "8to12", label: "8–12 GB" },
  { id: "over12", label: "Over 12 GB" },
];

function formatBytes(size: number): string {
  if (!size) return "size unknown";
  const gb = size / 1024 ** 3;
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  return `${Math.max(1, Math.round(size / 1024 ** 2))} MB`;
}

function fitLabel(size: number): string {
  if (!size) return "";
  if (size <= 8 * 1024 ** 3) return "Runs on your PC";
  if (size <= 10 * 1024 ** 3) return "Tight fit";
  return "Too big for 12 GB";
}

function quantOf(name: string): string {
  const match = name.toUpperCase().match(/Q\d_K_[MS]|Q\d_0|Q8_0|IQ\d_[A-Z0-9]+|BF16|F16/);
  return match?.[0] ?? "";
}

function bucketOf(size: number): string {
  if (!size) return "any";
  const gb = size / 1024 ** 3;
  if (gb < 4) return "under4";
  if (gb < 8) return "4to8";
  if (gb <= 12) return "8to12";
  return "over12";
}

export function ModelsScreen() {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [models, setModels] = useState<CatalogModel[]>([]);
  const [weights, setWeights] = useState<WeightFile[]>([]);
  const [query, setQuery] = useState("qwen");
  const [repos, setRepos] = useState<HfRepo[]>([]);
  const [selected, setSelected] = useState<HfRepo | null>(null);
  const [file, setFile] = useState("");
  const [alsoVision, setAlsoVision] = useState(false);
  const [categories, setCategories] = useState<string[]>([]);
  const [bucket, setBucket] = useState("any");
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [pendingDelete, setPendingDelete] = useState<CatalogModel | null>(null);
  const [cache, setCache] = useState<HfCacheView | null>(null);
  const [board, setBoard] = useState<BenchBoard>({ winners: [], summaries: [] });
  const [benchResults, setBenchResults] = useState<BenchResult[]>([]);
  const [installedQuery, setInstalledQuery] = useState("");
  const [installedRole, setInstalledRole] = useState<ModelRoleFilter>("all");
  const [installedSort, setInstalledSort] = useState<ModelSortMode>("recommended");
  const [hubLimit, setHubLimit] = useState(50);
  const [moveOpen, setMoveOpen] = useState(previewHash() === "move-preview");
  const [downloadState, setDownloadState] = useState<ModelDownloadProgress | null>(null);

  useEffect(() => {
    let stop = () => {};
    void onModelDownloadProgress((progress) => {
      setDownloadState(progress);
    }).then((unlisten) => {
      stop = unlisten;
    });
    return () => stop();
  }, []);

  async function reload() {
    try {
      const [nextSettings, nextModels, nextWeights, nextBoard, nextBench] = await Promise.all([
        api.getSettings(),
        api.listModels(),
        api.listWeightFiles(),
        api.benchmarkBoard(),
        api.listBenchmarkResults(),
      ]);
      setSettings(nextSettings);
      setModels(nextModels);
      setWeights(nextWeights);
      setBoard(nextBoard);
      setBenchResults(nextBench);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Could not read the models folder.");
    } finally {
      setLoaded(true);
    }
  }

  useEffect(() => {
    void reload();
    let stop = () => {};
    void onSettingsChanged(() => {
      void api.listModels().then(setModels).catch(() => undefined);
    }).then((unlisten) => {
      stop = unlisten;
    });
    return () => stop();
  }, []);

  const winnerSet = useMemo(
    () => new Set(board.winners.map((winner) => modelSpeedKey(winner.provider, winner.modelId))),
    [board.winners],
  );
  const speedMap = useMemo(() => speedMapFromBenchmarks(benchResults), [benchResults]);

  const local = useMemo(() => {
    const raw = models.filter(
      (model) =>
        model.provider === "local" &&
        model.installed &&
        !model.tags?.includes("Paired projector") &&
        matchesModelFilter(model, installedRole, installedQuery),
    );
    return sortCatalogModels(raw, installedSort, winnerSet, speedMap);
  }, [models, installedRole, installedQuery, installedSort, winnerSet, speedMap]);

  const ollama = useMemo(() => {
    const raw = models.filter(
      (model) => model.provider === "ollama" && matchesModelFilter(model, installedRole, installedQuery),
    );
    return sortCatalogModels(raw, installedSort, winnerSet, speedMap);
  }, [models, installedRole, installedQuery, installedSort, winnerSet, speedMap]);

  async function togglePin(model: CatalogModel) {
    const nextPinned = !model.pinned;
    setModels((list) =>
      list.map((item) => (item.id === model.id && item.provider === model.provider ? { ...item, pinned: nextPinned } : item)),
    );
    try {
      await api.toggleModelPin(model.id, nextPinned);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Could not update pin.");
    }
  }

  async function renameModel(model: CatalogModel, nextName: string) {
    try {
      const saved = await api.setModelDisplayName(model.id, nextName);
      setModels((list) =>
        list.map((item) =>
          item.id === model.id && item.provider === model.provider
            ? { ...item, displayName: saved }
            : item,
        ),
      );
      setNotice(saved ? `Renamed to "${saved}" (official file stays ${model.name}).` : `Restored official name ${model.name}.`);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Could not save model display name.");
    }
  }
  const weightGroups = useMemo(() => summarizeWeights(weights), [weights]);

  const visible = useMemo(() => {
    return repos.filter((repo) => {
      if (categories.length > 0 && !categories.every((item) => repo.categories.includes(item))) return false;
      const chosen = repo.files.find((item) => item.name === repo.defaultFile) ?? repo.files.find((item) => !item.vision);
      if (bucket !== "any" && chosen && bucketOf(chosen.sizeBytes) !== bucket && chosen.sizeBytes) return false;
      return true;
    });
  }, [repos, categories, bucket]);

  async function search() {
    setBusy(true);
    setNotice("");
    try {
      const found = await api.searchHub(query, categories, 50);
      setRepos(found);
      setHubLimit(50);
      setSelected(null);
      setNotice(found.length === 0 ? "No GGUF models matched that search." : `${found.length} models, sorted by downloads.`);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Hugging Face search failed. Earlier results are still listed.");
    } finally {
      setBusy(false);
    }
  }

  async function openRepo(repo: HfRepo) {
    setSelected(repo);
    setFile(repo.defaultFile);
    setAlsoVision(false);
    if (repo.files.length === 0) {
      try {
        const full = await api.hubModel(repo.id);
        setSelected(full);
        setFile(full.defaultFile);
      } catch (reason) {
        setNotice(reason instanceof Error ? reason.message : "Could not load that model's files.");
      }
    }
  }

  async function download() {
    if (!selected || !file) return;
    setBusy(true);
    setNotice("");
    try {
      const saved = await api.downloadModel(selected.id, file);
      const vision = selected.files.find((item) => item.vision);
      if (alsoVision && vision) {
        await api.downloadModel(selected.id, vision.name);
      }
      await reload();
      setNotice(`Saved to the app models folder. It is now in the chat picker. ${saved}`);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "The download stopped.");
    } finally {
      setBusy(false);
    }
  }

  async function removeOllama(model: CatalogModel) {
    setPendingDelete(null);
    try {
      await api.deleteOllamaModel(model.name);
      await reload();
      const freed = formatBytes(model.sizeBytes ?? 0);
      setNotice(model.sizeBytes ? `Freed ${freed}.` : `Removed ${model.name}.`);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Ollama could not delete that model.");
    }
  }

  async function removeLocal(model: CatalogModel) {
    setPendingDelete(null);
    try {
      const freed = await api.deleteLocalModel(model.id);
      await reload();
      setNotice(freed ? `Freed ${formatBytes(freed)}.` : `Removed ${model.name}.`);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Could not delete that file.");
    }
  }

  async function changeComfyRoot() {
    if (!settings) return;
    if (!isTauri()) {
      setNotice(settings.comfyModelsDir || "Choose the ComfyUI models folder from the installed app.");
      return;
    }
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked !== "string") return;
    const next = await api.saveSettings({ ...settings, comfyModelsDir: picked });
    setSettings(next);
    setWeights(await api.listWeightFiles());
  }

  async function openPath(path: string) {
    if (!isTauri()) {
      setNotice(path);
      return;
    }
    const { openPath: openFolder } = await import("@tauri-apps/plugin-opener");
    await openFolder(path);
  }

  async function showCache() {
    try {
      setCache(await api.listHfCache());
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Could not read the Hugging Face cache.");
    }
  }

  const chosenFile: HfFile | undefined = selected?.files.find((item) => item.name === file);
  const visionFile = selected?.files.find((item) => item.vision);

  async function loadMore() {
    const next = hubLimit + 50;
    setBusy(true);
    try {
      const found = await api.searchHub(query, categories, next);
      setRepos(found);
      setHubLimit(next);
      setNotice(`${found.length} models, sorted by downloads.`);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Hugging Face search failed. Earlier results are still listed.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <main className="page models-page">
      <h1>Models</h1>
      <div className="models-split">
      <section className="card">
        <h2>Hugging Face / local GGUF</h2>
        <p className="hint">
          Downloads save in the app models folder
          {settings ? ` (${settings.modelsDir})` : ""}.
        </p>
        {settings ? (
          <div className="choice-row">
            <button type="button" className="secondary" onClick={() => void openPath(settings.modelsDir)}>
              Open folder
            </button>
            <button type="button" className="secondary" onClick={() => setMoveOpen(true)}>
              Move models from LU
            </button>
          </div>
        ) : null}
        {moveOpen ? <MoveModelsDialog onClose={() => setMoveOpen(false)} /> : null}
        <ModelFilterBar
          query={installedQuery}
          onQuery={setInstalledQuery}
          role={installedRole}
          onRole={setInstalledRole}
          sort={installedSort}
          onSort={setInstalledSort}
          includeNonChat
        />
        {!loaded ? (
          <p className="muted">Checking the models folder…</p>
        ) : local.length === 0 ? (
          <p className="muted">No local GGUF models match that filter.</p>
        ) : (
          <ul className="model-list">
            {local.map((model) => (
              <CatalogRow
                key={model.id}
                model={model}
                recommended={winnerSet.has(modelSpeedKey(model.provider, model.id))}
                speed={speedMap.get(modelSpeedKey(model.provider, model.id))}
                onTogglePin={() => void togglePin(model)}
                onRename={(next) => renameModel(model, next)}
                onDelete={() => setPendingDelete(model)}
              >
                {model.tags?.includes("Incomplete file") ? (
                  <button
                    type="button"
                    className="secondary"
                    onClick={() => setQuery(model.name.replace(/\.gguf$/i, ""))}
                  >
                    Re-download
                  </button>
                ) : null}
                {pendingDelete?.id === model.id && pendingDelete.provider === model.provider ? (
                  <DeleteConfirm
                    model={pendingDelete}
                    onCancel={() => setPendingDelete(null)}
                    onDelete={() => void removeLocal(pendingDelete)}
                  />
                ) : null}
              </CatalogRow>
            ))}
          </ul>
        )}
        <button type="button" className="secondary" onClick={() => void showCache()}>
          {cache ? "Refresh Hugging Face cache" : "Show Hugging Face cache"}
        </button>
        {cache ? (
          <p className="hint">
            Read only. {cache.path} holds {formatBytes(cache.bytes)} from other tools. This app does not delete that cache.
            {cache.repos.slice(0, 8).map((repo) => ` ${repo.name} ${formatBytes(repo.bytes)}.`)}
          </p>
        ) : null}
        <h3>Ollama</h3>
        {ollama.length === 0 ? (
          <p className="muted">No local Ollama models match that filter.</p>
        ) : (
          <ul className="model-list">
            {ollama.map((model) => (
              <CatalogRow
                key={model.id}
                model={model}
                recommended={winnerSet.has(modelSpeedKey(model.provider, model.id))}
                speed={speedMap.get(modelSpeedKey(model.provider, model.id))}
                onTogglePin={() => void togglePin(model)}
                onRename={(next) => renameModel(model, next)}
                onDelete={() => setPendingDelete(model)}
              >
                {pendingDelete?.id === model.id && pendingDelete.provider === model.provider ? (
                  <DeleteConfirm
                    model={pendingDelete}
                    onCancel={() => setPendingDelete(null)}
                    onDelete={() => void removeOllama(pendingDelete)}
                  />
                ) : null}
              </CatalogRow>
            ))}
          </ul>
        )}
        <h3>ComfyUI models</h3>
        <p className="hint">{settings?.comfyModelsDir || "Looking for ComfyUI-Shared\\models"}</p>
        <div className="choice-row">
          <button type="button" className="secondary" onClick={() => void changeComfyRoot()}>
            Change
          </button>
          {settings?.comfyModelsDir ? (
            <button type="button" className="secondary" onClick={() => void openPath(settings.comfyModelsDir)}>
              Open folder
            </button>
          ) : null}
        </div>
        {weightGroups.length === 0 ? (
          <p className="muted">No model files in that folder.</p>
        ) : (
          weightGroups.map((category) => (
            <details key={category.kind}>
              <summary>
                {category.kind} · {category.count} {category.count === 1 ? "file" : "files"} · {formatBytes(category.bytes)}
              </summary>
              <ul className="model-list">
                {category.files.map((file) => (
                  <li key={file.path}>
                    <strong className="model-name">{file.name}</strong>
                    <div className="model-meta">
                      <span className="tag-bubble">{category.kind}</span>
                      <span className="tag-bubble">{formatBytes(file.sizeBytes)}</span>
                    </div>
                  </li>
                ))}
              </ul>
            </details>
          ))
        )}
      </section>

      <section className="card">
        <h2>Get new</h2>
        <p className="hint">
          Search Hugging Face for GGUF files. A download goes into the app models folder
          {settings ? ` (${settings.modelsDir})` : ""}, not into ComfyUI. IQ2 is listed, but the picker starts at Q4_K_M or the next higher quant.
        </p>
        {downloadState ? (
          <div className="download-box download-progress-card">
            <div className="download-head">
              <strong>{downloadState.file}</strong>
              <span className="hint">{downloadState.repo}</span>
            </div>
            <div className="progress-track" role="progressbar" aria-valuenow={Math.round(downloadState.percent)} aria-valuemin={0} aria-valuemax={100}>
              <div className="progress-fill" style={{ width: `${Math.min(100, Math.max(0, downloadState.percent))}%` }} />
            </div>
            <div className="download-meta">
              <span>
                {formatMb(downloadState.downloadedBytes)}
                {downloadState.totalBytes > 0 ? ` / ${formatMb(downloadState.totalBytes)}` : ""}
                {downloadState.status === "downloading" && downloadState.bytesPerSec > 0
                  ? ` · ${(downloadState.bytesPerSec / (1024 * 1024)).toFixed(1)} MB/s`
                  : ""}
                {downloadState.totalBytes > 0 ? ` · ${Math.round(downloadState.percent)}%` : ""}
              </span>
              {downloadState.status === "downloading" ? (
                <button type="button" className="secondary row-btn" onClick={() => void api.cancelModelDownload()}>
                  Cancel
                </button>
              ) : (
                <button type="button" className="secondary row-btn" onClick={() => setDownloadState(null)}>
                  Dismiss
                </button>
              )}
            </div>
            {downloadState.message ? <p className="hint">{downloadState.message}</p> : null}
          </div>
        ) : null}
        {selected ? (
          <div className="download-box">
            <div className="download-head">
              <h3>{selected.id}</h3>
              <button type="button" className="secondary row-btn" onClick={() => setSelected(null)}>
                Close
              </button>
            </div>
            <PillSelect
              label="Quant"
              value={file}
              options={selected.files.filter((item) => !item.vision).map((item) => ({
                id: item.name,
                label: `${quantOf(item.name) || item.quant} · ${item.name} · ${formatBytes(item.sizeBytes)}`,
              }))}
              onChange={setFile}
            />
            {chosenFile ? <p className={fitLabel(chosenFile.sizeBytes) === "Too big for 12 GB" ? "hint" : "status-ok"}>{fitLabel(chosenFile.sizeBytes) || "Size unknown"} for 12 GB.</p> : null}
            {visionFile ? (
              <label className="check">
                <input type="checkbox" checked={alsoVision} onChange={(event) => setAlsoVision(event.target.checked)} />
                Also download the vision projector ({visionFile.name})
              </label>
            ) : null}
            <button type="button" className="primary" disabled={busy || !file} onClick={() => void download()}>
              Download into the app models folder
            </button>
          </div>
        ) : null}
        <div className="hub-search">
          <input aria-label="Search Hugging Face" value={query} onChange={(event) => setQuery(event.target.value)} />
          <button type="button" className="primary" disabled={busy} onClick={() => void search()}>
            Search
          </button>
        </div>
        <div className="chip-row hub-filters">
          {CATEGORIES.map((item) => (
            <button
              key={item}
              type="button"
              className={categories.includes(item) ? "chip on" : "chip"}
              onClick={() =>
                setCategories((current) => (current.includes(item) ? current.filter((name) => name !== item) : [...current, item]))
              }
            >
              {item}
            </button>
          ))}
        </div>
        <PillSelect
          label="Size"
          value={bucket}
          options={BUCKETS.map((item) => ({ id: item.id, label: item.label }))}
          onChange={setBucket}
        />
        <ul className="model-list">
          {visible.map((repo) => (
            <li key={repo.id} className="hf-result">
              <button type="button" className="linkish" onClick={() => void openRepo(repo)}>
                <strong className="hf-name">{repo.id}</strong>
              </button>
              <div className="model-meta">
                {(repo.categories.length > 0 ? repo.categories : [repo.pipeline || "GGUF"]).map((tag) => (
                  <span key={tag} className="tag-bubble">{tag}</span>
                ))}
                <span className="tag-bubble">{repo.defaultFile ? fitLabel(repo.files.find((item) => item.name === repo.defaultFile)?.sizeBytes ?? 0) || "GGUF" : "GGUF"}</span>
              </div>
            </li>
          ))}
        </ul>
        {visible.length > 0 ? (
          <button type="button" className="secondary" disabled={busy} onClick={() => void loadMore()}>
            Load more
          </button>
        ) : null}
        {notice ? <p className="hint">{notice}</p> : null}
      </section>
      </div>
    </main>
  );
}

function formatMb(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function summarizeWeights(files: WeightFile[]) {
  const groups = new Map<string, { kind: string; count: number; bytes: number; files: WeightFile[] }>();
  for (const file of files) {
    const current = groups.get(file.kind) ?? { kind: file.kind, count: 0, bytes: 0, files: [] };
    current.count += 1;
    current.bytes += file.sizeBytes;
    current.files.push(file);
    groups.set(file.kind, current);
  }
  return [...groups.values()].sort((a, b) => a.kind.localeCompare(b.kind));
}

function CatalogRow({
  model,
  recommended,
  speed,
  onTogglePin,
  onRename,
  onDelete,
  children,
}: {
  model: CatalogModel;
  recommended: boolean;
  speed?: SpeedStats;
  onTogglePin: () => void;
  onRename: (nextName: string) => Promise<void> | void;
  onDelete: () => void;
  children?: ReactNode;
}) {
  const [editing, setEditing] = useState(false);
  const fit = model.provider === "local" ? fitLabel(model.sizeBytes ?? 0) : "";
  const maxCtx = maxContextOf(model);
  const shownName = modelDisplayName(model);
  return (
    <li className={model.pinned ? "pinned-row" : undefined}>
      <div className="catalog-row-head">
        <button
          type="button"
          className={model.pinned ? "pin-btn on" : "pin-btn"}
          aria-label={model.pinned ? `Unpin ${shownName}` : `Pin ${shownName}`}
          title={model.pinned ? "Unpin model" : "Pin model"}
          onClick={onTogglePin}
        >
          <StarIcon size={14} filled={Boolean(model.pinned)} />
        </button>
        <strong className="model-name">
          {shownName}
          {recommended ? " · Winner" : ""}
        </strong>
        <ModelInfoBubble model={model} />
        <button
          type="button"
          className={editing ? "model-rename-btn on" : "model-rename-btn"}
          aria-label={`Rename ${shownName}`}
          title="Edit custom display name (keeps official file intact)"
          onClick={() => setEditing((v) => !v)}
        >
          <EditPencilIcon size={12} />
        </button>
      </div>
      {editing ? (
        <ModelRenameForm
          initialValue={model.displayName ?? ""}
          officialName={model.name}
          onSave={async (next) => {
            setEditing(false);
            await onRename(next);
          }}
          onCancel={() => setEditing(false)}
        />
      ) : null}
      <div className="model-meta">
        <TagList tags={model.tags} />
        {model.provider === "ollama" && model.family ? <span className="tag-bubble">{model.family}</span> : null}
        <span className="tag-bubble">{formatBytes(model.sizeBytes ?? 0)}</span>
        {maxCtx > 0 ? <span className="tag-bubble">{formatTokens(maxCtx)} ctx</span> : null}
        {speed ? <span className="tag-bubble accent">{speed.genTps.toFixed(1)} tok/s</span> : null}
        {model.provider === "local" ? <span className="tag-bubble">{fit || "Runs on your PC"}</span> : null}
        {model.mmprojPath && !model.tags?.includes("Vision add-on") ? <span className="tag-bubble">Vision add-on</span> : null}
        <button type="button" className="secondary row-btn" onClick={onDelete}>
          Delete
        </button>
      </div>
      {children}
    </li>
  );
}

function TagList({ tags }: { tags?: string[] }) {
  if (!tags || tags.length === 0) return null;
  const unique = Array.from(new Set(tags));
  return (
    <>
      {unique.map((tag) => (
        <span key={tag} className="tag-bubble">
          {tag}
        </span>
      ))}
    </>
  );
}

function DeleteConfirm({
  model,
  onCancel,
  onDelete,
}: {
  model: CatalogModel;
  onCancel: () => void;
  onDelete: () => void;
}) {
  return (
    <div className="approval-card">
      <strong>Delete {model.name}?</strong>
      <p>
        This removes {model.name} ({formatBytes(model.sizeBytes ?? 0)})
        {model.provider === "ollama" ? " from the local Ollama app." : " from the app models folder."}
      </p>
      <div className="choice-row">
        <button type="button" className="primary" onClick={onDelete}>
          Delete
        </button>
        <button type="button" className="secondary" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
  );
}

