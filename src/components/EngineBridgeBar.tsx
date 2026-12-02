import { useEffect, useRef, useState } from "react";
import { api, onNightShiftUpdated } from "../api";
import type { EngineBridgeStatus, EngineNodeStatus, KbPreset, NightShiftStatus } from "../types";

export function EngineBridgeBar({
  onOpenNightShift,
}: {
  onOpenNightShift: () => void;
}) {
  const [bridge, setBridge] = useState<EngineBridgeStatus | null>(null);
  const [presets, setPresets] = useState<KbPreset[]>([]);
  const [nsStatus, setNsStatus] = useState<NightShiftStatus | null>(null);
  const [kbOpen, setKbOpen] = useState(false);
  const [mountingId, setMountingId] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  async function refreshAll() {
    setRefreshing(true);
    try {
      const [status, presetList, ns] = await Promise.all([
        api.engineBridgeStatus().catch(() => null),
        api.listKbPresets().catch(() => []),
        api.nightShiftStatus().catch(() => null),
      ]);
      if (status) setBridge(status);
      setPresets(presetList);
      if (ns) setNsStatus(ns);
    } finally {
      setRefreshing(false);
    }
  }

  useEffect(() => {
    void refreshAll();
    const timer = window.setInterval(() => {
      if (!document.hidden) {
        void api.engineBridgeStatus().then(setBridge).catch(() => undefined);
        void api.nightShiftStatus().then(setNsStatus).catch(() => undefined);
      }
    }, 15000);
    let stopNs = () => {};
    void onNightShiftUpdated(() => {
      void api.nightShiftStatus().then(setNsStatus).catch(() => undefined);
    }).then((un) => {
      stopNs = un;
    });
    const onLocalNs = () => {
      void api.nightShiftStatus().then(setNsStatus).catch(() => undefined);
    };
    window.addEventListener("cllm-night-shift-changed", onLocalNs);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("cllm-night-shift-changed", onLocalNs);
      stopNs();
    };
  }, []);

  useEffect(() => {
    if (!kbOpen) return;
    const onDown = (event: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(event.target as Node)) {
        setKbOpen(false);
      }
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [kbOpen]);

  async function mountPreset(preset: KbPreset) {
    if (mountingId) return;
    setMountingId(preset.id);
    setNotice(null);
    try {
      const res = await api.mountKbPreset(preset.id);
      setNotice(`Mounted ${res.name} (${res.filesIndexed} files, ${res.chunksIndexed} chunks)`);
      setPresets(await api.listKbPresets().catch(() => presets));
      window.dispatchEvent(new CustomEvent("cllm-kb-mounted", { detail: res }));
      window.setTimeout(() => setNotice(null), 5000);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Could not mount preset.");
    } finally {
      setMountingId(null);
    }
  }

  const nodes: EngineNodeStatus[] = bridge ? [bridge.comfy, bridge.blender, bridge.ue5] : [];
  const mountedCount = presets.filter((p) => p.mounted).length;

  return (
    <div className="engine-bridge-bar" role="region" aria-label="Engine Bridge status">
      <div className="engine-bridge-left">
        <span className="engine-bridge-title">Engine Bridge</span>
        {nodes.map((node) => {
          const stateClass = node.live ? "live" : node.installed ? "ready" : "offline";
          return (
            <button
              key={node.id}
              type="button"
              className={`engine-pill ${stateClass}`}
              title={`${node.label}: ${node.detail} (${node.endpoint}) — click to refresh`}
              onClick={() => void refreshAll()}
            >
              <span className={`engine-dot ${stateClass}`} aria-hidden="true" />
              <span className="engine-pill-name">{node.label}</span>
              <span className="engine-pill-detail">{node.live ? "Live" : node.installed ? "Ready" : "Off"}</span>
            </button>
          );
        })}
        {refreshing ? <span className="engine-refresh-hint">Checking…</span> : null}
        {notice ? <span className="engine-notice">{notice}</span> : null}
      </div>

      <div className="engine-bridge-right">
        <div className="kb-preset-wrap" ref={menuRef}>
          <button
            type="button"
            className="engine-action-btn"
            aria-expanded={kbOpen}
            onClick={() => {
              const next = !kbOpen;
              setKbOpen(next);
              if (next) void api.listKbPresets().then(setPresets).catch(() => undefined);
            }}
          >
            Mount Studio KB{mountedCount > 0 ? ` (${mountedCount})` : ""} ▾
          </button>
          {kbOpen ? (
            <div className="kb-preset-popover" role="dialog" aria-label="Studio Knowledge Base Presets">
              <div className="kb-preset-head">
                <strong>1-Click Studio Knowledge Presets</strong>
                <span className="hint">Read-only Hybrid FTS5 + vector index</span>
              </div>
              {presets.length === 0 ? (
                <p className="hint">No local studio folders detected.</p>
              ) : (
                presets.map((preset) => (
                  <div key={preset.id} className="kb-preset-row">
                    <div className="kb-preset-info">
                      <span className="kb-preset-name">{preset.name}</span>
                      <span className="kb-preset-desc">{preset.description}</span>
                      <span className="kb-preset-path">{preset.path}</span>
                    </div>
                    <button
                      type="button"
                      className={preset.mounted ? "secondary small" : "primary small"}
                      disabled={!preset.exists || mountingId !== null}
                      onClick={() => void mountPreset(preset)}
                    >
                      {mountingId === preset.id
                        ? "Indexing…"
                        : !preset.exists
                          ? "Missing"
                          : preset.mounted
                            ? `Re-sync (${preset.chunkCount})`
                            : "Mount"}
                    </button>
                  </div>
                ))
              )}
            </div>
          ) : null}
        </div>

        <button
          type="button"
          className={`engine-action-btn night-shift-trigger${nsStatus?.running ? " running" : ""}`}
          onClick={onOpenNightShift}
          title="Open Night-Shift sequential GPU goal queue"
        >
          <span>Night-Shift</span>
          {nsStatus?.running ? (
            <span className="ns-badge live">Running</span>
          ) : nsStatus && nsStatus.queuedCount > 0 ? (
            <span className="ns-badge">{nsStatus.queuedCount}</span>
          ) : null}
        </button>
      </div>
    </div>
  );
}
