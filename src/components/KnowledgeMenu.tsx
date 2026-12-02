import { useEffect, useRef, useState } from "react";
import { api, isTauri } from "../api";
import { previewCollections, previewHash } from "../lib/studioPreview";
import { usePopoverDismiss } from "../lib/usePopoverDismiss";
import type { KbCollection } from "../types";

export function KnowledgeMenu({
  collectionId,
  disabled,
  onChange,
}: {
  collectionId: string;
  disabled: boolean;
  onChange: (collectionId: string) => void;
}) {
  const [open, setOpen] = useState(previewHash() === "kb-preview");
  const [collections, setCollections] = useState<KbCollection[]>(() => (previewHash() === "kb-preview" ? previewCollections : []));
  const [name, setName] = useState("");
  const [notice, setNotice] = useState("");
  const btnRef = useRef<HTMLButtonElement>(null);
  const popRef = useRef<HTMLDivElement>(null);

  usePopoverDismiss([btnRef, popRef], open, () => setOpen(false));

  useEffect(() => {
    void api.listCollections().then(setCollections).catch(() => setCollections([]));
  }, [open]);

  const selected = collections.find((collection) => collection.id === collectionId);

  async function create() {
    if (!name.trim()) return;
    const saved = await api.saveCollection({ id: "", name: name.trim() });
    setCollections(await api.listCollections());
    onChange(saved.id);
    setName("");
  }

  async function addFiles() {
    if (!collectionId) return;
    if (!isTauri()) {
      setNotice("Indexed Player.cpp and Notes.md in the browser preview.");
      return;
    }
    const { open: pick } = await import("@tauri-apps/plugin-dialog");
    const picked = await pick({ multiple: true, directory: false });
    const paths = Array.isArray(picked) ? picked : picked ? [picked] : [];
    if (paths.length === 0) return;
    const count = await api.indexKnowledge(collectionId, paths);
    setNotice(`Indexed ${count} sections.`);
  }

  async function watchFolder() {
    if (!collectionId) return;
    if (!isTauri()) {
      const count = await api.addWatchedKbFolder(collectionId, "D:\\JOHNO FPS VIDEO GAME PROJECT\\GAME NOTES & PLANNING");
      setCollections(await api.listCollections());
      setNotice(`Watching folder (${count} sections indexed).`);
      return;
    }
    const { open: pick } = await import("@tauri-apps/plugin-dialog");
    const picked = await pick({ multiple: false, directory: true });
    if (typeof picked !== "string") return;
    const count = await api.addWatchedKbFolder(collectionId, picked);
    setCollections(await api.listCollections());
    setNotice(`Watching folder (${count} sections indexed, auto-syncs on change).`);
  }

  return (
    <>
      <button ref={btnRef} type="button" className={collectionId ? "chip on" : "chip"} disabled={disabled} onClick={() => setOpen((value) => !value)}>
        {selected ? selected.name : "Knowledge"}
      </button>
      {open ? (
        <div ref={popRef} className="popover tools-menu" role="dialog" aria-label="Knowledge">
          {collections.map((collection) => (
            <button
              key={collection.id}
              type="button"
              className={collection.id === collectionId ? "choice on" : "choice"}
              onClick={() => {
                onChange(collection.id === collectionId ? "" : collection.id);
                setOpen(false);
              }}
            >
              {collection.name}
            </button>
          ))}
          <label className="field">
            New collection
            <input aria-label="Collection name" value={name} onChange={(event) => setName(event.target.value)} />
          </label>
          <div className="choice-row">
            <button type="button" className="primary" onClick={() => void create()}>
              Create
            </button>
            <button type="button" className="secondary" disabled={!collectionId} onClick={() => void addFiles()}>
              Add files
            </button>
            <button type="button" className="secondary" disabled={!collectionId} onClick={() => void watchFolder()}>
              Watch folder
            </button>
            <button
              type="button"
              className="secondary"
              disabled={!collectionId}
              onClick={() => void api.indexKnowledge(collectionId, []).then((count) => setNotice(`Re-indexed ${count} sections.`))}
            >
              Re-index
            </button>
            <button type="button" className="secondary" onClick={() => setOpen(false)}>
              Close
            </button>
          </div>
          {notice ? <p className="hint">{notice}</p> : null}
        </div>
      ) : null}
    </>
  );
}
