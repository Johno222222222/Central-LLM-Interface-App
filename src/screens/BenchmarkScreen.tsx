import { useEffect, useMemo, useState } from "react";
import { api, isTauri, onBenchProgress, onSettingsChanged } from "../api";
import { ModelInfoBubble } from "../components/ModelInfoBubble";
import { askConfirm, deleteAfterYes } from "../lib/confirm";
import { modelDisplayName } from "../lib/modelCatalog";
import type { BenchBoard, BenchResult, CatalogModel } from "../types";

type SortKey = "createdAt" | "modelName" | "task" | "genTps" | "promptTps" | "ttftMs" | "loadMs" | "vramMib";

function ms(value: number): string {
  if (!value) return "—";
  if (value < 1000) return `${Math.round(value)} ms`;
  return `${(value / 1000).toFixed(1)} s`;
}

function rate(value: number): string {
  if (!value) return "—";
  return value >= 10 ? `${Math.round(value)}` : value.toFixed(1);
}

function vram(mib: number): string {
  if (!mib) return "—";
  const gb = mib / 1024;
  return gb >= 1 ? `${gb.toFixed(1)} GB` : `${mib} MB`;
}

function loadLabel(value: number): string {
  const text = ms(value);
  if (text === "—") return "—";
  return `${text} ${value >= 500 ? "cold" : "warm"}`;
}

function eligible(model: CatalogModel, includeCloud: boolean): boolean {
  if (model.chatCapable === false) return false;
  if (model.provider === "local" || model.provider === "ollama") return true;
  return includeCloud && model.provider === "ollama-cloud";
}

export function BenchmarkScreen({ active = true }: { active?: boolean } = {}) {
  const [models, setModels] = useState<CatalogModel[]>([]);
  const [rows, setRows] = useState<BenchResult[]>([]);
  const [board, setBoard] = useState<BenchBoard>({ winners: [], summaries: [] });
  const [picked, setPicked] = useState<string[]>([]);
  const [includeCloud, setIncludeCloud] = useState(false);
  const [running, setRunning] = useState(false);
  const [label, setLabel] = useState("");
  const [notice, setNotice] = useState("");
  const [sortKey, setSortKey] = useState<SortKey>("createdAt");
  const [sortDesc, setSortDesc] = useState(true);

  async function reload() {
    const [catalog, results, nextBoard, status] = await Promise.all([
      api.listModels(),
      api.listBenchmarkResults(),
      api.benchmarkBoard(),
      api.benchmarkStatus(),
    ]);
    setModels(catalog);
    setRows(results);
    setBoard(nextBoard);
    setRunning(status.running);
    setLabel(status.label);
  }

  useEffect(() => {
    void reload().catch((reason: unknown) => setNotice(reason instanceof Error ? reason.message : "Could not load benchmarks."));
    let stop = () => {};
    void onBenchProgress((event) => {
      setLabel(event.modelName && event.task ? `${event.modelName} · ${event.task}` : "");
      setRunning(event.status !== "finished");
      void reload();
    }).then((unlisten) => {
      stop = unlisten;
    });
    let stopSettings = () => {};
    void onSettingsChanged(() => {
      void api.listModels().then(setModels).catch(() => undefined);
    }).then((unlisten) => {
      stopSettings = unlisten;
    });
    return () => {
      stop();
      stopSettings();
    };
  }, []);

  useEffect(() => {
    if (active) {
      void reload().catch(() => undefined);
    }
  }, [active]);

  const choices = models.filter((model) => eligible(model, includeCloud));
  const sorted = useMemo(() => {
    const copy = [...rows];
    copy.sort((a, b) => {
      const left = a[sortKey];
      const right = b[sortKey];
      const order = typeof left === "number" && typeof right === "number" ? left - right : String(left).localeCompare(String(right));
      return sortDesc ? -order : order;
    });
    return copy;
  }, [rows, sortKey, sortDesc]);

  function toggleSort(key: SortKey) {
    if (sortKey === key) setSortDesc((value) => !value);
    else {
      setSortKey(key);
      setSortDesc(key === "createdAt" ? true : key === "modelName" || key === "task" ? false : true);
    }
  }

  function toggleModel(key: string) {
    setPicked((current) => (current.includes(key) ? current.filter((item) => item !== key) : [...current, key]));
  }

  async function run() {
    const selected = choices.filter((model) => picked.includes(`${model.provider}:${model.id}`));
    if (selected.length === 0) {
      setNotice("Pick at least one chat model.");
      return;
    }
    setNotice("");
    setRunning(true);
    try {
      await api.startBenchmark(
        selected.map((model) => ({
          provider: model.provider,
          modelId: model.id,
          seesImages: model.tags?.includes("Sees images") ?? false,
        })),
        includeCloud,
      );
      if (!isTauri()) {
        setRunning(false);
        await reload();
      }
    } catch (reason) {
      setRunning(false);
      setNotice(reason instanceof Error ? reason.message : "The benchmark did not start.");
    }
  }

  async function clearHistory() {
    const cleared = await deleteAfterYes(
      askConfirm("Clear every saved benchmark result? This does not delete any models.", "Clear benchmark history"),
      () => api.clearBenchmarkResults(),
    );
    if (!cleared) return;
    await reload();
    setNotice("Benchmark history cleared.");
  }

  return (
    <main className="page bench-page">
      <div className="bench-header">
        <div>
          <p className="eyebrow">Benchmark</p>
          <h1>Benchmark</h1>
        </div>
        <p className="muted">
          Times local chat models one at a time on your 12 GB GPU, then unloads each one. Scroll independently inside Models or Results.
        </p>
      </div>
      <div className="bench-split">
        <section className="card bench-card">
          <div className="bench-card-head">
            <div className="bench-card-title-row">
              <h2>Models ({choices.length})</h2>
              <div className="button-row">
                <button
                  type="button"
                  className="secondary small"
                  disabled={choices.length === 0}
                  onClick={() => setPicked(choices.map((m) => `${m.provider}:${m.id}`))}
                >
                  Select all
                </button>
                <button
                  type="button"
                  className="secondary small"
                  disabled={picked.length === 0}
                  onClick={() => setPicked([])}
                >
                  Clear
                </button>
              </div>
            </div>
            <label className="check-line">
              <input type="checkbox" checked={includeCloud} onChange={(event) => setIncludeCloud(event.target.checked)} />
              Include Ollama Cloud
            </label>
          </div>
          <div className="bench-scroll">
            {choices.length === 0 ? (
              <p className="muted">No local chat models yet. Download a GGUF or start Ollama.</p>
            ) : (
              <ul className="model-list">
                {choices.map((model) => {
                  const key = `${model.provider}:${model.id}`;
                  return (
                    <li key={key}>
                      <label className="check-line">
                        <input type="checkbox" checked={picked.includes(key)} onChange={() => toggleModel(key)} />
                        <strong>{modelDisplayName(model)}</strong>
                      </label>
                      <div className="bench-model-trail">
                        <ModelInfoBubble model={model} />
                        <span>{model.provider === "local" ? "GGUF" : model.provider === "ollama" ? "Ollama" : "Ollama Cloud"}</span>
                      </div>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>
          <div className="bench-card-foot">
            <div className="choice-row">
              <button type="button" className="primary" disabled={running} onClick={() => void run()}>
                Run selected ({picked.length})
              </button>
              <button type="button" className="secondary" disabled={!running} onClick={() => void api.cancelBenchmark()}>
                Cancel
              </button>
            </div>
            {running ? <p className="hint">{label ? `Running ${label}.` : "Starting the next model."} One model stays loaded at a time.</p> : null}
            {notice ? <p className="hint">{notice}</p> : null}
          </div>
        </section>

        <section className="card bench-card">
          <div className="bench-card-head">
            <div className="bench-card-title-row">
              <h2>Results ({sorted.length})</h2>
              {rows.length > 0 ? (
                <button type="button" className="secondary small" onClick={() => void clearHistory()}>
                  Clear history
                </button>
              ) : null}
            </div>
            {board.summaries.length === 0 ? (
              <p className="muted">Run a model to see which one is fastest for each job.</p>
            ) : (
              <div className="bench-summaries">
                {board.summaries.map((line) => (
                  <p key={line} className="hint">
                    {line}
                  </p>
                ))}
              </div>
            )}
          </div>
          <div className="bench-scroll">
            {sorted.length === 0 ? (
              <p className="hint">No benchmark runs recorded yet.</p>
            ) : (
              <table className="bench-table">
                <thead>
                  <tr>
                    <th><button type="button" onClick={() => toggleSort("modelName")}>Model</button></th>
                    <th><button type="button" onClick={() => toggleSort("task")}>Task</button></th>
                    <th><button type="button" onClick={() => toggleSort("genTps")}>Gen tok/s</button></th>
                    <th><button type="button" onClick={() => toggleSort("promptTps")}>Prompt tok/s</button></th>
                    <th><button type="button" onClick={() => toggleSort("ttftMs")}>First token</button></th>
                    <th><button type="button" onClick={() => toggleSort("loadMs")}>Load</button></th>
                    <th><button type="button" onClick={() => toggleSort("vramMib")}>VRAM</button></th>
                    <th>Tool call</th>
                    <th><button type="button" onClick={() => toggleSort("createdAt")}>When</button></th>
                  </tr>
                </thead>
                <tbody>
                  {sorted.map((row) => {
                    const matched = models.find((m) => m.id === row.modelId && m.provider === row.provider) ?? models.find((m) => m.id === row.modelId);
                    const shown = matched ? modelDisplayName(matched, true) : row.modelName;
                    return (
                    <tr key={row.id}>
                      <td title={row.modelName}>
                        {shown}
                        {row.status === "failed" || row.status === "error" ? <div className="hint">Failed · {row.error || "the model did not answer"}</div> : null}
                      </td>
                      <td>{row.task}</td>
                      <td title={row.error || undefined}>{row.status === "failed" || row.status === "error" ? "Failed" : row.genTps > 0 ? rate(row.genTps) : "—"}</td>
                      <td>{row.status === "failed" || row.status === "error" ? "Failed" : rate(row.promptTps)}</td>
                      <td>{row.status === "failed" || row.status === "error" ? "Failed" : ms(row.ttftMs)}</td>
                      <td>{row.status === "failed" || row.status === "error" ? "Failed" : loadLabel(row.loadMs)}</td>
                      <td>{vram(row.vramMib)}</td>
                      <td>{row.task === "tools" ? (row.status === "failed" || row.status === "error" ? "Failed" : row.toolOk ? "Yes" : "No") : "—"}</td>
                      <td>{row.createdAt.slice(0, 16).replace("T", " ")}</td>
                    </tr>
                    );
                  })}
                </tbody>
              </table>
            )}
          </div>
          {sorted.some((row) => row.error) ? (
            <div className="bench-card-foot">
              <p className="hint">{sorted.find((row) => row.error)?.error}</p>
            </div>
          ) : null}
        </section>
      </div>
    </main>
  );
}
