import { useEffect, useState } from "react";
import { api, onAppNavigate, onSettingsChanged } from "./api";
import { applyTheme, nextPalette, normalizePalette, THEME_PALETTES } from "./theme";
import { ChatScreen } from "./screens/ChatScreen";
import { CreateScreen } from "./screens/CreateScreen";
import { ModelsScreen } from "./screens/ModelsScreen";
import { BenchmarkScreen } from "./screens/BenchmarkScreen";
import { SettingsScreen } from "./screens/SettingsScreen";
import { DesktopBanner } from "./components/DesktopApproval";
import { EngineBridgeBar } from "./components/EngineBridgeBar";
import { CpuGpuIcon, PaletteIcon } from "./components/Icons";
import { NightShiftDrawer } from "./components/NightShiftDrawer";
import { NAV, type AppSettings, type GpuTelemetry, type ScreenId } from "./types";

function screenFromHash(): ScreenId {
  const name = window.location.hash.replace("#", "");
  if (name === "plugins-preview" || name === "memory-preview") return "settings";
  if (name === "move-preview") return "models";
  if (name === "chat" || name === "create" || name === "benchmark" || name === "models" || name === "settings") {
    return name;
  }
  return "chat";
}

export function App() {
  if ((window as Window & { __desktopBanner?: boolean }).__desktopBanner) {
    return <DesktopBanner onStop={() => void api.stopDesktop()} />;
  }
  return <StudioApp />;
}

function StudioApp() {
  const [screen, setScreen] = useState<ScreenId>(screenFromHash);
  const [focus, setFocus] = useState("");
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [gpu, setGpu] = useState<GpuTelemetry | null>(null);
  const [freeingVram, setFreeingVram] = useState(false);
  const [nightShiftOpen, setNightShiftOpen] = useState(false);

  useEffect(() => {
    void api.setUiState(screen, focus);
  }, [screen, focus]);

  useEffect(() => {
    let alive = true;
    const loadSettings = () => {
      void api
        .getSettings()
        .then((next) => {
          if (!alive) return;
          setSettings(next);
          applyTheme(next.appearance, next.themePalette);
        })
        .catch(() => undefined);
    };
    const loadGpu = () => {
      if (document.hidden) return;
      void api
        .gpuTelemetry()
        .then((snap) => {
          if (alive) setGpu(snap);
        })
        .catch(() => undefined);
    };
    loadSettings();
    loadGpu();
    const timer = window.setInterval(loadGpu, 6000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, []);

  useEffect(() => {
    const onHash = () => setScreen(screenFromHash());
    const onLocalNav = (event: Event) => {
      const detail = (event as CustomEvent<{ tab?: ScreenId; focus?: string }>).detail;
      if (detail?.tab) setScreen(detail.tab);
      if (typeof detail?.focus === "string") setFocus(detail.focus);
    };
    const onThemeChanged = (event: Event) => {
      const detail = (event as CustomEvent<AppSettings>).detail;
      if (detail) {
        setSettings(detail);
        applyTheme(detail.appearance, detail.themePalette);
      }
    };
    const onOpenNightShift = () => setNightShiftOpen(true);
    window.addEventListener("hashchange", onHash);
    window.addEventListener("cllm-navigate", onLocalNav);
    window.addEventListener("cllm-theme-changed", onThemeChanged);
    window.addEventListener("cllm-open-night-shift", onOpenNightShift);
    return () => {
      window.removeEventListener("hashchange", onHash);
      window.removeEventListener("cllm-navigate", onLocalNav);
      window.removeEventListener("cllm-theme-changed", onThemeChanged);
      window.removeEventListener("cllm-open-night-shift", onOpenNightShift);
    };
  }, []);

  useEffect(() => {
    let stop = () => {};
    void onAppNavigate((tab, nextFocus) => {
      setScreen(tab);
      setFocus(nextFocus);
    }).then((unlisten) => {
      stop = unlisten;
    });
    let stopSettings = () => {};
    void onSettingsChanged(() => {
      void api.getSettings().then((next) => {
        setSettings(next);
        applyTheme(next.appearance, next.themePalette);
      });
      void api.gpuTelemetry().then(setGpu).catch(() => undefined);
    }).then((unlisten) => {
      stopSettings = unlisten;
    });
    return () => {
      stop();
      stopSettings();
    };
  }, []);

  async function cycleThemePalette() {
    if (!settings) return;
    const next = nextPalette(settings.themePalette);
    const updated = { ...settings, appearance: settings.appearance === "light" ? "dark" : settings.appearance, themePalette: next } as AppSettings;
    setSettings(updated);
    applyTheme(updated.appearance, updated.themePalette);
    try {
      await api.saveSettings(updated);
    } catch {
      // Keep optimistic theme applied in preview
    }
  }

  async function freeVram() {
    if (freeingVram) return;
    setFreeingVram(true);
    try {
      await api.unloadAll();
      setGpu(await api.gpuTelemetry());
    } finally {
      setFreeingVram(false);
    }
  }

  const paletteMeta = THEME_PALETTES.find((item) => item.id === normalizePalette(settings?.themePalette));
  const usedGb = gpu ? (gpu.vramUsedMib / 1024).toFixed(1) : "0.0";
  const totalGb = gpu && gpu.vramTotalMib > 0 ? (gpu.vramTotalMib / 1024).toFixed(1) : "12.0";
  const vramPct =
    gpu && gpu.vramTotalMib > 0 ? Math.min(100, Math.round((gpu.vramUsedMib / gpu.vramTotalMib) * 100)) : 0;

  return (
    <div className="app">
      <header className="topnav">
        <div className="brand">
          <img src="/app-logo.png" className="brand-logo" alt="" aria-hidden="true" />
          <strong>Central LLM Studio</strong>
        </div>
        <nav className="topnav-links" aria-label="Main navigation">
          {NAV.map((item) => (
            <button
              key={item.id}
              type="button"
              className={item.soon ? "nav-btn soon" : "nav-btn"}
              aria-current={screen === item.id ? "page" : undefined}
              onClick={() => setScreen(item.id)}
            >
              {item.label}
            </button>
          ))}
        </nav>
        <div className="topnav-right">
          {gpu ? (
            <div
              className={`gpu-hud-pill${vramPct >= 88 ? " high" : ""}`}
              title={
                gpu.loadedModel
                  ? `${gpu.loadedModel}${gpu.kvQuant === "q8_0" ? " (q8 KV)" : ""} · ${usedGb} / ${totalGb} GB VRAM`
                  : `GPU VRAM ${usedGb} / ${totalGb} GB${gpu.comfyConnected ? " · ComfyUI online" : ""}`
              }
            >
              <CpuGpuIcon size={14} />
              <div className="gpu-hud-meter">
                <span className="gpu-hud-label">
                  {usedGb}/{totalGb} GB
                </span>
                <span className="gpu-hud-bar" aria-hidden="true">
                  <span className="gpu-hud-fill" style={{ width: `${vramPct}%` }} />
                </span>
              </div>
              {gpu.loadedModel ? (
                <span className="gpu-hud-model">{shortModelName(gpu.loadedModel)}</span>
              ) : null}
              {gpu.kvQuant === "q8_0" ? <span className="kv-badge">q8</span> : null}
              <span
                className={gpu.comfyConnected ? "hud-dot online" : "hud-dot"}
                title={gpu.comfyConnected ? "ComfyUI online (:8188)" : "ComfyUI offline"}
              />
              {gpu.llamaRunning || gpu.loadedModel ? (
                <button
                  type="button"
                  className="gpu-free-btn"
                  disabled={freeingVram}
                  title="Unload local models and free GPU VRAM"
                  onClick={() => void freeVram()}
                >
                  {freeingVram ? "…" : "Free"}
                </button>
              ) : null}
            </div>
          ) : null}
          <button
            type="button"
            className="palette-cycle-btn"
            title={`Theme palette: ${paletteMeta?.label ?? "Obsidian Amber"} (click to cycle)`}
            onClick={() => void cycleThemePalette()}
          >
            <PaletteIcon size={14} />
            <span className="palette-dot" style={{ background: paletteMeta?.swatches[2] ?? "#e0a15a" }} />
          </button>
        </div>
      </header>
      <EngineBridgeBar onOpenNightShift={() => setNightShiftOpen(true)} />
      <NightShiftDrawer open={nightShiftOpen} onClose={() => setNightShiftOpen(false)} />
      <div className="screen">
        <div hidden={screen !== "chat"}>
          <ChatScreen active={screen === "chat"} />
        </div>
        <div hidden={screen !== "create"}>
          <CreateScreen active={screen === "create"} />
        </div>
        <div hidden={screen !== "benchmark"}>
          <BenchmarkScreen active={screen === "benchmark"} />
        </div>
        <div hidden={screen !== "models"}>
          <ModelsScreen />
        </div>
        <div hidden={screen !== "settings"}>
          <SettingsScreen focus={focus} />
        </div>
      </div>
    </div>
  );
}

function shortModelName(name: string): string {
  const clean = name.replace(/\.gguf$/i, "");
  return clean.length > 20 ? `${clean.slice(0, 18)}…` : clean;
}
