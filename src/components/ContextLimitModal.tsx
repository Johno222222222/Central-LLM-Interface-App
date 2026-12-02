import { useEffect, useMemo, useState } from "react";
import { formatContext } from "../lib/chatText";
import type { CatalogModel, Chat, ContextLimitNotice } from "../types";

interface Props {
  notice: ContextLimitNotice;
  chat: Chat;
  models: CatalogModel[];
  busy: boolean;
  onSummarizeContinue: () => void;
  onFreshChat: () => void;
  onSwitchCloud: (model: CatalogModel) => void;
  onOpenSettings?: () => void;
  onClose: () => void;
}

export function ContextLimitModal({
  notice,
  chat,
  models,
  busy,
  onSummarizeContinue,
  onFreshChat,
  onSwitchCloud,
  onOpenSettings,
  onClose,
}: Props) {
  const cloudModels = useMemo(
    () =>
      models.filter(
        (model) =>
          model.provider !== "local" &&
          model.provider !== "ollama" &&
          model.keySaved &&
          model.chatCapable !== false,
      ),
    [models],
  );
  const [selectedCloudId, setSelectedCloudId] = useState<string>(() => cloudModels[0]?.id ?? "");

  const activeCloud =
    cloudModels.find((m) => m.id === selectedCloudId) ?? cloudModels[0] ?? null;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !busy) onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [busy, onClose]);

  const ceilingLabel = formatContext(notice.contextLimit, notice.contextLimit).split("/")[1] ?? `${notice.contextLimit}`;

  return (
    <div
      className="ctx-modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="Context limit reached"
      onClick={() => {
        if (!busy) onClose();
      }}
    >
      <div className="ctx-modal" onClick={(event) => event.stopPropagation()}>
        <div className="ctx-modal-head">
          <div>
            <h2>Context limit reached</h2>
            <p className="muted">
              {notice.modelId || chat.modelId} · {ceilingLabel} window
              {notice.kvQuant === "q8_0" ? " (q8_0 KV cache)" : ""}
              {notice.vramMib > 0 ? ` · ${Math.round(notice.vramMib / 1024)} GB GPU` : ""}
            </p>
          </div>
          <button
            type="button"
            className="secondary row-btn"
            disabled={busy}
            onClick={onClose}
          >
            Close
          </button>
        </div>

        <p className="ctx-modal-reason">{notice.reason}</p>

        <div className="ctx-modal-actions">
          <div className="ctx-action-card">
            <div className="ctx-action-copy">
              <strong>Summarize &amp; continue</strong>
              <span>
                Condenses earlier messages into a clean continuation chat in the same Project Hub and immediately answers your last prompt.
              </span>
            </div>
            <button
              type="button"
              className="primary"
              disabled={busy}
              onClick={onSummarizeContinue}
            >
              {busy ? "Summarizing…" : "Summarize & continue"}
            </button>
          </div>

          <div className="ctx-action-card">
            <div className="ctx-action-copy">
              <strong>Start a fresh chat</strong>
              <span>
                Opens a brand-new thread keeping your current model, Project Hub, workspace, persona, agent, and tool toggles.
              </span>
            </div>
            <button
              type="button"
              className="secondary"
              disabled={busy}
              onClick={onFreshChat}
            >
              Start a fresh chat
            </button>
          </div>

          <div className="ctx-action-card">
            <div className="ctx-action-copy">
              <strong>Switch to a cloud model</strong>
              <span>
                Keep this full thread intact and continue on a hosted 128K–1M context model.
              </span>
            </div>
            {cloudModels.length > 0 && activeCloud ? (
              <div className="ctx-cloud-picker">
                <select
                  aria-label="Cloud model"
                  value={activeCloud.id}
                  disabled={busy}
                  onChange={(event) => setSelectedCloudId(event.target.value)}
                >
                  {cloudModels.map((model) => (
                    <option key={`${model.provider}:${model.id}`} value={model.id}>
                      {model.provider} · {model.name} ({Math.round(model.contextLimit / 1000)}K)
                    </option>
                  ))}
                </select>
                <button
                  type="button"
                  className="secondary"
                  disabled={busy}
                  onClick={() => onSwitchCloud(activeCloud)}
                >
                  Switch &amp; continue
                </button>
              </div>
            ) : (
              <div className="ctx-cloud-empty">
                <span className="muted">
                  No cloud API keys saved yet (OpenAI, Anthropic, Gemini, OpenRouter, DeepSeek, or Ollama Cloud).
                </span>
                {onOpenSettings ? (
                  <button
                    type="button"
                    className="secondary"
                    disabled={busy}
                    onClick={onOpenSettings}
                  >
                    Open Settings
                  </button>
                ) : null}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
