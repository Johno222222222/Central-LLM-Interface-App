import { useEffect, useState } from "react";
import { api, onAppNavigate, onSettingsChanged } from "./api";
import { applyTheme } from "./theme";
import { ChatScreen } from "./screens/ChatScreen";
import { CreateScreen } from "./screens/CreateScreen";
import { ModelsScreen } from "./screens/ModelsScreen";
import { BenchmarkScreen } from "./screens/BenchmarkScreen";
import { SettingsScreen } from "./screens/SettingsScreen";
import { DesktopBanner } from "./components/DesktopApproval";
import { NAV, type ScreenId } from "./types";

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
  useEffect(() => {
    void api.setUiState(screen, focus);
  }, [screen, focus]);
  useEffect(() => {
    const onHash = () => setScreen(screenFromHash());
    const onLocalNav = (event: Event) => {
      const detail = (event as CustomEvent<{ tab?: ScreenId; focus?: string }>).detail;
      if (detail?.tab) setScreen(detail.tab);
      if (typeof detail?.focus === "string") setFocus(detail.focus);
    };
    window.addEventListener("hashchange", onHash);
    window.addEventListener("cllm-navigate", onLocalNav);
    return () => {
      window.removeEventListener("hashchange", onHash);
      window.removeEventListener("cllm-navigate", onLocalNav);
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
      void api.getSettings().then((settings) => applyTheme(settings.appearance));
    }).then((unlisten) => {
      stopSettings = unlisten;
    });
    return () => {
      stop();
      stopSettings();
    };
  }, []);
  return (
    <div className="app">
      <header className="topnav">
        <div className="brand">
          <span className="mark" aria-hidden="true" />
          <strong>Central LLM Interface</strong>
        </div>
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
      </header>
      <div className="screen">
        <div hidden={screen !== "chat"}>
          <ChatScreen active={screen === "chat"} />
        </div>
        <div hidden={screen !== "create"}>
          <CreateScreen />
        </div>
        <div hidden={screen !== "benchmark"}>
          <BenchmarkScreen />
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
