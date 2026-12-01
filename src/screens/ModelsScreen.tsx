import { useEffect, useMemo, useState } from "react";
import { api } from "../api";
import type { AppSettings, CatalogModel, HfFile, HfRepo, WeightFile } from "../types";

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
  const [pendingDelete, setPendingDelete] = useState<CatalogModel | null>(null);

  async function reload() {
    const [nextSettings, nextModels, nextWeights] = await Promise.all([
      api.getSettings(),
      api.listModels(),
      api.listWeightFiles(),
    ]);
    setSettings(nextSettings);
    setModels(nextModels);
    setWeights(nextWeights);
  }

  useEffect(() => {
    void reload();
  }, []);

  const chat = models.filter((model) => model.provider === "local" && model.installed);
  const ollama = models.filter((model) => model.provider === "ollama");
  const weightsBy = (kind: string) => weights.filter((item) => item.kind === kind);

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
      const found = await api.searchHub(`${query} ${categories.join(" ")}`.trim());
      setRepos(found);
      setSelected(null);
      if (found.length === 0) setNotice("No GGUF models matched that search.");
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
      setNotice(`Deleted ${model.name} from Ollama.`);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Ollama could not delete that model.");
    }
  }

  async function saveFolder(key: "imageModelsDir" | "videoModelsDir" | "loraModelsDir", value: string) {
    if (!settings) return;
    const next = await api.saveSettings({ ...settings, [key]: value });
    setSettings(next);
    setWeights(await api.listWeightFiles());
  }

  const chosenFile: HfFile | undefined = selected?.files.find((item) => item.name === file);
  const visionFile = selected?.files.find((item) => item.vision);

  return (
    <main className="page models-page">
      <h1>Models</h1>
      <section className="card">
        <h2>Installed</h2>
        <p className="hint">
          Chat GGUFs live in this app's models folder. The lists below are model files ComfyUI already has on disk.
          They are not workflows. Subfolders are included, and a connected ComfyUI also reports the files it can load.
        </p>
        <ModelGroup title="Chat" models={chat} />
        <h3>Ollama</h3>
        {ollama.length === 0 ? (
          <p className="muted">No local Ollama models. Start Ollama, pull a model, and turn it on in Settings.</p>
        ) : (
          <ul className="model-list">
            {ollama.map((model) => (
              <li key={model.id}>
                <strong>{model.name}</strong>
                <TagList tags={model.tags} />
                <span>{model.family}</span>
                <span>{formatBytes(model.sizeBytes ?? 0)}</span>
                <button type="button" className="secondary" onClick={() => setPendingDelete(model)}>
                  Delete
                </button>
              </li>
            ))}
          </ul>
        )}
        {pendingDelete ? (
          <div className="approval-card">
            <strong>Delete {pendingDelete.name}?</strong>
            <p>
              This removes {pendingDelete.name} ({formatBytes(pendingDelete.sizeBytes ?? 0)}) from the local Ollama app.
              Chat will no longer be able to use it.
            </p>
            <div className="choice-row">
              <button type="button" className="primary" onClick={() => void removeOllama(pendingDelete)}>
                Delete
              </button>
              <button type="button" className="secondary" onClick={() => setPendingDelete(null)}>
                Cancel
              </button>
            </div>
          </div>
        ) : null}
        <FolderList title="Checkpoints" files={weightsBy("checkpoints")} value={settings?.imageModelsDir ?? ""} placeholder="models\\checkpoints" onSave={(value) => void saveFolder("imageModelsDir", value)} />
        <FolderList title="Diffusion models" files={weightsBy("diffusion")} value={settings?.videoModelsDir ?? ""} placeholder="models\\diffusion_models" onSave={(value) => void saveFolder("videoModelsDir", value)} />
        <FolderList title="VAE" files={weightsBy("vae")} value="" placeholder="models\\vae" onSave={() => undefined} />
        <FolderList title="Text encoders" files={weightsBy("text_encoders")} value="" placeholder="models\\text_encoders" onSave={() => undefined} />
        <FolderList title="CLIP" files={weightsBy("clip")} value="" placeholder="models\\clip" onSave={() => undefined} />
        <FolderList title="UNET" files={weightsBy("unet")} value="" placeholder="models\\unet" onSave={() => undefined} />
        <FolderList title="LoRA" files={weightsBy("lora")} value={settings?.loraModelsDir ?? ""} placeholder="models\\loras" onSave={(value) => void saveFolder("loraModelsDir", value)} />
        <FolderList title="Upscale models" files={weightsBy("upscale")} value="" placeholder="models\\upscale_models" onSave={() => undefined} />
      </section>

      <section className="card">
        <h2>Get new</h2>
        <p className="hint">
          Search Hugging Face for GGUF files. A download goes into the app models folder
          {settings ? ` (${settings.modelsDir})` : ""}, not into ComfyUI. IQ2 is listed, but the picker starts at Q4_K_M or the next higher quant.
        </p>
        <div className="button-row">
          <input aria-label="Search Hugging Face" value={query} onChange={(event) => setQuery(event.target.value)} />
          <button type="button" className="primary" disabled={busy} onClick={() => void search()}>
            Search
          </button>
        </div>
        <div className="chip-row">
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
        <label className="field">
          Size
          <select value={bucket} onChange={(event) => setBucket(event.target.value)}>
            {BUCKETS.map((item) => (
              <option key={item.id} value={item.id}>
                {item.label}
              </option>
            ))}
          </select>
        </label>
        <ul className="model-list">
          {visible.map((repo) => (
            <li key={repo.id}>
              <button type="button" className="linkish" onClick={() => void openRepo(repo)}>
                <strong>{repo.id}</strong>
              </button>
              <span>{repo.categories.join(" · ") || repo.pipeline || "GGUF"}</span>
              <span>{repo.defaultFile ? fitLabel(repo.files.find((item) => item.name === repo.defaultFile)?.sizeBytes ?? 0) : ""}</span>
            </li>
          ))}
        </ul>
        {selected ? (
          <div className="download-box">
            <h3>{selected.id}</h3>
            <label className="field">
              Quant
              <select value={file} onChange={(event) => setFile(event.target.value)}>
                {selected.files.filter((item) => !item.vision).map((item) => (
                  <option key={item.name} value={item.name}>
                    {quantOf(item.name) || item.quant} · {item.name} · {formatBytes(item.sizeBytes)}
                  </option>
                ))}
              </select>
            </label>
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
        {notice ? <p className="hint">{notice}</p> : null}
      </section>
    </main>
  );
}

function TagList({ tags }: { tags?: string[] }) {
  if (!tags || tags.length === 0) return null;
  return (
    <span className="chip-row">
      {tags.map((tag) => (
        <span key={tag} className="chip">
          {tag}
        </span>
      ))}
    </span>
  );
}

function ModelGroup({ title, models }: { title: string; models: CatalogModel[] }) {
  return (
    <>
      <h3>{title}</h3>
      {models.length === 0 ? (
        <p className="muted">No chat GGUFs yet. Download one below, or put a file in the models folder.</p>
      ) : (
        <ul className="model-list">
          {models.map((model) => (
            <li key={model.id}>
              <strong>{model.name}</strong>
              <TagList tags={model.tags} />
              <span>{quantOf(model.name) || "quant unknown"}</span>
              <span>{formatBytes(model.sizeBytes ?? 0)}</span>
              <span>{model.sourceLabel || "App folder"}</span>
              <span>{model.path}</span>
              {fitLabel(model.sizeBytes ?? 0) ? <span className="fit">{fitLabel(model.sizeBytes ?? 0)}</span> : null}
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

function FolderList({
  title,
  files,
  value,
  placeholder,
  onSave,
}: {
  title: string;
  files: WeightFile[];
  value: string;
  placeholder: string;
  onSave: (value: string) => void;
}) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  return (
    <>
      <h3>{title}</h3>
      <label className="field">
        Folder, blank uses the ComfyUI install
        <input
          value={draft}
          placeholder={placeholder}
          onChange={(event) => setDraft(event.target.value)}
          onBlur={() => draft !== value && onSave(draft)}
        />
      </label>
      {files.length === 0 ? (
        <p className="muted">Nothing in this folder yet.</p>
      ) : (
        <ul className="model-list">
          {files.map((file) => (
            <li key={file.path}>
              <strong>{file.name}</strong>
              <span>{formatBytes(file.sizeBytes)}</span>
              <span>{file.path}</span>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
