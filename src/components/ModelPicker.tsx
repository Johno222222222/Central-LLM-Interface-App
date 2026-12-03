import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import { BoltIcon, EditPencilIcon, StarIcon } from "./Icons";
import { ModelFilterBar } from "./ModelFilterBar";
import { ModelInfoBubble, ModelRenameForm } from "./ModelInfoBubble";
import { PillSelect } from "./PillSelect";
import { chatPickerModels, formatTokens, providerLabel } from "../lib/chatText";
import {
  formatShortBytes,
  hasCustomDisplayName,
  isCloudProvider,
  matchesModelFilter,
  maxContextOf,
  modelDisplayName,
  modelSpeedKey,
  primaryRoleOf,
  sortCatalogModels,
  speedMapFromBenchmarks,
  type ModelRoleFilter,
  type ModelSortMode,
  type SpeedStats,
} from "../lib/modelCatalog";
import { usePopoverDismiss } from "../lib/usePopoverDismiss";
import type { CatalogModel, ProviderId } from "../types";

export function ModelPicker({
  models,
  selectedId,
  autoRoute = false,
  disabled,
  onSelect,
  onToggleAuto,
  onModels,
}: {
  models: CatalogModel[];
  selectedId: string;
  autoRoute?: boolean;
  disabled: boolean;
  onSelect: (model: CatalogModel) => void;
  onToggleAuto?: (enabled: boolean) => void;
  onModels: (models: CatalogModel[]) => void;
}) {
  const [open, setOpen] = useState(false);
  const btnRef = useRef<HTMLButtonElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  usePopoverDismiss([btnRef, popRef], open, () => setOpen(false), true);
  const [renamingKey, setRenamingKey] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [role, setRole] = useState<ModelRoleFilter>("all");
  const [sort, setSort] = useState<ModelSortMode>("recommended");
  const [showCloud, setShowCloud] = useState<boolean>(() => {
    try {
      return localStorage.getItem("cllm-picker-show-cloud") !== "0";
    } catch {
      return true;
    }
  });
  const [customProvider, setCustomProvider] = useState<ProviderId>("local");
  const [customId, setCustomId] = useState("");
  const [note, setNote] = useState<string | null>(null);
  const [recommended, setRecommended] = useState<Set<string>>(new Set());
  const [speeds, setSpeeds] = useState<Map<string, SpeedStats>>(new Map());
  const selected = models.find((model) => model.id === selectedId);
  const onModelsRef = useRef(onModels);
  onModelsRef.current = onModels;

  useEffect(() => {
    if (!open) return;
    void Promise.all([api.benchmarkBoard(), api.listBenchmarkResults()])
      .then(([board, results]) => {
        setRecommended(new Set(board.winners.map((winner) => modelSpeedKey(winner.provider, winner.modelId))));
        setSpeeds(speedMapFromBenchmarks(results));
      })
      .catch(() => {
        setRecommended(new Set());
        setSpeeds(new Map());
      });
    void api
      .listModels()
      .then((fresh) => {
        if (fresh.length > 0) onModelsRef.current(fresh);
      })
      .catch(() => undefined);
  }, [open]);

  function toggleShowCloud() {
    setShowCloud((prev) => {
      const next = !prev;
      try {
        localStorage.setItem("cllm-picker-show-cloud", next ? "1" : "0");
      } catch {
        // Ignore storage quota errors in sandbox
      }
      if (!next && isCloudProvider(customProvider)) {
        setCustomProvider("local");
      }
      return next;
    });
  }

  const filteredSorted = useMemo(() => {
    const visible = chatPickerModels(models).filter(
      (model) => (showCloud || !isCloudProvider(model.provider)) && matchesModelFilter(model, role, query),
    );
    return sortCatalogModels(visible, sort, recommended, speeds);
  }, [models, showCloud, role, query, sort, recommended, speeds]);

  const sections = useMemo(() => {
    if (sort === "role") {
      const byRole = new Map<string, CatalogModel[]>();
      for (const model of filteredSorted) {
        const key = primaryRoleOf(model);
        const list = byRole.get(key) ?? [];
        list.push(model);
        byRole.set(key, list);
      }
      return [...byRole.entries()].map(([title, list]) => ({ key: title, title, provider: null as ProviderId | null, models: list }));
    }
    if (sort === "recommended") {
      const order: ProviderId[] = ["local", "ollama", "ollama-cloud", "openai", "anthropic", "gemini", "deepseek", "openrouter"];
      const byProv = new Map<ProviderId, CatalogModel[]>();
      for (const model of filteredSorted) {
        const list = byProv.get(model.provider) ?? [];
        list.push(model);
        byProv.set(model.provider, list);
      }
      return order
        .filter((p) => (byProv.get(p)?.length ?? 0) > 0)
        .map((provider) => ({
          key: provider,
          title: providerLabel(provider),
          provider,
          models: byProv.get(provider) ?? [],
        }));
    }
    return filteredSorted.length > 0
      ? [{ key: "all", title: `Models (${filteredSorted.length})`, provider: null as ProviderId | null, models: filteredSorted }]
      : [];
  }, [filteredSorted, sort]);

  async function togglePin(model: CatalogModel) {
    const nextPinned = !model.pinned;
    onModels(models.map((item) => (item.id === model.id && item.provider === model.provider ? { ...item, pinned: nextPinned } : item)));
    try {
      await api.toggleModelPin(model.id, nextPinned);
    } catch (error) {
      setNote(noteFrom(error, "Could not update pin."));
    }
  }

  async function saveAlias(model: CatalogModel, nextName: string) {
    setRenamingKey(null);
    try {
      const saved = await api.setModelDisplayName(model.id, nextName);
      onModels(
        models.map((item) =>
          item.id === model.id && item.provider === model.provider
            ? { ...item, displayName: saved }
            : item,
        ),
      );
      setNote(saved ? `Renamed to "${saved}".` : `Restored official name for ${model.name}.`);
    } catch (error) {
      setNote(noteFrom(error, "Could not save display name."));
    }
  }

  async function unload() {
    try {
      setNote(await api.unloadAll());
      onModels(await api.listModels());
    } catch (error) {
      setNote(error instanceof Error ? error.message : "Could not unload models.");
    }
  }

  async function refresh(provider: ProviderId) {
    try {
      const fresh = await api.refreshHosted(provider);
      const rest = models.filter((model) => model.provider !== provider);
      onModels([...rest, ...fresh]);
      setNote(`Updated the ${providerLabel(provider)} list.`);
    } catch (error) {
      setNote(noteFrom(error, "Could not refresh that provider."));
    }
  }

  const buttonLabel = autoRoute
    ? `Auto · ${selected ? modelDisplayName(selected, true) : "Smart Router"}`
    : selected
      ? `${providerLabel(selected.provider)} · ${modelDisplayName(selected, true)}`
      : selectedId || "Pick a model";

  const buttonTitle = selected
    ? hasCustomDisplayName(selected)
      ? `${providerLabel(selected.provider)} · ${selected.displayName} (${selected.name})`
      : `${providerLabel(selected.provider)} · ${selected.name}`
    : selectedId || "Pick a model";

  return (
    <>
      <button
        ref={btnRef}
        type="button"
        className={autoRoute ? "model-button auto-on" : "model-button"}
        disabled={disabled}
        title={buttonTitle}
        onClick={() => setOpen((value) => !value)}
      >
        {autoRoute ? <BoltIcon size={13} /> : null}
        <span>{buttonLabel}</span>
      </button>
      {open ? (
        <div ref={popRef} className="picker picker-wide" role="dialog" aria-label="Models">
          {onToggleAuto ? (
            <button
              type="button"
              className={autoRoute ? "auto-router-card on" : "auto-router-card"}
              onClick={() => {
                onToggleAuto(!autoRoute);
                if (!autoRoute) setOpen(false);
              }}
            >
              <span className="auto-router-title">
                <BoltIcon size={14} />
                <strong>Auto (Smart Local Router)</strong>
                <span className="tag-bubble">{autoRoute ? "Active" : "Off"}</span>
              </span>
              <small>Auto-picks Vision for images, Coding for Code/Plan mode, and fastest pinned local model for chat.</small>
            </button>
          ) : null}
          <ModelFilterBar
            query={query}
            onQuery={setQuery}
            role={role}
            onRole={setRole}
            sort={sort}
            onSort={setSort}
            compact
          />
          <div className="picker-scroll">
            {sections.map((section) => (
              <section key={section.key}>
                <div className="choice-row section-head">
                  <h3>{section.title}</h3>
                  {section.provider && section.provider !== "local" ? (
                    <button type="button" className="chip" onClick={() => void refresh(section.provider!)}>
                      Refresh
                    </button>
                  ) : null}
                </div>
                {section.models.map((model) => {
                  const incomplete = model.tags?.includes("Incomplete file") ?? false;
                  const speed = speeds.get(modelSpeedKey(model.provider, model.id));
                  const sizeLabel = formatShortBytes(model.sizeBytes);
                  const ctxMax = maxContextOf(model);
                  const isRec = recommended.has(modelSpeedKey(model.provider, model.id));
                  const isActive = model.id === selectedId;
                  const rowKey = `${model.provider}-${model.id}`;
                  const isRenaming = renamingKey === rowKey;
                  const shownName = modelDisplayName(model);
                  return (
                    <div
                      key={rowKey}
                      className={`model-option-row${isActive ? " active" : ""}${isRenaming ? " renaming" : ""}`}
                    >
                      <button
                        type="button"
                        className={model.pinned ? "pin-btn on" : "pin-btn"}
                        aria-label={model.pinned ? `Unpin ${shownName}` : `Pin ${shownName}`}
                        title={model.pinned ? "Unpin model" : "Pin model to top"}
                        onClick={() => void togglePin(model)}
                      >
                        <StarIcon size={13} filled={Boolean(model.pinned)} />
                      </button>
                      <button
                        type="button"
                        className="model-option"
                        disabled={incomplete || (!model.keySaved && model.provider !== "local")}
                        onClick={() => {
                          if (incomplete) return;
                          onToggleAuto?.(false);
                          onSelect(model);
                          setOpen(false);
                        }}
                      >
                        <span className="model-option-top">
                          <strong>{shownName}</strong>
                          {model.loaded ? <span className="pill-badge ok">Loaded</span> : null}
                          {isRec ? <span className="pill-badge accent">Winner</span> : null}
                          {incomplete ? <span className="pill-badge danger">Incomplete</span> : null}
                        </span>
                        <span className="model-option-meta">
                          {!section.provider ? <span className="meta-tag">{providerLabel(model.provider)}</span> : null}
                          {sizeLabel ? <span className="meta-tag">{sizeLabel}</span> : null}
                          {ctxMax > 0 ? <span className="meta-tag">{formatTokens(ctxMax)} ctx</span> : null}
                          {speed ? <span className="meta-tag accent">{speed.genTps.toFixed(0)} tok/s</span> : null}
                          {(model.tags ?? []).slice(0, 2).map((tag) => (
                            <span key={tag} className="meta-tag">{tag}</span>
                          ))}
                          {!model.keySaved && model.provider !== "local" ? (
                            <span className="meta-tag muted">Add key in Settings</span>
                          ) : null}
                        </span>
                      </button>
                      <div className="model-row-actions">
                        <ModelInfoBubble model={model} />
                        <button
                          type="button"
                          className={isRenaming ? "model-rename-btn on" : "model-rename-btn"}
                          aria-label={`Rename ${shownName}`}
                          title="Edit display name (keeps underlying model file intact)"
                          onClick={(event) => {
                            event.stopPropagation();
                            setRenamingKey((cur) => (cur === rowKey ? null : rowKey));
                          }}
                        >
                          <EditPencilIcon size={12} />
                        </button>
                      </div>
                      {isRenaming ? (
                        <ModelRenameForm
                          initialValue={model.displayName ?? ""}
                          officialName={model.name}
                          onSave={(next) => saveAlias(model, next)}
                          onCancel={() => setRenamingKey(null)}
                        />
                      ) : null}
                    </div>
                  );
                })}
              </section>
            ))}
            {sections.length === 0 ? (
              <div className="picker-empty-filter">
                <p className="hint">No models match the active filter.</p>
                <button
                  type="button"
                  className="secondary small"
                  onClick={() => {
                    setQuery("");
                    setRole("all");
                  }}
                >
                  Reset filters
                </button>
              </div>
            ) : null}
          </div>
          {showCloud ? (
            <div className="custom-model">
              <PillSelect
                label="Provider for a custom model id"
                value={customProvider}
                options={(["local", "openai", "anthropic", "gemini", "deepseek", "openrouter"] as ProviderId[]).map(
                  (provider) => ({ id: provider, label: providerLabel(provider) }),
                )}
                onChange={(id) => setCustomProvider(id as ProviderId)}
              />
              <input
                aria-label="Custom model id"
                value={customId}
                placeholder="Custom model id"
                onChange={(event) => setCustomId(event.target.value)}
              />
              <button
                type="button"
                className="secondary"
                onClick={() => {
                  const id = customId.trim();
                  if (!id) return;
                  onToggleAuto?.(false);
                  onSelect({
                    id,
                    name: id,
                    provider: customProvider,
                    family: "Custom",
                    contextLimit: customProvider === "local" ? 8192 : 128000,
                    installed: true,
                    loaded: false,
                    keySaved: true,
                  });
                  setOpen(false);
                }}
              >
                Use
              </button>
            </div>
          ) : null}
          <div className="picker-foot">
            <button type="button" className="secondary" onClick={() => void unload()}>
              Unload all models
            </button>
            <button
              type="button"
              className={showCloud ? "chip on" : "chip"}
              title={showCloud ? "Hide hosted cloud models from list" : "Show hosted cloud models in list"}
              onClick={toggleShowCloud}
            >
              {showCloud ? "Cloud: On" : "Cloud: Off"}
            </button>
            {note ? <span className="hint">{note}</span> : null}
          </div>
        </div>
      ) : null}
    </>
  );
}

function noteFrom(error: unknown, fallback: string): string {
  if (typeof error === "string" && error.trim()) return error;
  if (error instanceof Error && error.message.trim()) return error.message;
  if (error && typeof error === "object" && "message" in error && typeof error.message === "string") return error.message;
  return fallback;
}
