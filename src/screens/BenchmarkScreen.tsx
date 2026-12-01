import { useEffect, useMemo, useState } from "react";
import { api, isTauri, onBenchProgress } from "../api";
import { askConfirm, deleteAfterYes } from "../lib/confirm";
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

export function BenchmarkScreen() {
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
    return () => stop();
  }, []);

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
    <main className="page">
      <p className="eyebrow">Benchmark</p>
      <h1>Benchmark</h1>
      <p className="muted">
        Times local chat models one at a time on this 12 GB card, then unloads each one. Non-chat files such as chatterbox are skipped.
        Ollama Cloud stays off unless you opt in.
      </p>
      <section className="card">
        <h2>Models</h2>
        <label className="check-line">
          <input type="checkbox" checked={includeCloud} onChange={(event) => setIncludeCloud(event.target.checked)} />
          Include Ollama Cloud
        </label>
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
                    <strong>{model.name}</strong>
                  </label>
                  <span>{model.provider === "local" ? "GGUF" : model.provider === "ollama" ? "Ollama" : "Ollama Cloud"}</span>
                </li>
              );
            })}
          </ul>
        )}
        <div className="choice-row">
          <button type="button" className="primary" disabled={running} onClick={() => void run()}>
            Run selected
          </button>
          <button type="button" className="secondary" disabled={!running} onClick={() => void api.cancelBenchmark()}>
            Cancel
          </button>
        </div>
        {running ? <p className="hint">{label ? `Running ${label}.` : "Starting the next model."} One model stays loaded at a time.</p> : null}
        {notice ? <p className="hint">{notice}</p> : null}
      </section>
      <section className="card">
        <h2>Results</h2>
        {board.summaries.length === 0 ? (
          <p className="muted">Run a model to see which one is fastest for each job.</p>
        ) : (
          board.summaries.map((line) => (
            <p key={line} className="hint">
              {line}
            </p>
          ))
        )}
        {sorted.length === 0 ? null : (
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
              {sorted.map((row) => (
                <tr key={row.id}>
                  <td>
                    {row.modelName}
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
              ))}
            </tbody>
          </table>
        )}
        {rows.length > 0 ? (
          <button type="button" className="secondary" onClick={() => void clearHistory()}>
            Clear history
          </button>
        ) : null}
        {sorted.some((row) => row.error) ? (
          <p className="hint">{sorted.find((row) => row.error)?.error}</p>
        ) : null}
      </section>
    </main>
  );
}
