import { useEffect, useMemo, useState } from "react";
import { api, isTauri, onSettingsChanged } from "../api";
import { SearchIcon } from "../components/Icons";
import { MemoryCard } from "../components/MemoryCard";
import { OrchestrationCard } from "../components/OrchestrationCard";
import { PillSelect } from "../components/PillSelect";
import { PluginsCard } from "../components/PluginsCard";
import { RulesSkillsCard } from "../components/RulesSkillsCard";
import { SchedulesCard } from "../components/SchedulesCard";
import { previewHash } from "../lib/studioPreview";
import { applyTheme, normalizePalette, THEME_PALETTES } from "../theme";
import { PROVIDERS, type AppSettings, type Appearance, type CatalogModel, type ComfyStatus, type ProviderId, type ProviderStatus, type RuntimeStatus, type ThemePalette } from "../types";
import { contextSteps } from "../components/MessageView";
import { formatTokens } from "../lib/chatText";
import { modelDisplayName } from "../lib/modelCatalog";

type SettingsSectionId =
  | "general"
  | "runtime"
  | "engines"
  | "rules"
  | "automation"
  | "backup"
  | "all";

interface SectionMeta {
  id: Exclude<SettingsSectionId, "all">;
  title: string;
  subtitle: string;
  cardCount: number;
  focusTargets: string[];
  keywords: string;
}

const SETTINGS_SECTIONS: SectionMeta[] = [
  {
    id: "general",
    title: "General & Voice",
    subtitle: "Themes, speech-to-text, voices & push-to-talk",
    cardCount: 2,
    focusTargets: ["appearance", "voice"],
    keywords: "appearance theme palette dark light obsidian cyan slate oled voice whisper piper chatterbox mic microphone stt tts speak hotkey push to talk",
  },
  {
    id: "runtime",
    title: "Local Runtime & Models",
    subtitle: "llama-server, context sliders & GGUF folders",
    cardCount: 4,
    focusTargets: ["contextLength", "modelContext", "modelsDir", "extraModelDirs"],
    keywords: "local runtime llama server url context length gpu layers unload models folder extra dir locally uncensored gguf",
  },
  {
    id: "engines",
    title: "Engines & API Keys",
    subtitle: "ComfyUI, Ollama, Brave search & cloud keys",
    cardCount: 4,
    focusTargets: ["comfy", "ollama", "webSearch", "providers"],
    keywords: "comfy comfyui host port ollama brave search web openai anthropic gemini deepseek openrouter cloud key api credential",
  },
  {
    id: "rules",
    title: "Rules, Skills & Memory",
    subtitle: "Specialist handoffs, agents, rules, skills, memory & MCP",
    cardCount: 4,
    focusTargets: ["orchestration", "rules", "memory", "plugins"],
    keywords: "orchestration orchestrator unrestricted default mode autonomous planner executor reviewer handoff vram swap agent agents rules rule skill skills skill.md library memory fact facts plugins mcp server",
  },
  {
    id: "automation",
    title: "Automation & Permissions",
    subtitle: "Schedules, tray, desktop step cap & approved folders",
    cardCount: 3,
    focusTargets: ["schedules", "desktop", "approvedFolders"],
    keywords: "schedule schedules cron tray minimize desktop control step cap approved folders files tool permission",
  },
  {
    id: "backup",
    title: "Backup & Data",
    subtitle: "Database zip backup, restore & feedback export",
    cardCount: 2,
    focusTargets: ["backup", "feedback"],
    keywords: "backup restore zip snapshot database studio.db feedback thumbs export json",
  },
];

function sectionForFocus(focus: string): Exclude<SettingsSectionId, "all"> | null {
  if (!focus) return null;
  const hit = SETTINGS_SECTIONS.find((sec) => sec.focusTargets.includes(focus));
  return hit ? hit.id : null;
}

interface SettingsCardDef {
  id: string;
  section: Exclude<SettingsSectionId, "all">;
  keywords: string;
}

const SETTINGS_CARD_INDEX: SettingsCardDef[] = [
  { id: "appearance", section: "general", keywords: "appearance theme palette dark light obsidian amber midnight cyan oled black ue5 slate" },
  { id: "voice", section: "general", keywords: "voice whisper piper chatterbox speech text mic microphone stt tts speak push to talk hotkey chord" },
  { id: "contextLength", section: "runtime", keywords: "local runtime llama server custom url context length gpu layers unload models" },
  { id: "modelsDir", section: "runtime", keywords: "models folder gguf chat models directory" },
  { id: "extraModelDirs", section: "runtime", keywords: "more model folders extra locally uncensored scan" },
  { id: "modelContext", section: "runtime", keywords: "context per model slider window token vision projector" },
  { id: "comfy", section: "engines", keywords: "comfy comfyui desktop host port install path connection" },
  { id: "ollama", section: "engines", keywords: "ollama base url local cloud test connection" },
  { id: "webSearch", section: "engines", keywords: "web search brave api key credential" },
  { id: "providers", section: "engines", keywords: "providers keys openai anthropic gemini deepseek openrouter ollama cloud api key" },
  { id: "orchestration", section: "rules", keywords: "orchestration orchestrator unrestricted default mode step cap autonomous planner executor reviewer handoff vram swap agent agents subagent" },
  { id: "rules", section: "rules", keywords: "rules skill skills skill.md library global workspace glob markdown" },
  { id: "memory", section: "rules", keywords: "memory facts remember auto memory" },
  { id: "plugins", section: "rules", keywords: "plugins mcp server tool discovery import" },
  { id: "schedules", section: "automation", keywords: "scheduled tasks cron system tray minimize automation" },
  { id: "desktop", section: "automation", keywords: "desktop control step cap monitor" },
  { id: "approvedFolders", section: "automation", keywords: "folders files tool read approved permissions" },
  { id: "backup", section: "backup", keywords: "backup restore zip snapshot sqlite studio.db" },
  { id: "feedback", section: "backup", keywords: "feedback thumbs export json" },
];

export function SettingsScreen({ focus = "" }: { focus?: string }) {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [providers, setProviders] = useState<ProviderStatus[]>([]);
  const [runtime, setRuntime] = useState<RuntimeStatus | null>(null);
  const [url, setUrl] = useState("");
  const [contextLength, setContextLength] = useState(8192);
  const [gpuLayers, setGpuLayers] = useState(99);
  const [notice, setNotice] = useState<string | null>(null);
  const [voices, setVoices] = useState<{ id: string; label: string; available: boolean; note: string }[]>([]);
  const [mics, setMics] = useState<{ deviceId: string; label: string }[]>([]);
  const [activeSection, setActiveSection] = useState<SettingsSectionId>(
    () => sectionForFocus(focus) ?? "general",
  );
  const [filterQuery, setFilterQuery] = useState("");

  useEffect(() => {
    void (async () => {
      const [nextSettings, nextProviders, nextRuntime] = await Promise.all([
        api.getSettings(),
        api.providerStatus(),
        api.runtimeStatus(),
      ]);
      setSettings(nextSettings);
      setProviders(nextProviders);
      setRuntime(nextRuntime);
      setUrl(nextSettings.llamaServerUrl);
      setContextLength(nextSettings.contextLength);
      setGpuLayers(nextSettings.gpuLayers);
      applyTheme(nextSettings.appearance, nextSettings.themePalette);
      setVoices(await api.listVoices());
      if (navigator.mediaDevices?.enumerateDevices) {
        try {
          if (navigator.mediaDevices.getUserMedia) {
            const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
            stream.getTracks().forEach((track) => track.stop());
          }
          const devices = await navigator.mediaDevices.enumerateDevices();
          setMics(
            devices
              .filter((device) => device.kind === "audioinput")
              .map((device) => ({ deviceId: device.deviceId, label: device.label || "Microphone" })),
          );
          setNotice(null);
        } catch (reason) {
          const detail = reason instanceof Error ? reason.message : "Microphone permission was denied.";
          setNotice(`The microphone list needs permission. ${detail}`);
        }
      }
    })();
    let stop = () => {};
    void onSettingsChanged(() => {
      void api.getSettings().then((next) => {
        setSettings(next);
        setUrl(next.llamaServerUrl);
        setContextLength(next.contextLength);
        setGpuLayers(next.gpuLayers);
        applyTheme(next.appearance, next.themePalette);
      });
    }).then((unlisten) => {
      stop = unlisten;
    });
    return () => stop();
  }, []);

  useEffect(() => {
    if (!focus) return;
    const targetSection = sectionForFocus(focus);
    if (targetSection) {
      setFilterQuery("");
      setActiveSection(targetSection);
    }
    const raf = window.requestAnimationFrame(() => {
      document.querySelector(`[data-setting="${focus}"]`)?.scrollIntoView({ block: "center", behavior: "smooth" });
    });
    return () => window.cancelAnimationFrame(raf);
  }, [focus]);

  const trimmedQuery = filterQuery.trim().toLowerCase();
  const visibleCardIds = useMemo(() => {
    if (trimmedQuery) {
      return new Set(
        SETTINGS_CARD_INDEX.filter((card) =>
          `${card.id} ${card.keywords}`.toLowerCase().includes(trimmedQuery),
        ).map((card) => card.id),
      );
    }
    if (activeSection === "all") {
      return new Set(SETTINGS_CARD_INDEX.map((card) => card.id));
    }
    return new Set(SETTINGS_CARD_INDEX.filter((card) => card.section === activeSection).map((card) => card.id));
  }, [activeSection, trimmedQuery]);

  const matchingSectionIds = useMemo(() => {
    if (!trimmedQuery) return null;
    return new Set(
      SETTINGS_CARD_INDEX.filter((card) => visibleCardIds.has(card.id)).map((card) => card.section),
    );
  }, [trimmedQuery, visibleCardIds]);

  const currentMeta =
    activeSection === "all"
      ? { title: "All Settings", subtitle: "Complete view across every subsection" }
      : SETTINGS_SECTIONS.find((sec) => sec.id === activeSection) ?? SETTINGS_SECTIONS[0];

  if (!settings) {
    return (
      <main className="page">
        <p className="muted">Loading settings…</p>
      </main>
    );
  }

  async function persist(next: AppSettings) {
    const saved = await api.saveSettings(next);
    setSettings(saved);
  }

  async function chooseAppearance(appearance: Appearance) {
    if (!settings) return;
    const next = await api.saveSettings({ ...settings, appearance });
    setSettings(next);
    applyTheme(appearance, next.themePalette);
  }

  async function choosePalette(themePalette: ThemePalette) {
    if (!settings) return;
    const appearance: Appearance = settings.appearance === "light" ? "dark" : settings.appearance;
    const next = await api.saveSettings({ ...settings, appearance, themePalette });
    setSettings(next);
    applyTheme(next.appearance, next.themePalette);
    window.dispatchEvent(new CustomEvent("cllm-theme-changed", { detail: next }));
  }

  async function saveRuntime() {
    if (!settings) return;
    try {
      const next = await api.saveSettings({
        ...settings,
        llamaServerUrl: url.trim(),
        contextLength,
        gpuLayers,
      });
      setSettings(next);
      const status = await api.restartRuntime();
      setRuntime(status);
      setNotice(status.detail);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Could not update the local runtime.");
    }
  }

  async function changeFolder() {
    if (!isTauri()) {
      setNotice("Choose the models folder from the installed Windows app.");
      return;
    }
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked !== "string") return;
    const next = await api.setModelsDir(picked);
    setSettings(next);
    setNotice("Models folder updated. The local server will use it the next time it starts.");
  }

  async function openFolder() {
    if (!settings) return;
    if (!isTauri()) {
      setNotice(settings.modelsDir);
      return;
    }
    const { openPath } = await import("@tauri-apps/plugin-opener");
    await openPath(settings.modelsDir);
  }

  const preview = previewHash();
  if (preview === "plugins-preview") {
    return (
      <main className="page">
        <div className="page-inner">
          <p className="eyebrow">Settings</p>
          <h1>Plugins</h1>
          <PluginsCard settings={settings} onChange={setSettings} />
        </div>
      </main>
    );
  }
  if (preview === "memory-preview") {
    return (
      <main className="page">
        <div className="page-inner">
          <p className="eyebrow">Settings</p>
          <h1>Memory</h1>
          <MemoryCard settings={settings} onChange={setSettings} />
        </div>
      </main>
    );
  }

  const show = (id: string) => visibleCardIds.has(id);
  const showGroupHeading = (section: Exclude<SettingsSectionId, "all">) =>
    activeSection === "all" && !trimmedQuery && SETTINGS_CARD_INDEX.some((c) => c.section === section && show(c.id));

  return (
    <main className="page settings-page">
      <div className="settings-header">
        <div>
          <p className="eyebrow">Settings</p>
          <h1>Settings</h1>
        </div>
        <p className="muted">
          Keys stay in Windows Credential Manager. Chat models live in this app&apos;s folder, not in ComfyUI.
        </p>
      </div>
      <div className="settings-layout">
        <aside className="settings-nav" aria-label="Settings subsections">
          <div className="settings-nav-search">
            <SearchIcon size={14} />
            <input
              type="text"
              aria-label="Filter settings"
              placeholder="Filter settings…"
              value={filterQuery}
              onChange={(event) => setFilterQuery(event.target.value)}
            />
            {filterQuery ? (
              <button
                type="button"
                className="settings-filter-clear"
                aria-label="Clear settings filter"
                onClick={() => setFilterQuery("")}
              >
                ×
              </button>
            ) : null}
          </div>
          <nav className="settings-nav-list">
            {SETTINGS_SECTIONS.map((section) => {
              const isSelected = !trimmedQuery && activeSection === section.id;
              const isMatch = matchingSectionIds?.has(section.id) ?? false;
              const dimmed = Boolean(trimmedQuery && !isMatch);
              return (
                <button
                  key={section.id}
                  type="button"
                  aria-current={isSelected ? "page" : undefined}
                  className={`settings-nav-btn${isSelected ? " active" : ""}${isMatch ? " matched" : ""}${dimmed ? " dimmed" : ""}`}
                  onClick={() => {
                    setFilterQuery("");
                    setActiveSection(section.id);
                  }}
                >
                  <span className="settings-nav-top">
                    <strong>{section.title}</strong>
                    <span className="settings-nav-count">{section.cardCount}</span>
                  </span>
                  <small>{section.subtitle}</small>
                </button>
              );
            })}
          </nav>
          <button
            type="button"
            className={`settings-nav-btn settings-nav-all${!trimmedQuery && activeSection === "all" ? " active" : ""}`}
            aria-current={!trimmedQuery && activeSection === "all" ? "page" : undefined}
            onClick={() => {
              setFilterQuery("");
              setActiveSection("all");
            }}
          >
            <span className="settings-nav-top">
              <strong>All sections</strong>
              <span className="settings-nav-count">{SETTINGS_CARD_INDEX.length}</span>
            </span>
            <small>View every card in one continuous grid</small>
          </button>
        </aside>

        <section className="settings-content" aria-live="polite">
          <div className="settings-section-head">
            <div>
              <h2>
                {trimmedQuery
                  ? `Search results for "${filterQuery.trim()}"`
                  : currentMeta.title}
              </h2>
              <p className="hint">
                {trimmedQuery
                  ? `Showing ${visibleCardIds.size} matching card${visibleCardIds.size === 1 ? "" : "s"} across all subsections.`
                  : currentMeta.subtitle}
              </p>
            </div>
            {notice ? (
              <div className="settings-notice-bar" role="status">
                <span>{notice}</span>
                <button
                  type="button"
                  className="secondary small"
                  onClick={() => setNotice(null)}
                >
                  Dismiss
                </button>
              </div>
            ) : null}
          </div>

          {trimmedQuery && visibleCardIds.size === 0 ? (
            <div className="card settings-card-full">
              <p className="muted">No settings cards match &ldquo;{filterQuery.trim()}&rdquo;.</p>
              <button
                type="button"
                className="secondary"
                onClick={() => setFilterQuery("")}
              >
                Reset filter
              </button>
            </div>
          ) : (
            <div className="settings-cards-grid">
              {showGroupHeading("general") ? (
                <div className="settings-group-heading">
                  <span>General &amp; Voice</span>
                </div>
              ) : null}

              {show("appearance") ? (
                <section className="card" data-setting="appearance">
                  <h2>Appearance &amp; Theme Palettes</h2>
                  <p className="hint">Choose light, dark, or system mode, plus your preferred studio color palette.</p>
                  <div className="choice-row">
                    {(["dark", "light", "system"] as Appearance[]).map((appearance) => (
                      <button
                        key={appearance}
                        type="button"
                        className={settings.appearance === appearance ? "choice on" : "choice"}
                        onClick={() => void chooseAppearance(appearance)}
                      >
                        {appearance[0].toUpperCase() + appearance.slice(1)}
                      </button>
                    ))}
                  </div>
                  <div className="palette-grid" role="group" aria-label="Studio theme palettes">
                    {THEME_PALETTES.map((item) => {
                      const activePalette = normalizePalette(settings.themePalette) === item.id;
                      return (
                        <button
                          key={item.id}
                          type="button"
                          className={activePalette ? "palette-card on" : "palette-card"}
                          onClick={() => void choosePalette(item.id)}
                        >
                          <span className="palette-swatches" aria-hidden="true">
                            {item.swatches.map((hex, i) => (
                              <span key={`${item.id}-${i}`} style={{ background: hex }} />
                            ))}
                          </span>
                          <strong>{item.label}</strong>
                          <small>{item.hint}</small>
                        </button>
                      );
                    })}
                  </div>
                </section>
              ) : null}

              {show("voice") ? (
                <section className="card" data-setting="voice">
                  <h2>Voice &amp; Push-to-Talk</h2>
                  <p className="hint">
                    Speech-to-text uses Whisper on the CPU. Piper speaks on the CPU. Chatterbox uses chatterbox-q8_0.gguf and the GPU when about 3.5 GB is free, otherwise the CPU. Chatterbox stays out of the chat model picker.
                  </p>
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={settings.speakReplies}
                      onChange={(event) => void persist({ ...settings, speakReplies: event.target.checked })}
                    />
                    Speak replies
                  </label>
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={settings.voiceAutoSend}
                      onChange={(event) => void persist({ ...settings, voiceAutoSend: event.target.checked })}
                    />
                    Send the transcript when recording stops
                  </label>
                  <label className="field">
                    Speech-to-text model
                    <PillSelect
                      label="Speech-to-text model"
                      value={settings.sttModel}
                      options={["tiny.en", "base.en", "small.en"].map((model) => ({
                        id: model,
                        label: `${model} (CPU, downloaded on first use)`,
                      }))}
                      onChange={(id) => void persist({ ...settings, sttModel: id })}
                    />
                  </label>
                  <label className="field">
                    Spoken voice
                    <PillSelect
                      label="Spoken voice"
                      value={settings.ttsVoice}
                      options={(voices.length > 0 ? voices : [{ id: settings.ttsVoice, label: settings.ttsVoice, available: true, note: "" }]).map(
                        (voice) => ({
                          id: voice.id,
                          label: voice.available ? voice.label : `${voice.label} — not bundled`,
                          disabled: !voice.available,
                        }),
                      )}
                      onChange={(id) => void persist({ ...settings, ttsVoice: id })}
                    />
                  </label>
                  {voices.find((voice) => voice.id === settings.ttsVoice)?.note ? (
                    <p className="hint">{voices.find((voice) => voice.id === settings.ttsVoice)?.note}</p>
                  ) : null}
                  <label className="field">
                    Microphone
                    <PillSelect
                      label="Microphone"
                      value={settings.micDevice}
                      options={[
                        { id: "", label: "System default" },
                        ...mics.map((mic) => ({ id: mic.deviceId, label: mic.label })),
                      ]}
                      onChange={(id) => void persist({ ...settings, micDevice: id })}
                    />
                  </label>
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={settings.globalPttEnabled !== false}
                      onChange={(event) => void persist({ ...settings, globalPttEnabled: event.target.checked })}
                    />
                    Global push-to-talk hotkey (works while focused in UE 5.8, Blender, or any window)
                  </label>
                  <label className="field">
                    Push-to-talk chord
                    <PillSelect
                      label="Push-to-talk chord"
                      value={settings.globalPttHotkey || "Ctrl+Shift+Space"}
                      options={[
                        { id: "Ctrl+Shift+Space", label: "Ctrl+Shift+Space (Default)" },
                        { id: "Ctrl+Alt+Space", label: "Ctrl+Alt+Space" },
                        { id: "Ctrl+Alt+V", label: "Ctrl+Alt+V" },
                        { id: "Alt+F9", label: "Alt+F9" },
                      ]}
                      onChange={(id) => void persist({ ...settings, globalPttHotkey: id })}
                    />
                  </label>
                </section>
              ) : null}

              {showGroupHeading("runtime") ? (
                <div className="settings-group-heading">
                  <span>Local Runtime &amp; Models</span>
                </div>
              ) : null}

              {show("contextLength") ? (
                <section className="card settings-card-full" data-setting="contextLength">
                  <h2>Local runtime</h2>
                  <p className={runtime?.running ? "status-ok" : "muted"}>{runtime?.detail}</p>
                  <p className="hint">
                    {runtime?.mode === "custom" ? "Custom server" : "Bundled server"} · {runtime?.url}
                    {runtime?.binaryFound && runtime.binaryPath ? ` · ${runtime.binaryPath}` : ""}
                  </p>
                  <div className="settings-inline-fields">
                    <label className="field">
                      Custom server URL
                      <input
                        value={url}
                        placeholder="Leave empty to auto-start the bundled llama-server"
                        onChange={(event) => setUrl(event.target.value)}
                      />
                    </label>
                    <label className="field">
                      Context length
                      <input
                        type="number"
                        min={512}
                        step={256}
                        value={contextLength}
                        onChange={(event) => setContextLength(Number(event.target.value))}
                      />
                    </label>
                    <label className="field">
                      GPU layers
                      <input
                        type="number"
                        min={0}
                        max={999}
                        value={gpuLayers}
                        onChange={(event) => setGpuLayers(Number(event.target.value))}
                      />
                    </label>
                  </div>
                  <p className="hint">
                    This number is only the fallback. Each local model gets its own context from VRAM and file size. A 9B Q4 on 12 GB lands near 32K. Changing a model slider restarts the bundled server.
                  </p>
                  <div className="button-row">
                    <button type="button" className="primary" onClick={() => void saveRuntime()}>
                      Save and restart
                    </button>
                    <button
                      type="button"
                      className="secondary"
                      onClick={() => void api.unloadAll().then(setNotice).catch((reason: unknown) => setNotice(String(reason)))}
                    >
                      Unload all models
                    </button>
                  </div>
                </section>
              ) : null}

              {show("modelsDir") ? (
                <section className="card" data-setting="modelsDir">
                  <h2>Models folder</h2>
                  <p>{settings.modelsDir}</p>
                  <p className="hint">Put GGUF chat models here. This is separate from the ComfyUI models folder.</p>
                  <div className="button-row">
                    <button type="button" className="secondary" onClick={() => void changeFolder()}>
                      Change folder
                    </button>
                    <button type="button" className="secondary" onClick={() => void openFolder()}>
                      Open folder
                    </button>
                  </div>
                </section>
              ) : null}

              {show("extraModelDirs") ? (
                <ExtraFolders settings={settings} onChange={setSettings} onNotice={setNotice} />
              ) : null}

              {show("modelContext") ? <ModelContext onNotice={setNotice} /> : null}

              {showGroupHeading("engines") ? (
                <div className="settings-group-heading">
                  <span>Engines &amp; API Keys</span>
                </div>
              ) : null}

              {show("comfy") ? (
                <section className="card" data-setting="comfy">
                  <h2>ComfyUI</h2>
                  <ComfyCard settings={settings} onChange={setSettings} onNotice={setNotice} />
                </section>
              ) : null}

              {show("ollama") ? (
                <section className="card" data-setting="ollama">
                  <h2>Ollama</h2>
                  <OllamaCard settings={settings} onChange={setSettings} onNotice={setNotice} />
                </section>
              ) : null}

              {show("webSearch") ? <WebSearchCard /> : null}

              {show("providers") ? (
                <section className="card settings-card-full" data-setting="providers">
                  <h2>Providers and keys</h2>
                  <p className="hint">A saved key can be tested. The key itself is never shown again and is not stored in a file.</p>
                  <div className="provider-grid">
                    {PROVIDERS.map((provider) => (
                      <ProviderRow
                        key={provider.id}
                        id={provider.id}
                        label={provider.label}
                        hint={provider.hint}
                        saved={providers.some((item) => item.provider === provider.id && item.saved)}
                        onChanged={async () => setProviders(await api.providerStatus())}
                      />
                    ))}
                  </div>
                </section>
              ) : null}

              {showGroupHeading("rules") ? (
                <div className="settings-group-heading">
                  <span>Rules, Skills &amp; Memory</span>
                </div>
              ) : null}

              {show("orchestration") ? (
                <OrchestrationCard settings={settings} onChange={setSettings} onNotice={setNotice} />
              ) : null}
              {show("rules") ? <RulesSkillsCard onNotice={setNotice} /> : null}
              {show("memory") ? <MemoryCard settings={settings} onChange={setSettings} /> : null}
              {show("plugins") ? <PluginsCard settings={settings} onChange={setSettings} /> : null}

              {showGroupHeading("automation") ? (
                <div className="settings-group-heading">
                  <span>Automation &amp; Permissions</span>
                </div>
              ) : null}

              {show("schedules") ? <SchedulesCard settings={settings} onChange={setSettings} onNotice={setNotice} /> : null}

              {show("desktop") ? (
                <section className="card" data-setting="desktop">
                  <h2>Desktop control</h2>
                  <p className="hint">
                    The Desktop toggle in Chat can see the primary monitor and act one step at a time. Each action asks first. Allow all lasts for that message only.
                  </p>
                  <label className="field">
                    Step cap
                    <input
                      type="number"
                      min={1}
                      max={100}
                      value={settings.desktopStepCap || 25}
                      onChange={(event) => {
                        const cap = Math.min(100, Math.max(1, Number(event.target.value) || 25));
                        void persist({ ...settings, desktopStepCap: cap });
                      }}
                    />
                  </label>
                </section>
              ) : null}

              {show("approvedFolders") ? <ApprovedFolders settings={settings} onChange={setSettings} /> : null}

              {showGroupHeading("backup") ? (
                <div className="settings-group-heading">
                  <span>Backup &amp; Data</span>
                </div>
              ) : null}

              {show("backup") ? <BackupCard onNotice={setNotice} /> : null}

              {show("feedback") ? (
                <section className="card" data-setting="feedback">
                  <h2>Feedback</h2>
                  <p className="hint">Thumbs on an assistant reply are stored on this computer.</p>
                  <button
                    type="button"
                    className="secondary"
                    onClick={() => {
                      void api.exportFeedback().then((json) => {
                        const blob = new Blob([json], { type: "application/json" });
                        const url = URL.createObjectURL(blob);
                        const link = document.createElement("a");
                        link.href = url;
                        link.download = "central-llm-feedback.json";
                        link.click();
                        URL.revokeObjectURL(url);
                        setNotice("Exported feedback.");
                      });
                    }}
                  >
                    Export feedback
                  </button>
                </section>
              ) : null}
            </div>
          )}
        </section>
      </div>
    </main>
  );
}

function BackupCard({ onNotice }: { onNotice: (text: string) => void }) {
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<string | null>(null);

  async function doBackup() {
    setBusy(true);
    setStatus(null);
    try {
      let dest = `central-llm-backup-${new Date().toISOString().slice(0, 10)}.zip`;
      if (isTauri()) {
        const { save } = await import("@tauri-apps/plugin-dialog");
        const picked = await save({
          defaultPath: dest,
          filters: [{ name: "ZIP Backup", extensions: ["zip"] }],
        });
        if (!picked) return;
        dest = picked;
      }
      const summary = await api.createBackup(dest);
      const kb = Math.max(1, Math.round(summary.bytes / 1024));
      const msg = `Backup saved (${summary.fileCount} files, ${kb} KB) to ${summary.path}.`;
      setStatus(msg);
      onNotice(msg);
    } catch (reason) {
      const msg = reason instanceof Error ? reason.message : "Backup failed.";
      setStatus(msg);
      onNotice(msg);
    } finally {
      setBusy(false);
    }
  }

  async function doRestore() {
    setBusy(true);
    setStatus(null);
    try {
      let src = "";
      if (isTauri()) {
        const { open } = await import("@tauri-apps/plugin-dialog");
        const picked = await open({
          multiple: false,
          filters: [{ name: "ZIP Backup", extensions: ["zip"] }],
        });
        if (typeof picked !== "string") return;
        src = picked;
      } else {
        src = "backup.zip";
      }
      if (!window.confirm("Restore this backup? Your current database will be backed up to studio.db.bak automatically before restoring.")) {
        return;
      }
      const result = await api.restoreBackup(src);
      const msg = `Restored backup (${result.restoredWorkflows} workflow files). Rollback saved at ${result.rollbackPath}.`;
      setStatus(msg);
      onNotice(msg);
    } catch (reason) {
      const msg = reason instanceof Error ? reason.message : "Restore failed.";
      setStatus(msg);
      onNotice(msg);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card" data-setting="backup">
      <h2>Backup &amp; restore</h2>
      <p className="hint">
        Creates a validated .zip snapshot of your SQLite database (chats, projects, personas, agents, memory, knowledge base, schedules, settings) plus ComfyUI workflow JSONs. API keys stay in Windows Credential Manager and are never exported.
      </p>
      <div className="button-row">
        <button type="button" className="primary" disabled={busy} onClick={() => void doBackup()}>
          Create backup (.zip)
        </button>
        <button type="button" className="secondary" disabled={busy} onClick={() => void doRestore()}>
          Restore from backup (.zip)
        </button>
      </div>
      {status ? <p className="hint">{status}</p> : null}
    </section>
  );
}

function ComfyCard({
  settings,
  onChange,
  onNotice,
}: {
  settings: AppSettings;
  onChange: (settings: AppSettings) => void;
  onNotice: (text: string) => void;
}) {
  const [status, setStatus] = useState<ComfyStatus | null>(null);
  async function save() {
    const saved = await api.saveSettings(settings);
    onChange(saved);
    const next = await api.comfyStatus();
    setStatus(next);
    onNotice(next.detail);
  }
  async function browse() {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked === "string") onChange({ ...settings, comfyPath: picked });
  }
  return (
    <>
      <p className={status?.connected ? "status-ok" : "muted"}>
        {status?.detail ?? "Uses the ComfyUI Desktop you already installed. This app does not update it."}
      </p>
      <label className="field">
        Host
        <input value={settings.comfyHost} onChange={(event) => onChange({ ...settings, comfyHost: event.target.value })} />
      </label>
      <label className="field">
        Port
        <input
          type="number"
          min={1}
          value={settings.comfyPort}
          onChange={(event) => onChange({ ...settings, comfyPort: Number(event.target.value) })}
        />
      </label>
      <label className="field">
        Install path
        <input value={settings.comfyPath} onChange={(event) => onChange({ ...settings, comfyPath: event.target.value })} />
      </label>
      <p className="hint">
        Default is C:\Users\borna\AppData\Local\Comfy-Desktop\ComfyUI-Installs\ComfyUI\ComfyUI. Usual port is 8188.
        Image, video, and LoRA folders on the Models tab use this install when they are left blank.
      </p>
      <div className="button-row">
        <button type="button" className="primary" onClick={() => void save().catch((reason: unknown) => onNotice(String(reason)))}>
          Check connection
        </button>
        <button type="button" className="secondary" onClick={() => void browse()}>
          Browse
        </button>
      </div>
    </>
  );
}

function OllamaCard({
  settings,
  onChange,
  onNotice,
}: {
  settings: AppSettings;
  onChange: (settings: AppSettings) => void;
  onNotice: (text: string) => void;
}) {
  const [result, setResult] = useState<string | null>(null);
  async function save(next: AppSettings) {
    const saved = await api.saveSettings(next);
    onChange(saved);
  }
  async function test() {
    try {
      const message = await api.testProvider("ollama");
      setResult(message);
      onNotice(message);
    } catch (reason) {
      const message = reason instanceof Error ? reason.message : "Ollama is not running. Start the Ollama app, then try again.";
      setResult(message);
      onNotice(message);
    }
  }
  return (
    <>
      <p className="hint">
        Local Ollama needs no key. The default address is http://127.0.0.1:11434. Cloud models can also
        appear here when you are signed in to the Ollama app, under names that end in :cloud.
      </p>
      <label className="check">
        <input
          type="checkbox"
          checked={settings.ollamaEnabled}
          onChange={(event) => void save({ ...settings, ollamaEnabled: event.target.checked })}
        />
        Use local Ollama
      </label>
      <label className="field">
        Base URL
        <input
          value={settings.ollamaUrl}
          onChange={(event) => onChange({ ...settings, ollamaUrl: event.target.value })}
          onBlur={() => void save(settings)}
        />
      </label>
      <button type="button" className="secondary" onClick={() => void test()}>
        Test connection
      </button>
      {result ? <p className="hint">{result}</p> : null}
      <p className="hint">
        Ollama Cloud uses https://ollama.com. Paste that key in the Ollama Cloud row below. It is stored in
        Windows Credential Manager as OLLAMA_API_KEY and is never written into a file. A direct cloud model
        such as glm-5.3-flash is separate from a :cloud tag on the local app.
      </p>
    </>
  );
}

function ModelContext({ onNotice }: { onNotice: (text: string) => void }) {
  const [models, setModels] = useState<CatalogModel[]>([]);
  useEffect(() => {
    const refresh = () => {
      void api.listModels().then((catalog) =>
        setModels(catalog.filter((model) => model.provider === "local" && model.chatCapable !== false)),
      );
    };
    refresh();
    let stop = () => {};
    void onSettingsChanged(refresh).then((unlisten) => {
      stop = unlisten;
    });
    return () => stop();
  }, []);
  if (models.length === 0) return null;
  return (
    <section className="card settings-card-full" data-setting="modelContext">
      <h2>Context per model</h2>
      <p className="hint">The token pill uses this window. Moving a slider saves it and restarts the local server.</p>
      <div className="model-context-grid">
        {models.map((model) => {
          const steps = contextSteps(model.contextMax || model.contextLimit);
          const index = Math.max(0, steps.indexOf(model.contextLimit));
          const shown = modelDisplayName(model);
          return (
            <label key={model.id} className="field" title={model.name}>
              <span>{shown}</span>
              <span className="hint">
                {formatTokens(model.contextLimit)}
                {model.contextAuto ? ` · auto ${formatTokens(model.contextAuto)}` : ""}
                {model.mmprojPath ? " · vision projector found" : ""}
              </span>
              <input
                type="range"
                min={0}
                max={steps.length - 1}
                step={1}
                value={index}
                onChange={(event) => {
                  const next = steps[Number(event.target.value)] ?? model.contextLimit;
                  void api
                    .setModelContext(model.id, next)
                    .then((updated) => {
                      setModels((list) => list.map((item) => (item.id === updated.id ? { ...updated, displayName: item.displayName } : item)));
                      onNotice(`${shown} is using ${formatTokens(updated.contextLimit)}.`);
                    })
                    .catch((reason: unknown) => onNotice(reason instanceof Error ? reason.message : String(reason)));
                }}
              />
            </label>
          );
        })}
      </div>
    </section>
  );
}

function ExtraFolders({
  settings,
  onChange,
  onNotice,
}: {
  settings: AppSettings;
  onChange: (settings: AppSettings) => void;
  onNotice: (notice: string) => void;
}) {
  async function addFolder() {
    if (!isTauri()) {
      onNotice("Choose extra model folders from the installed Windows app.");
      return;
    }
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked !== "string") return;
    const next = await api.saveSettings({
      ...settings,
      extraModelDirs: [...settings.extraModelDirs, picked],
    });
    onChange(next);
    await api.restartRuntime();
    onNotice("That folder will be scanned in place. Nothing is copied.");
  }

  async function importLu() {
    const found = await api.detectLuFolder();
    if (!found) {
      onNotice("No Locally Uncensored model folder was found. Browse to it instead.");
      return;
    }
    if (settings.extraModelDirs.includes(found)) {
      onNotice("That Locally Uncensored folder is already added.");
      return;
    }
    const next = await api.saveSettings({
      ...settings,
      extraModelDirs: [...settings.extraModelDirs, found],
    });
    onChange(next);
    await api.restartRuntime();
    onNotice(`Added ${found}. Models stay where they are.`);
  }

  async function remove(path: string) {
    const next = await api.saveSettings({
      ...settings,
      extraModelDirs: settings.extraModelDirs.filter((item) => item !== path),
    });
    onChange(next);
    await api.restartRuntime();
  }

  return (
    <section className="card" data-setting="extraModelDirs">
      <h2>More model folders</h2>
      <p className="hint">
        GGUF files in these folders are read where they are. A later version can move them into this app&apos;s folder.
      </p>
      {settings.extraModelDirs.map((path) => (
        <div key={path} className="folder-row">
          <span>{path}</span>
          <button type="button" className="secondary" onClick={() => void remove(path)}>
            Remove
          </button>
        </div>
      ))}
      <div className="button-row">
        <button type="button" className="secondary" onClick={() => void addFolder()}>
          Add folder
        </button>
        <button type="button" className="secondary" onClick={() => void importLu()}>
          Import from Locally Uncensored
        </button>
      </div>
    </section>
  );
}

function WebSearchCard() {
  const [draft, setDraft] = useState("");
  const [saved, setSaved] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  useEffect(() => {
    void api.webSearchStatus().then(setSaved).catch(() => setSaved(false));
  }, []);
  return (
    <section className="card settings-card-full" data-setting="webSearch">
      <h2>Web search</h2>
      <p className="hint">
        Brave Search, with your own key. The free plan is enough to try it. The key stays in Windows Credential Manager.
      </p>
      <p className={saved ? "status-ok" : "hint"}>{saved ? "Brave key saved" : "No Brave key saved"}</p>
      <input
        type="password"
        autoComplete="off"
        placeholder="Paste a Brave Search key"
        aria-label="Brave Search API key"
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
      />
      <div className="button-row">
        <button
          type="button"
          className="secondary"
          onClick={() =>
            void api.saveWebSearchKey(draft).then(() => {
              setDraft("");
              setSaved(true);
              setStatus("Saved in Windows Credential Manager.");
            }).catch((reason: unknown) => setStatus(reason instanceof Error ? reason.message : "Could not save that key."))
          }
        >
          Save
        </button>
        <button
          type="button"
          className="secondary"
          onClick={() =>
            void api.testWebSearch().then(setStatus).catch((reason: unknown) => setStatus(reason instanceof Error ? reason.message : "Search failed."))
          }
        >
          Test
        </button>
        <button
          type="button"
          className="secondary"
          disabled={!saved}
          onClick={() => void api.clearWebSearchKey().then(() => { setSaved(false); setStatus("Key removed."); })}
        >
          Remove
        </button>
      </div>
      {status ? <p className="hint">{status}</p> : null}
    </section>
  );
}

function ApprovedFolders({
  settings,
  onChange,
}: {
  settings: AppSettings;
  onChange: (settings: AppSettings) => void;
}) {
  async function addFolder() {
    if (!isTauri()) return;
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked !== "string") return;
    onChange(await api.saveSettings({ ...settings, approvedFolders: [...settings.approvedFolders, picked] }));
  }
  return (
    <section className="card" data-setting="approvedFolders">
      <h2>Folders the Files tool may read</h2>
      <p className="hint">The Files tool stays off until you turn it on in a chat, and it can only read these folders.</p>
      {settings.approvedFolders.map((path) => (
        <div key={path} className="folder-row">
          <span>{path}</span>
          <button
            type="button"
            className="secondary"
            onClick={() =>
              void api
                .saveSettings({ ...settings, approvedFolders: settings.approvedFolders.filter((item) => item !== path) })
                .then(onChange)
            }
          >
            Remove
          </button>
        </div>
      ))}
      <button type="button" className="secondary" onClick={() => void addFolder()}>
        Approve a folder
      </button>
    </section>
  );
}

function ProviderRow({
  id,
  label,
  hint,
  saved,
  onChanged,
}: {
  id: ProviderId;
  label: string;
  hint: string;
  saved: boolean;
  onChanged: () => Promise<void>;
}) {
  const [draft, setDraft] = useState("");
  const [status, setStatus] = useState<string | null>(null);
  const [bad, setBad] = useState(false);

  async function run(action: () => Promise<unknown>, ok: string) {
    try {
      const result = await action();
      setBad(false);
      setStatus(typeof result === "string" ? result : ok);
      await onChanged();
    } catch (reason) {
      setBad(true);
      setStatus(reason instanceof Error ? reason.message : "That did not work.");
    }
  }

  return (
    <div className="provider-card">
      <h3>
        {label} <span className="hint">{hint}</span>
      </h3>
      <p className={saved ? "status-ok" : "hint"}>{saved ? "Saved in Windows Credential Manager" : "No key saved"}</p>
      <input
        type="password"
        autoComplete="off"
        placeholder="Paste a new key"
        aria-label={`${label} API key`}
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
      />
      <div className="provider-actions">
        <button
          type="button"
          className="secondary"
          onClick={() =>
            void run(async () => {
              await api.saveProviderKey(id, draft);
              setDraft("");
            }, "Saved in Windows Credential Manager.")
          }
        >
          Save
        </button>
        <button type="button" className="secondary" onClick={() => void run(() => api.testProvider(id, draft || undefined), "Connected.")}>
          Test connection
        </button>
        <button
          type="button"
          className="secondary"
          disabled={!saved}
          onClick={() => void run(() => api.clearProviderKey(id), "Key removed.")}
        >
          Remove
        </button>
      </div>
      {status ? <p className={bad ? "status-bad" : "hint"}>{status}</p> : null}
    </div>
  );
}
