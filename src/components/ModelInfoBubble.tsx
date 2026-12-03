import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { providerLabel } from "../lib/chatText";
import { hasCustomDisplayName } from "../lib/modelCatalog";
import { usePopoverDismiss } from "../lib/usePopoverDismiss";
import type { CatalogModel } from "../types";
import { CheckIcon, CopyIcon, InfoIcon } from "./Icons";

function basename(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

export function ModelInfoBubble({ model }: { model: CatalogModel }) {
  const [open, setOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const [coords, setCoords] = useState<{ top: number; left: number }>({ top: 0, left: 0 });
  const btnRef = useRef<HTMLButtonElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  usePopoverDismiss([btnRef, popRef], open, () => setOpen(false));

  useEffect(() => {
    if (!open || !btnRef.current) return;
    const rect = btnRef.current.getBoundingClientRect();
    const width = 340;
    const estHeight = 190;
    const left = Math.max(12, Math.min(window.innerWidth - width - 12, rect.right - width));
    const spaceBelow = window.innerHeight - rect.bottom - 12;
    const top =
      spaceBelow >= estHeight || rect.top < estHeight
        ? Math.min(window.innerHeight - estHeight - 8, rect.bottom + 6)
        : Math.max(8, rect.top - estHeight - 6);
    setCoords({ top, left });
  }, [open]);

  const customized = hasCustomDisplayName(model);
  const copyOfficial = () => {
    void navigator.clipboard?.writeText(model.name).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1200);
    });
  };

  return (
    <>
      <button
        ref={btnRef}
        type="button"
        className={customized ? "model-info-btn aliased" : "model-info-btn"}
        aria-label={`Model info for ${model.name}`}
        title={
          customized
            ? `Custom alias "${model.displayName}" — official model: ${model.name} (click for details)`
            : `Official model: ${model.name}`
        }
        aria-expanded={open}
        onClick={(event) => {
          event.stopPropagation();
          setOpen((v) => !v);
        }}
      >
        <InfoIcon size={13} />
      </button>
      {open && typeof document !== "undefined"
        ? createPortal(
            <div
              ref={popRef}
              data-nested-popover="true"
              className="model-info-popover"
              role="dialog"
              aria-label={`Official info for ${model.name}`}
              style={{ top: `${coords.top}px`, left: `${coords.left}px` }}
              onClick={(event) => event.stopPropagation()}
            >
              <div className="model-info-head">
                <strong>Official Model Identity</strong>
                <button
                  type="button"
                  className="chip small"
                  onClick={copyOfficial}
                  title="Copy official model name"
                >
                  {copied ? <CheckIcon size={12} /> : <CopyIcon size={12} />}
                  <span>{copied ? "Copied" : "Copy name"}</span>
                </button>
              </div>
              <div className="model-info-row">
                <span className="model-info-k">Official name</span>
                <code className="model-info-v">{model.name}</code>
              </div>
              {model.id !== model.name ? (
                <div className="model-info-row">
                  <span className="model-info-k">Canonical ID</span>
                  <code className="model-info-v">{model.id}</code>
                </div>
              ) : null}
              <div className="model-info-row">
                <span className="model-info-k">Provider</span>
                <span className="model-info-v">{providerLabel(model.provider)}</span>
              </div>
              {customized ? (
                <div className="model-info-row">
                  <span className="model-info-k">Custom alias</span>
                  <span className="model-info-v">{model.displayName}</span>
                </div>
              ) : null}
              {model.mmprojPath ? (
                <div className="model-info-row">
                  <span className="model-info-k">Vision projector</span>
                  <code className="model-info-v">{basename(model.mmprojPath)}</code>
                </div>
              ) : null}
              {model.path ? (
                <div className="model-info-row">
                  <span className="model-info-k">Disk file</span>
                  <code className="model-info-v">{model.path}</code>
                </div>
              ) : null}
            </div>,
            document.body,
          )
        : null}
    </>
  );
}

export function ModelRenameForm({
  initialValue,
  officialName,
  onSave,
  onCancel,
}: {
  initialValue: string;
  officialName: string;
  onSave: (nextName: string) => Promise<void> | void;
  onCancel: () => void;
}) {
  const [value, setValue] = useState(initialValue);
  return (
    <form
      className="model-rename-form"
      onClick={(event) => event.stopPropagation()}
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void onSave(value);
      }}
    >
      <input
        type="text"
        autoFocus
        maxLength={120}
        value={value}
        placeholder={officialName.replace(/\.gguf$/i, "")}
        aria-label={`Custom display name for ${officialName}`}
        onChange={(event) => setValue(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            onCancel();
          }
        }}
      />
      <button type="submit" className="primary small">
        Save
      </button>
      {initialValue.trim() ? (
        <button
          type="button"
          className="secondary small"
          onClick={(event) => {
            event.stopPropagation();
            void onSave("");
          }}
        >
          Reset
        </button>
      ) : null}
      <button
        type="button"
        className="secondary small"
        onClick={(event) => {
          event.stopPropagation();
          onCancel();
        }}
      >
        Cancel
      </button>
    </form>
  );
}
