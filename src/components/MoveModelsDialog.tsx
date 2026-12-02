import { useEffect, useState } from "react";
import { api } from "../api";
import { askConfirm } from "../lib/confirm";
import type { LuPreview } from "../types";

function formatBytes(size: number): string {
  if (!size) return "0 B";
  const gb = size / 1024 ** 3;
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  const mb = size / 1024 ** 2;
  if (mb >= 1) return `${mb.toFixed(0)} MB`;
  return `${size} B`;
}

export function MoveModelsDialog({ onClose }: { onClose: () => void }) {
  const [plan, setPlan] = useState<LuPreview | null>(null);
  const [notice, setNotice] = useState("");

  useEffect(() => {
    void api.previewLuMove().then(setPlan).catch((reason: unknown) => {
      setNotice(reason instanceof Error ? reason.message : "Could not look for Locally Uncensored folders.");
    });
  }, []);

  async function move() {
    const next = await api.moveLuModels();
    setPlan(next);
    setNotice("Moved the GGUF files into this app's models folder. The old folders are still there.");
  }

  async function remove() {
    if (!plan) return;
    const yes = await askConfirm(
      "Delete the listed Locally Uncensored folders? This cannot be undone. ComfyUI models are not included.",
      "Delete LU folders",
    );
    if (yes !== true) return;
    const next = await api.deleteLuFolders(plan.folders.map((folder) => folder.path));
    setPlan(next);
    setNotice("Those folders were deleted.");
  }

  return (
    <div className="modal-back" role="presentation">
      <section className="card modal" role="dialog" aria-label="Move models from Locally Uncensored">
        <h2>Move models from LU</h2>
        <p className="hint">
          Chat GGUFs move into this app's models folder, sorted by type. Nothing is deleted until you press the delete button and confirm.
        </p>
        {plan?.files.map((file) => (
          <p key={file.from} className="search-hit">
            <strong>{file.kind}</strong> {formatBytes(file.bytes)}
            <br />
            {file.from}
          </p>
        ))}
        {plan && plan.files.length === 0 ? <p className="hint">No GGUF files are left to move.</p> : null}
        <h3>LU folders</h3>
        {plan?.folders.map((folder) => (
          <p key={folder.path} className="search-hit">
            <strong>{formatBytes(folder.bytes)}</strong> {folder.path}
          </p>
        ))}
        {plan && plan.folders.length === 0 ? <p className="hint">No Locally Uncensored model folders were found.</p> : null}
        {notice ? <p className="hint">{notice}</p> : null}
        <div className="choice-row">
          <button type="button" className="primary" disabled={!plan || plan.files.length === 0} onClick={() => void move()}>
            Move these files
          </button>
          <button type="button" className="secondary" disabled={!plan || plan.folders.length === 0} onClick={() => void remove()}>
            Delete these LU folders
          </button>
          <button type="button" className="secondary" onClick={onClose}>
            Close
          </button>
        </div>
      </section>
    </div>
  );
}
