import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ClipboardEvent, type Dispatch, type DragEvent, type PointerEvent, type RefObject, type SetStateAction, type WheelEvent } from "react";
import { api, isTauri, onDesktopSession, onGlobalPttToggle, onSettingsChanged, subscribe } from "../api";
import { AgentMenu } from "../components/AgentMenu";
import { ContextLimitModal } from "../components/ContextLimitModal";
import { DESKTOP_PREVIEW_SHOT, DesktopApproval, DesktopBanner } from "../components/DesktopApproval";
import { ArrowDownIcon, ChatIcon, CodeIcon, DesktopIcon, MicIcon, OrchestratorIcon, PaperclipIcon, PlanIcon, PlusIcon, SlidersIcon, VolumeIcon } from "../components/Icons";
import { KnowledgeMenu } from "../components/KnowledgeMenu";
import { PersonaMenu } from "../components/PersonaMenu";
import { contextSteps, mediaUrlForPath, MessageView } from "../components/MessageView";
import { ProjectSidebar } from "../components/ProjectSidebar";
import { ToolsMenu } from "../components/ToolsMenu";
import { CodePanel } from "../components/CodePanel";
import { ModelPicker } from "../components/ModelPicker";
import { PillSelect } from "../components/PillSelect";
import { SamplingPopover } from "../components/SamplingPopover";
import { computeSlashSuggestions, SlashCommandMenu, type SlashSuggestion } from "../components/SlashCommandMenu";
import { distanceFromBottom, NEAR_BOTTOM_PX, resolveScrollState } from "../lib/autoScroll";
import { askDelete, deleteAfterYes } from "../lib/confirm";
import {
  isVisionModel,
  modelDisplayName,
  pickLargestVisionModel,
  resolveAutoLocalModel,
  speedMapFromBenchmarks,
} from "../lib/modelCatalog";
import { usePopoverDismiss } from "../lib/usePopoverDismiss";
import { previewHash, previewSearch } from "../lib/studioPreview";
import { assistantErrorText, chatPickerModels, cycleEffort, dequeueApproval, effortLabel, enqueueApproval, estimateTokens, formatContext } from "../lib/chatText";
import { encodeWav, wavBase64 } from "../lib/wav";
import type { AgentProfile, AppSettings, Attachment, BenchBoard, BenchResult, CatalogModel, Chat, ChatMessage, ChatSearchHit, ChatSummary, ContextLimitNotice, Project, ProviderId, SkillSummary } from "../types";

export function ChatScreen({ active = true }: { active?: boolean } = {}) {
  const [chats, setChats] = useState<ChatSummary[]>([]);
  const [projects, setProjects] = useState<Project[]>([]);
  const [agents, setAgents] = useState<AgentProfile[]>([]);
  const [skills, setSkills] = useState<SkillSummary[]>([]);
  const [slashIndex, setSlashIndex] = useState(0);
  const [activeProjectId, setActiveProjectId] = useState("");
  const [chat, setChat] = useState<Chat | null>(null);
  const [models, setModels] = useState<CatalogModel[]>([]);
  const [draft, setDraft] = useState("");
  const [pending, setPending] = useState<Attachment[]>([]);
  const [dragging, setDragging] = useState(false);
  const activeRef = useRef(active);
  const [lightbox, setLightbox] = useState<{ src: string; name: string } | null>(null);
  const [streamingId, setStreamingId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [smartContextNote, setSmartContextNote] = useState<string | null>(null);
  const [contextLimitNotice, setContextLimitNotice] = useState<ContextLimitNotice | null>(null);
  const [contextActionBusy, setContextActionBusy] = useState(false);
  const [sampling, setSampling] = useState(false);
  const [studioOpen, setStudioOpen] = useState(false);
  const [codePanelRevision, setCodePanelRevision] = useState(0);
  const reviewRestoreRef = useRef<{
    chatId: string;
    messageId: string;
    prevProvider: ProviderId;
    prevModelId: string;
    prevPlan: boolean;
  } | null>(null);
  const [benchBoard, setBenchBoard] = useState<BenchBoard>({ winners: [], summaries: [] });
  const [benchResults, setBenchResults] = useState<BenchResult[]>([]);
  const [pendingApprovals, setPendingApprovals] = useState<string[]>([]);
  const pendingApproval = pendingApprovals[0] ?? null;
  const [chatQuery, setChatQuery] = useState(() => (previewHash() === "chat-bar" ? "salmon" : ""));
  const [chatHits, setChatHits] = useState<ChatSearchHit[]>(() => (previewHash() === "chat-bar" ? previewSearch : []));
  const [editingId, setEditingId] = useState<string | null>(null);
  const [listening, setListening] = useState(false);
  const [micLevel, setMicLevel] = useState(0);
  const [speaking, setSpeaking] = useState(false);
  const recorder = useRef<MediaRecorder | null>(null);
  const listenTimer = useRef<number | null>(null);
  const micCancel = useRef(false);
  const micDownAt = useRef(0);
  const micStream = useRef<MediaStream | null>(null);
  const meterStop = useRef<(() => void) | null>(null);
  const [voices, setVoices] = useState<{ id: string; label: string; available: boolean; note: string }[]>([]);
  const audio = useRef<HTMLAudioElement | null>(null);
  const spoken = useRef("");
  const speakOn = useRef(false);
  const stopSpeech = useRef(false);
  const [appSettings, setAppSettings] = useState<AppSettings | null>(null);
  const desktopPreview = !isTauri() && window.location.hash === "#desktop-preview";
  const [desktopActive, setDesktopActive] = useState(desktopPreview);
  const buffers = useRef(new Map<string, { text: string; thinking: string }>());
  const fileRef = useRef<HTMLInputElement>(null);
  const samplingBtnRef = useRef<HTMLButtonElement>(null);
  const studioBtnRef = useRef<HTMLButtonElement>(null);
  const studioPopRef = useRef<HTMLDivElement>(null);
  usePopoverDismiss([studioBtnRef, studioPopRef], studioOpen, () => setStudioOpen(false));
  const chatId = chat?.id;
  const chatRef = useRef(chat);
  chatRef.current = chat;
  const modelsRef = useRef(models);
  modelsRef.current = models;
  const now = useTicker(Boolean(streamingId));
  const messagesRef = useRef<HTMLDivElement | null>(null);
  const messagesStackRef = useRef<HTMLDivElement | null>(null);
  const autoScrollRef = useRef(true);
  const programmaticScrollRef = useRef(false);
  const smoothTimerRef = useRef<number | null>(null);
  const lastScrollTopRef = useRef(0);
  const [showScrollToBottom, setShowScrollToBottom] = useState(false);

  const scrollToBottom = useCallback((behavior: ScrollBehavior = "auto") => {
    if (smoothTimerRef.current !== null) {
      window.clearTimeout(smoothTimerRef.current);
      smoothTimerRef.current = null;
    }
    autoScrollRef.current = true;
    setShowScrollToBottom(false);
    const el = messagesRef.current;
    if (!el) return;
    programmaticScrollRef.current = true;
    if (behavior === "smooth" && typeof el.scrollTo === "function") {
      el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
      smoothTimerRef.current = window.setTimeout(() => {
        programmaticScrollRef.current = false;
        smoothTimerRef.current = null;
        if (messagesRef.current) {
          lastScrollTopRef.current = messagesRef.current.scrollTop;
        }
      }, 500);
      return;
    }
    el.scrollTop = el.scrollHeight;
    lastScrollTopRef.current = el.scrollTop;
    requestAnimationFrame(() => {
      programmaticScrollRef.current = false;
    });
  }, []);

  function handleMessagesWheel(event: WheelEvent<HTMLDivElement>) {
    if (event.deltaY >= 0) return;
    if (smoothTimerRef.current !== null) {
      window.clearTimeout(smoothTimerRef.current);
      smoothTimerRef.current = null;
    }
    programmaticScrollRef.current = false;
    autoScrollRef.current = false;
    const el = messagesRef.current;
    if (el && distanceFromBottom(el) > NEAR_BOTTOM_PX) {
      setShowScrollToBottom(true);
    }
  }

  function handleMessagesScroll() {
    const el = messagesRef.current;
    if (!el) return;
    const next = resolveScrollState({
      scrollTop: el.scrollTop,
      scrollHeight: el.scrollHeight,
      clientHeight: el.clientHeight,
      autoScroll: autoScrollRef.current,
      programmatic: programmaticScrollRef.current,
      lastScrollTop: lastScrollTopRef.current,
    });
    autoScrollRef.current = next.autoScroll;
    setShowScrollToBottom(next.showButton);
    lastScrollTopRef.current = el.scrollTop;
  }

  useEffect(() => {
    const stack = messagesStackRef.current;
    const viewport = messagesRef.current;
    if (!stack || !viewport || typeof ResizeObserver === "undefined") {
      return () => {
        if (smoothTimerRef.current !== null) {
          window.clearTimeout(smoothTimerRef.current);
          smoothTimerRef.current = null;
        }
      };
    }
    const observer = new ResizeObserver(() => {
      if (autoScrollRef.current) {
        scrollToBottom("auto");
      } else if (messagesRef.current) {
        setShowScrollToBottom(distanceFromBottom(messagesRef.current) > NEAR_BOTTOM_PX);
      }
    });
    observer.observe(stack);
    observer.observe(viewport);
    return () => {
      observer.disconnect();
      if (smoothTimerRef.current !== null) {
        window.clearTimeout(smoothTimerRef.current);
        smoothTimerRef.current = null;
      }
    };
  }, [scrollToBottom]);

  useLayoutEffect(() => {
    autoScrollRef.current = true;
    setShowScrollToBottom(false);
    scrollToBottom("auto");
  }, [chatId, scrollToBottom]);

  useEffect(() => {
    if (autoScrollRef.current) {
      scrollToBottom("auto");
    }
  }, [chat?.messages.length, streamingId, scrollToBottom]);

  useEffect(() => {
    let alive = true;
    let stop = () => {};
    void subscribe({
      onDelta: (event) => {
        const current = buffers.current.get(event.messageId) ?? { text: "", thinking: "" };
        current.text += event.text;
        current.thinking += event.thinking;
        buffers.current.set(event.messageId, current);
        for (const sentence of takeSentences(spoken, current.text, false)) sayRef.current(sentence);
        setChat((existing) => {
          const painted = paint(existing, event.messageId, buffers.current);
          if (!painted || !event.thinking) return painted;
          return {
            ...painted,
            messages: painted.messages.map((message) =>
              message.id === event.messageId && !message.thinkingStartedAt
                ? { ...message, thinkingStartedAt: new Date().toISOString() }
                : message,
            ),
          };
        });
      },
      onToolStep: (event) => {
        setChat((existing) => {
          if (!existing || existing.id !== event.chatId) return existing;
          return {
            ...existing,
            messages: existing.messages.map((message) => {
              if (message.id !== event.messageId) return message;
              const steps = message.toolSteps ?? [];
              const index = steps.findIndex((step) => step.id === event.step.id);
              const toolSteps = index === -1 ? [...steps, event.step] : steps.map((step, i) => (i === index ? event.step : step));
              return { ...message, toolSteps };
            }),
          };
        });
        if (
          event.step.status === "done" &&
          (event.step.name === "code_edit" ||
            event.step.name === "code_patch" ||
            event.step.name === "run_comfy_workflow")
        ) {
          setCodePanelRevision((n) => n + 1);
        }
        setPendingApprovals((queue) => {
          let next = queue;
          if (event.step.status === "approval") {
            next = enqueueApproval(next, event.step.id);
          } else {
            next = dequeueApproval(next, event.step.id);
          }
          for (const child of event.step.children ?? []) {
            if (child.status === "approval") {
              next = enqueueApproval(next, child.id);
            } else {
              next = dequeueApproval(next, child.id);
            }
          }
          return next;
        });
      },
      onApproval: (event) => {
        setPendingApprovals((queue) => enqueueApproval(queue, event.callId));
      },
      onStreamReset: (event) => {
        buffers.current.set(event.messageId, { text: "", thinking: "" });
        setSmartContextNote(event.note);
        setChat((existing) => {
          if (!existing || existing.id !== event.chatId) return existing;
          return {
            ...existing,
            contextLimit: event.contextLimit,
            messages: existing.messages.map((message) =>
              message.id === event.messageId
                ? { ...message, content: "", thinking: undefined }
                : message,
            ),
          };
        });
      },
      onSmartContextUpgrade: (event) => {
        setSmartContextNote(event.note);
        setChat((existing) =>
          existing && existing.id === event.chatId
            ? { ...existing, contextLimit: event.nextContext }
            : existing,
        );
        void api.listModels().then(setModels).catch(() => undefined);
      },
      onContextLimitReached: (event) => {
        setContextLimitNotice(event);
      },
      onDone: (event) => {
        setStreamingId((id) => (id === event.messageId ? null : id));
        setPendingApprovals([]);
        setChat((existing) => {
          if (!existing || existing.id !== event.chatId) return existing;
          const painted = paint(existing, event.messageId, buffers.current) ?? existing;
          return {
            ...painted,
            title: event.title || painted.title,
            contextUsed: event.contextUsed,
            contextLimit: event.contextLimit,
            messages: painted.messages.map((message) =>
              message.id === event.messageId
                ? {
                    ...message,
                    content: assistantErrorText(event.text?.trim() ? event.text : message.content, event.status || "", event.error),
                    status: event.status || (event.cancelled ? "stopped" : "done"),
                    stopReason: event.stopReason || "",
                    finishedAt: event.finishedAt || new Date().toISOString(),
                    thinkingStartedAt: event.thinkingStartedAt || message.thinkingStartedAt,
                    thinkingFinishedAt: event.thinkingFinishedAt || message.thinkingFinishedAt,
                    ttftMs: event.ttftMs ?? message.ttftMs,
                    genTps: event.genTps ?? message.genTps,
                  }
                : message,
            ),
          };
        });
        setChats((list) =>
          list.map((item) =>
            item.id === event.chatId
              ? { ...item, title: event.title || item.title, contextUsed: event.contextUsed, contextLimit: event.contextLimit }
              : item,
          ),
        );
        if (event.status === "error" && event.error) {
          setError(event.error.split("\n\n<details-log>\n")[0] ?? event.error);
        }
        const finished = buffers.current.get(event.messageId)?.text ?? "";
        for (const sentence of takeSentences(spoken, finished, true)) sayRef.current(sentence);
        const restore = reviewRestoreRef.current;
        if (restore && restore.messageId === event.messageId) {
          reviewRestoreRef.current = null;
          void (async () => {
            try {
              const live = chatRef.current;
              let nextChat = live && live.id === restore.chatId ? live : null;
              let restoredProvider = nextChat?.provider ?? restore.prevProvider;
              let restoredModelId = nextChat?.modelId ?? restore.prevModelId;
              let restoredLimit = nextChat?.contextLimit;
              let restoredSettings = nextChat?.settings;
              if (nextChat && nextChat.settings.plan !== restore.prevPlan) {
                restoredSettings = { ...nextChat.settings, plan: restore.prevPlan };
                await api.updateChatSettings(restore.chatId, restoredSettings);
              }
              if (
                restore.prevModelId &&
                (restore.prevModelId !== nextChat?.modelId || restore.prevProvider !== nextChat?.provider)
              ) {
                const updated = await api.updateChatModel(
                  restore.chatId,
                  restore.prevProvider,
                  restore.prevModelId,
                );
                restoredProvider = updated.provider;
                restoredModelId = updated.modelId;
                restoredLimit = updated.contextLimit;
                restoredSettings = updated.settings;
              }
              setChat((current) => {
                if (!current || current.id !== restore.chatId) return current;
                return {
                  ...current,
                  provider: restoredProvider,
                  modelId: restoredModelId,
                  contextLimit: restoredLimit ?? current.contextLimit,
                  settings: restoredSettings ?? { ...current.settings, plan: restore.prevPlan },
                };
              });
              setChats((list) =>
                list.map((item) =>
                  item.id === restore.chatId
                    ? { ...item, provider: restoredProvider, modelId: restoredModelId }
                    : item,
                ),
              );
              setSmartContextNote("Audit complete — restored previous model and mode.");
            } catch {
              // ignore non-critical restore failure
            }
          })();
        }
      },
    }).then((unlisten) => {
      if (!alive) unlisten();
      else stop = unlisten;
    });
    return () => {
      alive = false;
      stop();
    };
  }, []);

  useEffect(() => {
    let stop = () => {};
    void onDesktopSession(setDesktopActive).then((unlisten) => {
      stop = unlisten;
    });
    let stopPtt = () => {};
    void onGlobalPttToggle(() => {
      pttToggleRef.current();
    }).then((unlisten) => {
      stopPtt = unlisten;
    });
    return () => {
      stop();
      stopPtt();
    };
  }, []);

  useEffect(() => {
    if (!desktopPreview || !chat) return;
    setChat((existing) => {
      if (!existing || existing.messages.some((message) => message.id === "desktop-preview")) return existing;
      return {
        ...existing,
        settings: { ...existing.settings, desktop: true },
        messages: [
          ...existing.messages,
          {
            id: "desktop-preview",
            role: "assistant",
            content: "Looking at the screen.",
            attachments: [],
            createdAt: new Date().toISOString(),
            toolSteps: [
              {
                id: "desktop-preview",
                name: "desktop",
                arguments: 'Click "Save" at (812, 440)',
                status: "approval",
                preview: DESKTOP_PREVIEW_SHOT,
              },
            ],
          },
        ],
      };
    });
    setPendingApprovals((queue) => enqueueApproval(queue, "desktop-preview"));
  }, [desktopPreview, chat]);

  useEffect(() => {
    let stop = () => {};
    void onSettingsChanged(() => {
      if (chatId) void api.getChat(chatId).then(setChat).catch(() => undefined);
      void api.listChats().then(setChats).catch(() => undefined);
      void api.listProjects().then(setProjects).catch(() => undefined);
      void api.listModels().then(setModels).catch(() => undefined);
      void api.listAgents().then(setAgents).catch(() => undefined);
      void api.listDiscoveredSkills().then(setSkills).catch(() => undefined);
      void api.getSettings().then(setAppSettings).catch(() => undefined);
    }).then((unlisten) => {
      stop = unlisten;
    });
    return () => stop();
  }, [chatId]);

  useEffect(() => {
    if (!lightbox) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setLightbox(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [lightbox]);

  useEffect(() => {
    activeRef.current = active;
    if (!active) setDragging(false);
  }, [active]);

  useEffect(() => {
    if (!isTauri()) return;
    let alive = true;
    let stop = () => {};
    void import("@tauri-apps/api/webview")
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((event) => {
          if (!alive || !activeRef.current) return;
          if (event.payload.type === "over") {
            setDragging(true);
          } else if (event.payload.type === "leave") {
            setDragging(false);
          } else if (event.payload.type === "drop") {
            setDragging(false);
            const imagePaths = event.payload.paths.filter((p) =>
              /\.(png|jpe?g|gif|webp)$/i.test(p),
            );
            for (const path of imagePaths) {
              void api
                .stageAttachment(path)
                .then((staged) => {
                  setPending((files) => [...files, staged]);
                  void ensureVisionModelForImage();
                })
                .catch((reason: unknown) => setError(messageOf(reason)));
            }
          }
        }),
      )
      .then((unlisten) => {
        if (!alive) unlisten();
        else stop = unlisten;
      })
      .catch(() => undefined);
    return () => {
      alive = false;
      stop();
    };
  }, []);

  useEffect(() => {
    void (async () => {
      const [list, catalog, projectList, board, benches, agentList, skillList] = await Promise.all([
        api.listChats(),
        api.listModels(),
        api.listProjects(),
        api.benchmarkBoard().catch(() => ({ winners: [], summaries: [] })),
        api.listBenchmarkResults().catch(() => []),
        api.listAgents().catch(() => []),
        api.listDiscoveredSkills().catch(() => []),
      ]);
      setChats(list);
      setModels(catalog);
      setProjects(projectList);
      setBenchBoard(board);
      setBenchResults(benches);
      setAgents(agentList);
      setSkills(skillList);
      if (list[0]) setChat(await api.getChat(list[0].id));
      const settings = await api.getSettings();
      setAppSettings(settings);
      speakOn.current = settings.speakReplies;
      setVoices(await api.listVoices());
    })().catch((reason: unknown) => setError(messageOf(reason)));
  }, []);

  async function refreshProjects() {
    const [nextProjects, nextChats] = await Promise.all([api.listProjects(), api.listChats()]);
    setProjects(nextProjects);
    setChats(nextChats);
    if (chatId) {
      void api.getChat(chatId).then(setChat).catch(() => undefined);
    }
  }

  async function openChat(id: string) {
    setError(null);
    setChat(await api.getChat(id));
  }

  async function newChat() {
    let provider: ProviderId = chat?.provider ?? "local";
    let modelId = chat?.modelId || chatPickerModels(models).find((model) => model.provider === "local")?.id || "";
    if (appSettings?.defaultOrchestratorMode && appSettings.orchestratorModelId) {
      const matched = models.find((m) => m.id === appSettings.orchestratorModelId);
      modelId = matched?.id ?? appSettings.orchestratorModelId;
      provider = (matched?.provider ?? (appSettings.orchestratorProvider as ProviderId) ?? provider) || "local";
    }
    const created = await api.createChat(provider, modelId, activeProjectId || undefined);
    setChats((list) => [created, ...list.filter((item) => item.id !== created.id)]);
    setChat(created);
    setDraft("");
    setPending([]);
  }

  async function removeChat(id: string) {
    const removed = await deleteAfterYes(askDelete("Delete this chat?"), async () => {
      await api.deleteChat(id);
    });
    if (!removed) return;
    const list = chats.filter((item) => item.id !== id);
    setChats(list);
    if (chatId === id) setChat(list[0] ? await api.getChat(list[0].id) : null);
  }

  async function chooseModel(model: CatalogModel) {
    if (!chat) {
      const created = await api.createChat(model.provider, model.id);
      setChat(created);
      setChats((list) => [created, ...list]);
      return;
    }
    const next = await api.updateChatModel(chat.id, model.provider, model.id);
    setChat(next);
    setChats((list) => list.map((item) => (item.id === next.id ? next : item)));
  }

  async function saveSettings(next: Chat["settings"]) {
    if (!chat) return;
    setChat({ ...chat, settings: next });
    await api.updateChatSettings(chat.id, next);
  }

  async function switchChatToConfiguredModel(
    targetChat: Chat,
    configuredModelId: string | undefined,
    roleLabel: string,
  ): Promise<Chat> {
    const wanted = (configuredModelId ?? "").trim();
    if (!wanted) return targetChat;
    const found = modelsRef.current.find((m) => m.id === wanted);
    if (!found) return targetChat;
    if (found.id === targetChat.modelId && found.provider === targetChat.provider) {
      return targetChat;
    }
    try {
      const updated = await api.updateChatModel(targetChat.id, found.provider, found.id);
      chatRef.current = updated;
      setChat(updated);
      setChats((list) => list.map((item) => (item.id === updated.id ? updated : item)));
      setSmartContextNote(`Handed off to ${modelDisplayName(found, true)} (${roleLabel}).`);
      return updated;
    } catch {
      return targetChat;
    }
  }

  async function ensureVisionModelForImage(targetChat?: Chat | null): Promise<Chat | null> {
    const activeChat = targetChat ?? chatRef.current;
    if (!activeChat) return null;
    const catalog = modelsRef.current;
    const currentModel =
      catalog.find((m) => m.id === activeChat.modelId && m.provider === activeChat.provider) ??
      catalog.find((m) => m.id === activeChat.modelId);
    if (isVisionModel(currentModel)) {
      return activeChat;
    }
    const biggest = pickLargestVisionModel(catalog);
    if (!biggest) {
      setSmartContextNote("No vision model installed yet — download or enable a Vision model in Models to inspect images.");
      return activeChat;
    }
    if (biggest.id === activeChat.modelId && biggest.provider === activeChat.provider) {
      return activeChat;
    }
    try {
      const updated = await api.updateChatModel(activeChat.id, biggest.provider, biggest.id);
      chatRef.current = updated;
      setChat(updated);
      setChats((list) => list.map((item) => (item.id === updated.id ? updated : item)));
      setSmartContextNote(
        `Auto-switched to ${modelDisplayName(biggest, true)} (largest vision model) to inspect your image.`,
      );
      return updated;
    } catch {
      return activeChat;
    }
  }

  async function applyAutoRouteIfEnabled(
    targetChat: Chat,
    hasImages: boolean,
    codeMode: boolean,
    planMode: boolean,
  ) {
    if (!targetChat.settings.autoRoute) return targetChat;
    const speeds = speedMapFromBenchmarks(benchResults);
    const chosen = resolveAutoLocalModel(models, benchBoard.winners, speeds, {
      hasImages,
      codeMode,
      planMode,
    });
    if (!chosen || (chosen.id === targetChat.modelId && chosen.provider === targetChat.provider)) {
      return targetChat;
    }
    const updated = await api.updateChatModel(targetChat.id, chosen.provider, chosen.id);
    setChat(updated);
    setChats((list) => list.map((item) => (item.id === updated.id ? updated : item)));
    return updated;
  }

  async function toggleAutoRoute(enabled: boolean) {
    if (!chat) return;
    const nextSettings = { ...chat.settings, autoRoute: enabled };
    await saveSettings(nextSettings);
    if (enabled) {
      const hasImages = pending.length > 0 || chat.messages.some((m) => m.attachments.length > 0);
      await applyAutoRouteIfEnabled(
        { ...chat, settings: nextSettings },
        hasImages,
        nextSettings.code,
        Boolean(nextSettings.plan),
      );
    }
  }

  async function applyCodeBlockToFile(path: string, content: string) {
    if (!chat) return;
    try {
      const msg = await api.proposeCodeBlockApply(chat.id, path, content);
      setCodePanelRevision((n) => n + 1);
      setSmartContextNote(msg.split("\n")[0] ?? `Staged diff for ${path}.`);
    } catch (reason) {
      setError(messageOf(reason));
    }
  }

  function setActiveMode(mode: "chat" | "plan" | "code" | "desktop" | "orchestrator") {
    if (!chat) return;
    const isOrch = mode === "orchestrator";
    const nextSettings = {
      ...chat.settings,
      plan: mode === "plan",
      orchestrator: isOrch,
      code: mode === "code" ? true : mode === "chat" || isOrch ? false : chat.settings.code,
      desktop: mode === "desktop",
      tools: isOrch
        ? {
            ...chat.settings.tools,
            webSearch: true,
            webFetch: true,
            files: true,
            shell: true,
            desktopControl: true,
            comfy: true,
            engine: true,
            mcp: true,
            app: true,
          }
        : mode === "desktop"
          ? { ...chat.settings.tools, desktopControl: true }
          : chat.settings.tools,
    };
    void saveSettings(nextSettings).then(async () => {
      let currentChat: Chat = { ...chat, settings: nextSettings };
      if (isOrch && appSettings?.orchestratorModelId) {
        currentChat = await switchChatToConfiguredModel(currentChat, appSettings.orchestratorModelId, "Orchestrator");
      } else if (mode === "plan" && appSettings?.plannerModelId && !chat.settings.orchestrator) {
        currentChat = await switchChatToConfiguredModel(currentChat, appSettings.plannerModelId, "Planner");
      }
      if (nextSettings.autoRoute && !isOrch) {
        const hasImages = pending.length > 0 || currentChat.messages.some((m) => m.attachments.length > 0);
        void applyAutoRouteIfEnabled(
          currentChat,
          hasImages,
          nextSettings.code,
          Boolean(nextSettings.plan),
        );
      }
    });
  }

  async function sendText(rawText: string, overrideChat?: Chat) {
    let activeChat = overrideChat ?? chatRef.current;
    if (!activeChat || streamingId) return;
    setError(null);
    let text = rawText;
    const trimmed = text.trim();
    let isReviewTurn = false;
    let reviewSnapshot: { prevProvider: ProviderId; prevModelId: string; prevPlan: boolean } | null = null;

    if (/^\/unload(?:\s|$)/i.test(trimmed)) {
      setDraft("");
      try {
        const msg = await api.unloadAll();
        setSmartContextNote(msg || "Unloaded local models and freed GPU VRAM.");
      } catch (reason) {
        setError(messageOf(reason));
      }
      return;
    }

    if (/^\/compact(?:\s|$)/i.test(trimmed)) {
      setDraft("");
      await handleSummarizeContinue(false);
      return;
    }

    if (/^\/night(?:\s|$)/i.test(trimmed)) {
      const goal = trimmed.replace(/^\/night\s*/i, "").trim();
      if (!goal) {
        setError("Usage: /night <goal to queue for Night-Shift>");
        return;
      }
      try {
        const queued = await api.enqueueNightShift({
          title: goal.length > 56 ? `${goal.slice(0, 54)}…` : goal,
          prompt: goal,
          provider: activeChat.provider,
          modelId: activeChat.modelId,
          projectId: activeChat.projectId || "",
        });
        setDraft("");
        setSmartContextNote(`Queued for Night-Shift: "${queued.title}"`);
      } catch (reason) {
        setError(messageOf(reason));
      }
      return;
    }

    // Support `/learn <rule>` slash command to distill lessons directly into scoped Rules
    if (/^\/learn(?:\s|$)/i.test(trimmed)) {
      const lesson = trimmed.replace(/^\/learn\s*/i, "").trim();
      if (!lesson) {
        setError("Usage: /learn <rule to remember for this project or globally>");
        return;
      }
      try {
        const saved = await api.learnRule(activeChat.id, lesson);
        setDraft("");
        setSmartContextNote(`Saved ${saved.scope} rule: "${saved.name}"`);
      } catch (reason) {
        setError(messageOf(reason));
      }
      return;
    }

    if (/^\/agent(?:\s|$)/i.test(trimmed)) {
      const arg = trimmed.replace(/^\/agent\s*/i, "").trim();
      if (!arg) {
        setError("Usage: /agent <agent name> [optional task]");
        return;
      }
      const lowerArg = arg.toLowerCase();
      const sortedAgents = [...agents].sort((a, b) => b.name.length - a.name.length);
      const matched =
        sortedAgents.find((a) => lowerArg === a.name.toLowerCase() || lowerArg.startsWith(`${a.name.toLowerCase()} `)) ??
        sortedAgents.find((a) => a.name.toLowerCase().includes(lowerArg.split(/\s+/)[0]));
      if (!matched) {
        setError(`No saved agent matched "${arg}". Check Settings -> Rules, Skills & Memory.`);
        return;
      }
      const remainder = lowerArg.startsWith(matched.name.toLowerCase())
        ? arg.slice(matched.name.length).trim()
        : arg.split(/\s+/).slice(1).join(" ").trim();
      const nextSettings = { ...activeChat.settings, agentId: matched.id };
      await api.updateChatSettings(activeChat.id, nextSettings);
      activeChat = { ...activeChat, settings: nextSettings };
      setChat(activeChat);
      if (matched.modelId) {
        activeChat = await switchChatToConfiguredModel(activeChat, matched.modelId, matched.name);
      } else {
        setSmartContextNote(`Switched to specialist agent: ${matched.name}`);
      }
      if (!remainder) {
        setDraft("");
        return;
      }
      text = remainder;
    }

    if (/^\/skill(?:\s|$)/i.test(trimmed)) {
      const arg = trimmed.replace(/^\/skill\s*/i, "").trim();
      if (!arg) {
        setError("Usage: /skill <skill name> [optional task]");
        return;
      }
      const lowerArg = arg.toLowerCase();
      const sortedSkills = [...skills].sort((a, b) => b.name.length - a.name.length);
      const matched =
        sortedSkills.find((s) => lowerArg === s.name.toLowerCase() || lowerArg.startsWith(`${s.name.toLowerCase()} `)) ??
        sortedSkills.find((s) => s.name.toLowerCase().includes(lowerArg.split(/\s+/)[0]));
      if (!matched) {
        setError(`No SKILL.md matched "${arg}".`);
        return;
      }
      const remainder = lowerArg.startsWith(matched.name.toLowerCase())
        ? arg.slice(matched.name.length).trim()
        : arg.split(/\s+/).slice(1).join(" ").trim();
      text = remainder
        ? `First call read_skill(name="${matched.name}") and follow its workflow carefully for this task:\n${remainder}`
        : `Call read_skill(name="${matched.name}") and summarize the key rules/workflow we should apply next.`;
    }

    if (/^\/review(?:\s|$)/i.test(trimmed)) {
      isReviewTurn = true;
      reviewSnapshot = {
        prevProvider: activeChat.provider,
        prevModelId: activeChat.modelId,
        prevPlan: Boolean(activeChat.settings.plan),
      };
      const focusArg = trimmed.replace(/^\/review\s*/i, "").trim();
      if (!activeChat.settings.plan) {
        const nextSettings = { ...activeChat.settings, plan: true };
        await api.updateChatSettings(activeChat.id, nextSettings);
        activeChat = { ...activeChat, settings: nextSettings };
        setChat(activeChat);
      }
      const qcAgent = agents.find((a) => /auditor|quality|review/i.test(a.name));
      const reviewerId = appSettings?.reviewerModelId || qcAgent?.modelId;
      if (reviewerId) {
        activeChat = await switchChatToConfiguredModel(activeChat, reviewerId, "Quality Control Reviewer");
      }
      text = focusArg
        ? `Perform a strict read-only quality-control review focusing on:\n${focusArg}\nCite exact files, bugs, edge cases, and verification gaps.`
        : "Perform a strict read-only quality-control review of our recent plan, code, or logs in this project. Highlight blockers, edge cases, 12 GB VRAM/UE5 risks, and verification gaps.";
    }

    // Support `/plan <prompt>` slash command directly from composer
    if (/^\/plan(?:\s|$)/i.test(trimmed)) {
      const stripped = trimmed.replace(/^\/plan\s*/i, "");
      if (!activeChat.settings.plan) {
        const nextSettings = { ...activeChat.settings, plan: true };
        await api.updateChatSettings(activeChat.id, nextSettings);
        activeChat = { ...activeChat, settings: nextSettings };
        setChat(activeChat);
      }
      if (appSettings?.plannerModelId) {
        activeChat = await switchChatToConfiguredModel(activeChat, appSettings.plannerModelId, "Planner");
      }
      if (!stripped) {
        setDraft("");
        return;
      }
      text = stripped;
    }
    try {
      const hasNewImages = pending.length > 0;
      if (activeChat.settings.autoRoute) {
        activeChat = await applyAutoRouteIfEnabled(
          activeChat,
          hasNewImages,
          activeChat.settings.code,
          Boolean(activeChat.settings.plan),
        );
      }
      if (hasNewImages) {
        const beforeVision = {
          prevProvider: activeChat.provider,
          prevModelId: activeChat.modelId,
          prevPlan: Boolean(activeChat.settings.plan),
        };
        activeChat = (await ensureVisionModelForImage(activeChat)) ?? activeChat;
        if (
          !reviewSnapshot &&
          (activeChat.modelId !== beforeVision.prevModelId ||
            activeChat.provider !== beforeVision.prevProvider)
        ) {
          reviewSnapshot = beforeVision;
        }
      }
      if (editingId) {
        const started = await api.editMessage(activeChat.id, editingId, text);
        const editedId = editingId;
        setEditingId(null);
        setDraft("");
        setStreamingId(started.assistant.id);
        setChat((current) => {
          if (!current) return current;
          const index = current.messages.findIndex((message) => message.id === editedId);
          const kept = index < 0 ? current.messages : current.messages.slice(0, index);
          const edited = index < 0 ? null : { ...current.messages[index], content: text };
          return {
            ...current,
            messages: edited ? [...kept, edited, started.assistant] : [...current.messages, started.assistant],
          };
        });
        scrollToBottom("auto");
        return;
      }
      const started = await api.sendMessage(
        activeChat.id,
        text,
        pending.map((file) => file.path),
      );
      if (isReviewTurn) {
        void api.setMessagePlanState(started.assistant.id, "audit").catch(() => undefined);
      }
      if (reviewSnapshot) {
        reviewRestoreRef.current = {
          chatId: activeChat.id,
          messageId: started.assistant.id,
          ...reviewSnapshot,
        };
      }
      const assistantMsg = isReviewTurn
        ? { ...started.assistant, planMode: true, planState: "audit" }
        : started.assistant;
      setDraft("");
      setPending([]);
      spoken.current = "";
      stopSpeech.current = false;
      setStreamingId(assistantMsg.id);
      setChat((current) => {
        if (!current) return current;
        const withMessages: Chat = {
          ...current,
          title: started.title,
          messages: [...current.messages, started.user, assistantMsg],
        };
        return paint(withMessages, assistantMsg.id, buffers.current);
      });
      scrollToBottom("auto");
      const targetChatId = activeChat.id;
      setChats((list) =>
        list.map((item) => (item.id === targetChatId ? { ...item, title: started.title } : item)),
      );
    } catch (reason) {
      setStreamingId(null);
      setError(messageOf(reason));
    }
  }

  function send() {
    void sendText(draft);
  }

  async function approvePlan(message: ChatMessage) {
    if (!chat || streamingId) return;
    try {
      await api.setMessagePlanState(message.id, "approved");
      const nextSettings = { ...chat.settings, plan: false };
      await api.updateChatSettings(chat.id, nextSettings);
      let nextChat: Chat = {
        ...chat,
        settings: nextSettings,
        messages: chat.messages.map((item) =>
          item.id === message.id ? { ...item, planState: "approved" } : item,
        ),
      };
      setChat(nextChat);
      chatRef.current = nextChat;
      if (!nextChat.settings.orchestrator && appSettings?.executorModelId) {
        nextChat = await switchChatToConfiguredModel(nextChat, appSettings.executorModelId, "Executor");
      }
      await sendText("Approved. Execute the plan above now.", nextChat);
    } catch (reason) {
      setError(messageOf(reason));
    }
  }

  async function revisePlan(message: ChatMessage, feedback: string) {
    if (!chat || streamingId) return;
    try {
      await api.setMessagePlanState(message.id, "revised");
      const nextSettings = { ...chat.settings, plan: true };
      await api.updateChatSettings(chat.id, nextSettings);
      setChat((current) =>
        current
          ? {
              ...current,
              settings: nextSettings,
              messages: current.messages.map((item) =>
                item.id === message.id ? { ...item, planState: "revised" } : item,
              ),
            }
          : current,
      );
      await sendText(`Revise the plan based on this feedback:\n${feedback}`);
    } catch (reason) {
      setError(messageOf(reason));
    }
  }

  async function stageFileBlob(file: File) {
    if (!file.type.startsWith("image/")) return;
    try {
      const base64 = await fileToBase64(file);
      const staged = await api.stageAttachmentBytes(
        file.name || `clipboard-${Date.now()}.png`,
        file.type || "image/png",
        base64,
      );
      setPending((files) => [...files, staged]);
      void ensureVisionModelForImage();
    } catch (reason) {
      setError(messageOf(reason));
    }
  }

  function handlePaste(event: ClipboardEvent<HTMLElement>) {
    const items = event.clipboardData?.items;
    if (!items) return;
    const imageFiles: File[] = [];
    for (const item of Array.from(items)) {
      if (item.type.startsWith("image/")) {
        const file = item.getAsFile();
        if (file) imageFiles.push(file);
      }
    }
    if (imageFiles.length === 0) return;
    event.preventDefault();
    for (const file of imageFiles) {
      void stageFileBlob(file);
    }
  }

  function handleDragOver(event: DragEvent<HTMLElement>) {
    event.preventDefault();
    setDragging(true);
  }

  function handleDragLeave(event: DragEvent<HTMLElement>) {
    if (event.currentTarget.contains(event.relatedTarget as Node | null)) return;
    setDragging(false);
  }

  function handleDrop(event: DragEvent<HTMLElement>) {
    event.preventDefault();
    setDragging(false);
    const files = Array.from(event.dataTransfer?.files ?? []).filter((file) =>
      file.type.startsWith("image/"),
    );
    for (const file of files) {
      void stageFileBlob(file);
    }
  }

  async function assignChatProject(targetChatId: string, projectId: string) {
    try {
      const updated = await api.setChatProject(targetChatId, projectId);
      setChats((list) => list.map((item) => (item.id === updated.id ? { ...item, projectId: updated.projectId } : item)));
      if (chat?.id === updated.id) setChat(updated);
    } catch (reason) {
      setError(messageOf(reason));
    }
  }

  const sayRef = useRef<(sentence: string) => void>(() => {});
  const speakChain = useRef(Promise.resolve());
  sayRef.current = (sentence) => {
    if (!sentence) return;
    speakChain.current = speakChain.current.then(async () => {
      if (!speakOn.current || stopSpeech.current) return;
      setSpeaking(true);
      try {
        const path = await api.speakText(sentence);
        await playWav(path, audio, stopSpeech);
      } catch (reason) {
        setError(messageOf(reason));
      } finally {
        setSpeaking(false);
      }
    });
  };

  function stopMeter() {
    meterStop.current?.();
    meterStop.current = null;
    setMicLevel(0);
  }

  function watchLevel(stream: MediaStream) {
    stopMeter();
    const context = new AudioContext();
    const source = context.createMediaStreamSource(stream);
    const analyser = context.createAnalyser();
    analyser.fftSize = 256;
    source.connect(analyser);
    const data = new Uint8Array(analyser.fftSize);
    let frame = 0;
    const tick = () => {
      analyser.getByteTimeDomainData(data);
      let sum = 0;
      for (const value of data) {
        const sample = (value - 128) / 128;
        sum += sample * sample;
      }
      setMicLevel(Math.min(1, Math.sqrt(sum / data.length) * 4));
      frame = window.requestAnimationFrame(tick);
    };
    frame = window.requestAnimationFrame(tick);
    meterStop.current = () => {
      window.cancelAnimationFrame(frame);
      source.disconnect();
      void context.close();
    };
  }

  async function startMic() {
    if (!chat) return;
    micCancel.current = false;
    setError(null);
    if (listenTimer.current) window.clearTimeout(listenTimer.current);
    listenTimer.current = window.setTimeout(() => stopMic(), 20_000);
    try {
      if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") {
        throw new Error("This window cannot use the microphone.");
      }
      const device = appSettings?.micDevice;
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: device ? { deviceId: { exact: device } } : true,
      });
      micStream.current = stream;
      if (micCancel.current) {
        stream.getTracks().forEach((track) => track.stop());
        setListening(false);
        return;
      }
      watchLevel(stream);
      const rec = new MediaRecorder(stream);
      const chunks: Blob[] = [];
      rec.ondataavailable = (event) => {
        if (event.data.size > 0) chunks.push(event.data);
      };
      rec.onstop = () => {
        stopMeter();
        stream.getTracks().forEach((track) => track.stop());
        micStream.current = null;
        setListening(false);
        void blobToTranscript(new Blob(chunks, { type: rec.mimeType }))
          .then((text) => {
            setDraft(text);
            if (appSettings?.voiceAutoSend !== false && text.trim()) void sendText(text);
          })
          .catch((reason: unknown) => setError(messageOf(reason)));
      };
      recorder.current = rec;
      rec.start();
      setListening(true);
    } catch (reason) {
      stopMeter();
      setListening(false);
      if (listenTimer.current) window.clearTimeout(listenTimer.current);
      const name = reason instanceof DOMException ? reason.name : "";
      const detail = messageOf(reason);
      setError(
        name === "NotAllowedError"
          ? `Microphone permission was denied. ${detail}`
          : name === "NotFoundError"
            ? `That microphone is not available. ${detail}`
            : detail,
      );
    }
  }

  function pressMic(event: PointerEvent<HTMLButtonElement>) {
    if (!chat) return;
    event.preventDefault();
    if (listening || recorder.current?.state === "recording") {
      stopMic();
      return;
    }
    micDownAt.current = Date.now();
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      /* pointerup still ends a hold. */
    }
    void startMic();
  }

  function releaseMic() {
    if (Date.now() - micDownAt.current < 350) return;
    stopMic();
  }

  function stopMic() {
    micCancel.current = true;
    if (listenTimer.current) {
      window.clearTimeout(listenTimer.current);
      listenTimer.current = null;
    }
    const rec = recorder.current;
    if (rec && rec.state !== "inactive") rec.stop();
    else {
      micStream.current?.getTracks().forEach((track) => track.stop());
      stopMeter();
      setListening(false);
    }
  }

  const pttToggleRef = useRef<() => void>(() => {});
  pttToggleRef.current = () => {
    if (!chat) return;
    if (listening || recorder.current?.state === "recording") {
      stopMic();
    } else {
      void startMic();
    }
  };

  function stopTalking() {
    stopSpeech.current = true;
    audio.current?.pause();
    setSpeaking(false);
  }

  async function toggleSpeak() {
    if (!appSettings) return;
    const next = !appSettings.speakReplies;
    const saved = await api.saveSettings({ ...appSettings, speakReplies: next });
    setAppSettings(saved);
    speakOn.current = saved.speakReplies;
    if (!next) stopTalking();
  }

  async function retry(message: ChatMessage, modelId?: string) {
    if (!chat || streamingId) return;
    setError(null);
    const chosen = models.find((model) => model.id === modelId);
    try {
      const started = await api.regenerateMessage(chat.id, message.id, modelId, chosen?.provider);
      setStreamingId(started.assistant.id);
      setChat((current) => {
        if (!current) return current;
        const index = current.messages.findIndex((item) => item.id === message.id);
        const kept = index < 0 ? current.messages : current.messages.slice(0, index);
        return {
          ...current,
          modelId: modelId || current.modelId,
          provider: chosen?.provider ?? current.provider,
          contextLimit: chosen?.contextLimit ?? current.contextLimit,
          messages: [...kept, started.assistant],
        };
      });
      scrollToBottom("auto");
    } catch (reason) {
      setStreamingId(null);
      setError(messageOf(reason));
    }
  }

  async function branch(message: ChatMessage) {
    if (!chat) return;
    const created = await api.branchChat(chat.id, message.id);
    setChats((list) => [created, ...list.filter((item) => item.id !== created.id)]);
    setChat(created);
    setDraft("");
    setEditingId(null);
  }

  async function changeContext(value: number) {
    if (!chat) return;
    const updated = await api.setModelContext(chat.modelId, value);
    setModels((list) => list.map((model) => (model.id === updated.id ? updated : model)));
    setChat((current) => (current ? { ...current, contextLimit: updated.contextLimit } : current));
  }

  function openContextLimitOptions() {
    if (!chat) return;
    const isLocal = selected?.provider === "local" || chat.provider === "local";
    setContextLimitNotice({
      chatId: chat.id,
      messageId: chat.messages[chat.messages.length - 1]?.id ?? "",
      modelId: chat.modelId,
      contextLimit: limit,
      kvQuant: selected?.kvQuant ?? "",
      vramMib: isLocal ? 12288 : 0,
      modelMax: selected?.contextMax ?? limit,
      reason: isLocal
        ? "Your conversation is at or near this local model's GPU context ceiling. Summarize earlier messages into a fresh continuation chat, start a clean thread, or switch to a cloud model."
        : "Your conversation is at or near this model's context limit. Summarize earlier messages, start a fresh chat, or switch to a larger cloud model.",
    });
  }

  async function handleSummarizeContinue(replayLast = true) {
    if (!chat || contextActionBusy) return;
    setContextActionBusy(true);
    setError(null);
    try {
      const res = await api.summarizeAndContinueChat(chat.id, replayLast);
      setContextLimitNotice(null);
      setChats((list) => [res.chat, ...list.filter((item) => item.id !== res.chat.id)]);
      setChat(res.chat);
      setStreamingId(res.started ? res.started.assistant.id : null);
      if (!res.started) {
        setSmartContextNote("Compacted into a fresh thread — ready for your next message.");
      }
      setDraft("");
      setPending([]);
    } catch (reason) {
      setError(messageOf(reason));
    } finally {
      setContextActionBusy(false);
    }
  }

  async function handleStartFreshFromLimit() {
    if (!chat || contextActionBusy) return;
    setContextActionBusy(true);
    setError(null);
    try {
      const created = await api.createChat(chat.provider, chat.modelId, chat.projectId || undefined);
      await api.updateChatSettings(created.id, chat.settings);
      const fresh: Chat = { ...created, settings: { ...chat.settings } };
      setContextLimitNotice(null);
      setChats((list) => [fresh, ...list.filter((item) => item.id !== fresh.id)]);
      setChat(fresh);
      setDraft("");
      setPending([]);
    } catch (reason) {
      setError(messageOf(reason));
    } finally {
      setContextActionBusy(false);
    }
  }

  async function handleSwitchCloudModel(cloudModel: CatalogModel) {
    if (!chat || contextActionBusy) return;
    setContextActionBusy(true);
    setError(null);
    try {
      const updated = await api.updateChatModel(chat.id, cloudModel.provider, cloudModel.id);
      setChat(updated);
      setChats((list) => list.map((item) => (item.id === updated.id ? updated : item)));
      setContextLimitNotice(null);
      const lastAssistant = [...updated.messages].reverse().find((m) => m.role === "assistant");
      if (lastAssistant && (lastAssistant.status === "cut_off" || lastAssistant.status === "error" || !lastAssistant.content.trim())) {
        const started = await api.regenerateMessage(updated.id, lastAssistant.id, cloudModel.id, cloudModel.provider);
        setStreamingId(started.assistant.id);
        setChat((current) => {
          if (!current) return current;
          const idx = current.messages.findIndex((item) => item.id === lastAssistant.id);
          const kept = idx < 0 ? current.messages : current.messages.slice(0, idx);
          return {
            ...current,
            modelId: cloudModel.id,
            provider: cloudModel.provider,
            contextLimit: cloudModel.contextLimit,
            messages: [...kept, started.assistant],
          };
        });
      }
    } catch (reason) {
      setError(messageOf(reason));
    } finally {
      setContextActionBusy(false);
    }
  }

  const selected = models.find((model) => model.id === chat?.modelId && model.provider === chat?.provider);
  const used = (chat?.contextUsed ?? 0) + estimateTokens(draft);
  const limit = (selected?.provider === "local" ? selected.contextLimit : chat?.contextLimit) || chat?.contextLimit || 8192;
  const nearContextLimit = limit > 0 && used >= Math.floor(limit * 0.9);
  const lastCutOffContext = Boolean(
    chat?.messages.length &&
      chat.messages[chat.messages.length - 1]?.status === "cut_off" &&
      chat.messages[chat.messages.length - 1]?.stopReason === "context limit",
  );

  const approvalStep = pendingApproval ? pendingStep(chat, pendingApproval) : undefined;
  useEffect(() => {
    if (!chatQuery.trim()) {
      setChatHits([]);
      return;
    }
    const handle = window.setTimeout(() => {
      void api.searchChats(chatQuery).then(setChatHits).catch(() => setChatHits([]));
    }, 200);
    return () => window.clearTimeout(handle);
  }, [chatQuery]);
  const visibleChats = activeProjectId
    ? chats.filter((item) => item.projectId === activeProjectId)
    : chats;

  const slashSuggestions = computeSlashSuggestions(draft, agents, skills);
  const clampedSlashIndex =
    slashSuggestions.length > 0 ? Math.min(slashIndex, slashSuggestions.length - 1) : 0;

  function pickSlashSuggestion(item: SlashSuggestion) {
    if (item.runImmediately) {
      void sendText(item.insertText);
    } else {
      setDraft(item.insertText);
      setSlashIndex(0);
    }
  }

  return (
    <div className="chat-shell">
      {desktopActive ? <DesktopBanner onStop={() => void api.stopDesktop()} /> : null}
      <aside className="sidebar">
        <button type="button" className="new-chat" onClick={() => void newChat()}>
          {activeProjectId ? "New project chat" : "New chat"}
        </button>
        <ProjectSidebar
          projects={projects}
          chats={chats}
          activeProjectId={activeProjectId}
          onSelectProject={setActiveProjectId}
          onProjectsChanged={refreshProjects}
          onError={(msg) => setError(msg)}
        />
        <input
          className="chat-search"
          aria-label="Search chats"
          placeholder="Search chats"
          value={chatQuery}
          onChange={(event) => setChatQuery(event.target.value)}
        />
        {chatHits.length > 0 ? (
          <div className="chat-list">
            {chatHits.map((hit) => (
              <button key={hit.chatId} type="button" className="chat-open" onClick={() => void openChat(hit.chatId)}>
                <strong>{hit.title}</strong>
                <span>{hit.snippet}</span>
              </button>
            ))}
          </div>
        ) : null}
        <div className="chat-list">
          {visibleChats.map((item) => {
            const matched = models.find((m) => m.id === item.modelId && m.provider === item.provider) ?? models.find((m) => m.id === item.modelId);
            const shownModel = matched ? modelDisplayName(matched, true) : item.modelId || "No model";
            return (
            <div key={item.id} className={item.id === chatId ? "chat-row active" : "chat-row"}>
              <button type="button" className="chat-open" onClick={() => void openChat(item.id)}>
                <strong>{item.title}</strong>
                <span title={item.modelId || undefined}>
                  {shownModel}
                  {item.projectId && !activeProjectId
                    ? ` · ${projects.find((p) => p.id === item.projectId)?.name ?? "Project"}`
                    : ""}
                </span>
              </button>
              <button type="button" className="icon-btn" aria-label={`Delete ${item.title}`} onClick={() => void removeChat(item.id)}>
                ×
              </button>
            </div>
            );
          })}
        </div>
        {chat && projects.length > 0 ? (
          <div className="chat-project-assign">
            <PillSelect
              label="Chat project"
              placement="up"
              value={chat.projectId || ""}
              options={[
                { id: "", label: "No project" },
                ...projects.map((p) => ({ id: p.id, label: `Project: ${p.name}` })),
              ]}
              onChange={(projectId) => void assignChatProject(chat.id, projectId)}
            />
          </div>
        ) : null}
      </aside>
      <section className="thread">
        <div className={chat?.settings.code ? "thread-split" : "thread-split solo"}>
        <div className="messages-wrap">
        <div className="messages" ref={messagesRef} onScroll={handleMessagesScroll} onWheel={handleMessagesWheel}>
          <div className="messages-stack" ref={messagesStackRef}>
          {chat && chat.messages.length > 0 ? (
            chat.messages.map((message: ChatMessage) => (
              <MessageView
                key={message.id}
                message={message}
                streaming={message.id === streamingId}
                models={models}
                busy={Boolean(streamingId)}
                onEdit={(item) => {
                  setEditingId(item.id);
                  setDraft(item.content);
                }}
                onRetry={(item, modelId) => void retry(item, modelId)}
                onBranch={(item) => void branch(item)}
                onZoomImage={(src, name) => setLightbox({ src, name })}
                onApprovePlan={(item) => void approvePlan(item)}
                onRevisePlan={(item, feedback) => void revisePlan(item, feedback)}
                codeWorkspaceActive={Boolean(chat.settings.code && chat.settings.workspace)}
                onApplyCodeBlock={applyCodeBlockToFile}
                onSwitchBranch={(item, delta) => {
                  if (!chat) return;
                  void api
                    .switchMessageBranch(chat.id, item.id, delta)
                    .then(setChat)
                    .catch((reason: unknown) => setError(messageOf(reason)));
                }}
                onLearnRule={(text) => {
                  if (!chat) return;
                  void api
                    .learnRule(chat.id, text)
                    .then((saved) => setSmartContextNote(`Saved ${saved.scope} rule: "${saved.name}"`))
                    .catch((reason: unknown) => setError(messageOf(reason)));
                }}
                now={now}
                onFeedback={(item, rating, note) => {
                  if (!chat) return;
                  void api.saveFeedback(chat.id, item.id, rating, note).catch((reason: unknown) => setError(messageOf(reason)));
                }}
              />
            ))
          ) : (
            <div className="empty-thread">
              <h1>Chat</h1>
              <p className="muted">Pick a model, then send a message. Paste screenshots with Ctrl+V or drop images here.</p>
            </div>
          )}
          </div>
        </div>
        {showScrollToBottom ? (
          <button
            type="button"
            className={streamingId ? "scroll-bottom-btn streaming" : "scroll-bottom-btn"}
            aria-label={streamingId ? "Jump to live output" : "Scroll to bottom"}
            title={streamingId ? "Jump back to live auto-scroll" : "Scroll to bottom"}
            onClick={() => scrollToBottom("smooth")}
          >
            {streamingId ? (
              <>
                <span className="scroll-live-dot" aria-hidden="true" />
                <span>Live</span>
                <ArrowDownIcon size={14} />
              </>
            ) : (
              <ArrowDownIcon size={16} />
            )}
          </button>
        ) : null}
        </div>
        {chat?.settings.code ? (
          <CodePanel
            chat={chat}
            revision={chat.messages.length + codePanelRevision}
            onWorkspace={(path) => void saveSettings({ ...chat.settings, workspace: path })}
            onError={setError}
            onAttach={(path, excerpt) =>
              setDraft((current) => `${current}${current ? "\n\n" : ""}Look at ${path}:\n${excerpt}`)
            }
          />
        ) : null}
        </div>
        <form
          className={dragging ? "composer floating-island drag-over" : "composer floating-island"}
          onPaste={handlePaste}
          onDragOver={handleDragOver}
          onDragLeave={handleDragLeave}
          onDrop={handleDrop}
          onSubmit={(event) => {
            event.preventDefault();
            void send();
          }}
        >
          <div className="composer-zone-top">
            <div className="mode-segmented" role="group" aria-label="Chat mode">
              <button
                type="button"
                className={!chat?.settings.plan && !chat?.settings.code && !chat?.settings.desktop && !chat?.settings.orchestrator ? "mode-seg on" : "mode-seg"}
                disabled={!chat}
                onClick={() => setActiveMode("chat")}
              >
                <ChatIcon size={13} />
                <span>Chat</span>
              </button>
              <button
                type="button"
                className={chat?.settings.plan ? "mode-seg on" : "mode-seg"}
                disabled={!chat}
                title="Investigate read-only and draft a Plan card before making edits (/plan)"
                onClick={() => setActiveMode(chat?.settings.plan ? "chat" : "plan")}
              >
                <PlanIcon size={13} />
                <span>Plan</span>
              </button>
              <button
                type="button"
                className={chat?.settings.code ? "mode-seg on" : "mode-seg"}
                disabled={!chat}
                onClick={() => chat && void saveSettings({ ...chat.settings, code: !chat.settings.code })}
              >
                <CodeIcon size={13} />
                <span>Code</span>
              </button>
              <button
                type="button"
                className={chat?.settings.desktop || desktopPreview ? "mode-seg on" : "mode-seg"}
                disabled={!chat}
                title="Enable hybrid mouse & keyboard Computer Use tools (Windows UI Automation + screenshot grid) alongside all chat tools"
                onClick={() =>
                  chat &&
                  void saveSettings({
                    ...chat.settings,
                    desktop: !chat.settings.desktop,
                    tools: {
                      ...chat.settings.tools,
                      desktopControl: !chat.settings.desktop ? true : chat.settings.tools.desktopControl,
                    },
                  })
                }
              >
                <DesktopIcon size={13} />
                <span>Desktop</span>
              </button>
              <button
                type="button"
                className={chat?.settings.orchestrator ? "mode-seg mode-seg-orch on" : "mode-seg mode-seg-orch"}
                disabled={!chat}
                title="Autonomous Orchestrator Mode: single model plans, delegates to subagents, writes files, downloads, runs ComfyUI & controls mouse/keyboard automatically (destructive OS commands still prompt)"
                onClick={() => setActiveMode(chat?.settings.orchestrator ? "chat" : "orchestrator")}
              >
                <OrchestratorIcon size={13} />
                <span>Orchestrator</span>
              </button>
            </div>
            <ModelPicker
              models={models}
              selectedId={chat?.modelId ?? ""}
              autoRoute={Boolean(chat?.settings.autoRoute)}
              disabled={Boolean(streamingId)}
              onSelect={(model) => void chooseModel(model)}
              onToggleAuto={(enabled) => void toggleAutoRoute(enabled)}
              onModels={setModels}
            />
            <button
              type="button"
              className={nearContextLimit || lastCutOffContext ? "meter clickable warn" : "meter clickable"}
              title={
                nearContextLimit || lastCutOffContext
                  ? "Context window is nearly full — click for Summarize, Fresh chat, or Cloud model options"
                  : "Context window for this model — click for context options"
              }
              disabled={!chat}
              onClick={openContextLimitOptions}
            >
              {formatContext(used, limit)}
            </button>
            {selected?.provider === "local" && selected.kvQuant === "q8_0" ? (
              <span
                className="kv-badge"
                title="Quantized q8_0 KV cache + Flash Attention active to expand context within 12 GB VRAM"
              >
                q8 KV
              </span>
            ) : null}
            <button
              type="button"
              className={chat?.settings.think ? "chip on" : "chip"}
              disabled={!chat}
              onClick={() => chat && void saveSettings({ ...chat.settings, think: !chat.settings.think })}
            >
              Think
            </button>
            {chat?.settings.think ? (
              <button
                type="button"
                className="chip"
                disabled={!chat}
                title="Reasoning effort when Think is on"
                onClick={() =>
                  chat && void saveSettings({ ...chat.settings, effort: cycleEffort(chat.settings.effort) })
                }
              >
                {effortLabel(chat?.settings.effort ?? "default")}
              </button>
            ) : null}
            {chat?.settings.personaId ? <span className="active-ctx-pill">Persona</span> : null}
            {chat?.settings.agentId ? <span className="active-ctx-pill">Agent</span> : null}
            {chat?.settings.kbCollectionId ? <span className="active-ctx-pill">KB</span> : null}
            {appSettings?.speakReplies ? (
              <button type="button" className="chip on" onClick={() => void toggleSpeak()} title="Click to mute spoken replies">
                <VolumeIcon size={13} />
                <span>Speak</span>
              </button>
            ) : null}
            {speaking ? (
              <button type="button" className="chip" onClick={stopTalking}>
                Stop voice
              </button>
            ) : null}
            <div className="studio-menu-anchor">
              <button
                ref={studioBtnRef}
                type="button"
                className={studioOpen ? "chip on studio-trigger" : "chip studio-trigger"}
                disabled={!chat}
                aria-expanded={studioOpen}
                onClick={() => setStudioOpen((v) => !v)}
              >
                <PlusIcon size={13} />
                <span>Studio</span>
              </button>
              {studioOpen && chat ? (
                <div ref={studioPopRef} className="studio-popover" role="dialog" aria-label="Studio controls">
                  <div className="studio-pop-group">
                    <span className="studio-pop-label">Context &amp; Tools</span>
                    <div className="chip-row">
                      <ToolsMenu
                        settings={chat.settings}
                        disabled={Boolean(streamingId)}
                        onChange={(settings) => void saveSettings(settings)}
                      />
                      <PersonaMenu
                        personaId={chat.settings.personaId || ""}
                        disabled={Boolean(streamingId)}
                        onChange={(personaId) => void saveSettings({ ...chat.settings, personaId })}
                      />
                      <AgentMenu
                        agentId={chat.settings.agentId || ""}
                        disabled={Boolean(streamingId)}
                        onChange={(agentId) => void saveSettings({ ...chat.settings, agentId })}
                      />
                      <KnowledgeMenu
                        collectionId={chat.settings.kbCollectionId || ""}
                        disabled={Boolean(streamingId)}
                        onChange={(kbCollectionId) => void saveSettings({ ...chat.settings, kbCollectionId })}
                      />
                    </div>
                  </div>
                  {selected?.provider === "local" ? (
                    <div className="studio-pop-group">
                      <span className="studio-pop-label">Local Context Window ({formatContext(used, limit)})</span>
                      <input
                        type="range"
                        min={0}
                        max={contextSteps(selected.contextMax ?? limit).length - 1}
                        step={1}
                        value={Math.max(0, contextSteps(selected.contextMax ?? limit).indexOf(limit))}
                        onChange={(event) => {
                          const steps = contextSteps(selected.contextMax ?? limit);
                          const next = steps[Number(event.target.value)] ?? limit;
                          void changeContext(next);
                        }}
                        disabled={Boolean(streamingId)}
                      />
                    </div>
                  ) : null}
                  <div className="studio-pop-group">
                    <span className="studio-pop-label">Voice &amp; Sampling</span>
                    <div className="chip-row">
                      <PillSelect
                        label="Spoken voice"
                        placement="up"
                        value={appSettings?.ttsVoice || "en_US-lessac-medium"}
                        disabled={!appSettings}
                        options={(voices.length > 0
                          ? voices
                          : [
                              { id: "en_US-lessac-medium", label: "Piper · Lessac (US English)", available: true, note: "" },
                              { id: "chatterbox-q8_0.gguf", label: "Chatterbox", available: true, note: "" },
                            ]
                        ).map((voice) => ({
                          id: voice.id,
                          label: voice.available ? voice.label : `${voice.label} — not installed`,
                          short: shortVoice(voice.label),
                          disabled: !voice.available,
                        }))}
                        onChange={(id) => {
                          if (!appSettings) return;
                          void api.saveSettings({ ...appSettings, ttsVoice: id }).then((saved) => setAppSettings(saved));
                        }}
                      />
                      <button
                        type="button"
                        className={appSettings?.speakReplies ? "chip on" : "chip"}
                        disabled={!chat}
                        onClick={() => void toggleSpeak()}
                      >
                        <VolumeIcon size={13} />
                        <span>{appSettings?.speakReplies ? "Speaking on" : "Speak replies"}</span>
                      </button>
                      <button
                        ref={samplingBtnRef}
                        type="button"
                        className={sampling ? "chip on" : "chip"}
                        disabled={!chat}
                        onClick={() => setSampling((value) => !value)}
                      >
                        <SlidersIcon size={13} />
                        <span>Sampling</span>
                      </button>
                    </div>
                  </div>
                </div>
              ) : null}
            </div>
          </div>
          {pending.length > 0 ? (
            <div className="chip-row pending-thumbs">
              {pending.map((file) => {
                const src = mediaUrlForPath(file.path);
                return (
                  <span key={file.path} className="pending-file pending-thumb-chip">
                    <button
                      type="button"
                      className="pending-thumb-zoom"
                      title={`Zoom ${file.name}`}
                      onClick={() => setLightbox({ src, name: file.name })}
                    >
                      <img src={src} alt={file.name} />
                      <span>{file.name}</span>
                    </button>
                    <button
                      type="button"
                      aria-label={`Remove ${file.name}`}
                      onClick={() => setPending((files) => files.filter((item) => item.path !== file.path))}
                    >
                      ×
                    </button>
                  </span>
                );
              })}
            </div>
          ) : null}
          {sampling && chat ? (
            <SamplingPopover
              settings={chat.settings}
              onChange={(settings) => void saveSettings(settings)}
              onClose={() => setSampling(false)}
              triggerRef={samplingBtnRef}
            />
          ) : null}
          {slashSuggestions.length > 0 ? (
            <SlashCommandMenu
              suggestions={slashSuggestions}
              activeIndex={clampedSlashIndex}
              onHover={setSlashIndex}
              onPick={pickSlashSuggestion}
            />
          ) : null}
          <div className="composer-row">
            <button
              type="button"
              className="composer-icon-btn"
              title="Attach image (or paste with Ctrl+V / drag & drop)"
              aria-label="Attach image"
              onClick={() => void attachImage(fileRef, setPending, setError, () => void ensureVisionModelForImage())}
            >
              <PaperclipIcon size={16} />
            </button>
            <input
              ref={fileRef}
              type="file"
              accept="image/png,image/jpeg,image/gif,image/webp"
              hidden
              onChange={(event) => {
                const file = event.target.files?.[0];
                if (!file) return;
                const url = URL.createObjectURL(file);
                setPending((files) => [...files, { name: file.name, path: url, mime: file.type || "image/png" }]);
                void ensureVisionModelForImage();
                event.target.value = "";
              }}
            />
            <textarea
              aria-label="Message"
              value={draft}
              placeholder="Message… (type / for commands like /plan, /agent, /review, /skill, or Ctrl+V to paste screenshots)"
              rows={2}
              onChange={(event) => {
                setDraft(event.target.value);
                setSlashIndex(0);
              }}
              onKeyDown={(event) => {
                if (slashSuggestions.length > 0) {
                  if (event.key === "ArrowDown") {
                    event.preventDefault();
                    setSlashIndex((i) => (i + 1) % slashSuggestions.length);
                    return;
                  }
                  if (event.key === "ArrowUp") {
                    event.preventDefault();
                    setSlashIndex((i) => (i - 1 + slashSuggestions.length) % slashSuggestions.length);
                    return;
                  }
                  if (event.key === "Escape") {
                    event.preventDefault();
                    setDraft("");
                    return;
                  }
                  if (event.key === "Tab") {
                    event.preventDefault();
                    pickSlashSuggestion(slashSuggestions[clampedSlashIndex]);
                    return;
                  }
                  if (event.key === "Enter" && !event.shiftKey) {
                    const exactBuiltIn = slashSuggestions.some(
                      (s) => s.command.toLowerCase() === draft.trim().toLowerCase() && s.runImmediately,
                    );
                    if (!exactBuiltIn && !/\s/.test(draft.trim())) {
                      event.preventDefault();
                      pickSlashSuggestion(slashSuggestions[clampedSlashIndex]);
                      return;
                    }
                  }
                }
                if (event.key === "Enter" && !event.shiftKey) {
                  event.preventDefault();
                  void send();
                }
              }}
            />
            <button
              type="button"
              className={listening ? "composer-icon-btn listening" : "composer-icon-btn"}
              disabled={!chat || Boolean(streamingId)}
              onPointerDown={pressMic}
              onPointerUp={releaseMic}
              onPointerCancel={releaseMic}
              aria-label={listening ? "Stop listening" : "Voice input"}
              title="Click to talk, or hold and release. Recording stops after 20 seconds."
            >
              {listening ? (
                <span className="mic-meter" style={{ width: `${Math.round(micLevel * 100)}%` }} />
              ) : null}
              <MicIcon size={16} />
            </button>
            {streamingId ? (
              <button type="button" className="send" onClick={() => chat && void api.stopGeneration(chat.id)}>
                Stop
              </button>
            ) : (
              <button type="submit" className="send">
                Send
              </button>
            )}
          </div>
          {pendingApproval && approvalStep?.name === "desktop" ? (
            <div className="desktop-approval-dock">
              <DesktopApproval callId={pendingApproval} label={approvalStep.arguments} preview={approvalStep.preview} />
            </div>
          ) : pendingApproval && approvalStep && approvalStep.name !== "remember" ? (
            <div className="approval-card">
              <strong>{approvalStep?.name === "update_settings" ? "Change setting" : "Allow this action?"}</strong>
              <p>{approvalStep?.arguments}</p>
              <div className="choice-row">
                <button
                  type="button"
                  className="primary"
                  onClick={() => {
                    const id = pendingApproval;
                    setPendingApprovals((queue) => dequeueApproval(queue, id));
                    void api.resolveToolApproval(id, true);
                  }}
                >
                  {approvalStep?.name === "update_settings" ? "Approve" : "Allow"}
                </button>
                <button
                  type="button"
                  className="secondary"
                  onClick={() => {
                    const id = pendingApproval;
                    setPendingApprovals((queue) => dequeueApproval(queue, id));
                    void api.resolveToolApproval(id, false);
                  }}
                >
                  Deny
                </button>
              </div>
            </div>
          ) : null}
          {smartContextNote ? (
            <div className="smart-ctx-toast" role="status">
              <span>{smartContextNote}</span>
              <button
                type="button"
                className="secondary row-btn"
                onClick={() => setSmartContextNote(null)}
              >
                Dismiss
              </button>
            </div>
          ) : null}
          {error ? <p className="banner">{error}</p> : null}
        </form>
      </section>
      {contextLimitNotice && chat ? (
        <ContextLimitModal
          notice={contextLimitNotice}
          chat={chat}
          models={models}
          busy={contextActionBusy}
          onSummarizeContinue={() => void handleSummarizeContinue()}
          onFreshChat={() => void handleStartFreshFromLimit()}
          onSwitchCloud={(cloudModel) => void handleSwitchCloudModel(cloudModel)}
          onOpenSettings={() => {
            setContextLimitNotice(null);
            window.dispatchEvent(new CustomEvent("cllm-navigate", { detail: { tab: "settings", focus: "" } }));
          }}
          onClose={() => setContextLimitNotice(null)}
        />
      ) : null}
      {lightbox ? (
        <div
          className="lightbox-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label={lightbox.name}
          onClick={() => setLightbox(null)}
        >
          <div className="lightbox-frame" onClick={(event) => event.stopPropagation()}>
            <div className="lightbox-bar">
              <span>{lightbox.name}</span>
              <button type="button" className="secondary row-btn" onClick={() => setLightbox(null)}>
                Close
              </button>
            </div>
            <img src={lightbox.src} alt={lightbox.name} />
          </div>
        </div>
      ) : null}
    </div>
  );
}

function fileToBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === "string" ? reader.result : "";
      const comma = result.indexOf(",");
      resolve(comma >= 0 ? result.slice(comma + 1) : result);
    };
    reader.onerror = () => reject(new Error("Could not read image."));
    reader.readAsDataURL(file);
  });
}

function useTicker(active: boolean) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    const id = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(id);
  }, [active]);
  return now;
}

function pendingStep(chat: Chat | null, id: string) {
  const steps = chat?.messages.flatMap((message) => message.toolSteps ?? []) ?? [];
  for (const step of steps) {
    if (step.id === id) return step;
    const child = step.children?.find((item) => item.id === id);
    if (child) return child;
  }
  return undefined;
}

function paint(
  chat: Chat | null,
  messageId: string,
  buffers: Map<string, { text: string; thinking: string }>,
): Chat | null {
  if (!chat) return chat;
  const buffer = buffers.get(messageId);
  if (!buffer) return chat;
  return {
    ...chat,
    messages: chat.messages.map((message) =>
      message.id === messageId
        ? { ...message, content: buffer.text, thinking: buffer.thinking || undefined }
        : message,
    ),
  };
}

async function attachImage(
  fileRef: RefObject<HTMLInputElement | null>,
  setPending: Dispatch<SetStateAction<Attachment[]>>,
  setError: (value: string | null) => void,
  onAttached?: () => void,
) {
  if (!isTauri()) {
    fileRef.current?.click();
    return;
  }
  try {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({
      multiple: false,
      filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "gif", "webp"] }],
    });
    if (typeof picked !== "string") return;
    const staged = await api.stageAttachment(picked);
    setPending((files) => [...files, staged]);
    onAttached?.();
  } catch (reason) {
    setError(messageOf(reason));
  }
}

function messageOf(reason: unknown): string {
  if (typeof reason === "string" && reason.trim()) return reason;
  return reason instanceof Error ? reason.message : "Something went wrong.";
}

function takeSentences(spoken: { current: string }, full: string, done: boolean): string[] {
  const sentences: string[] = [];
  let rest = full.slice(spoken.current.length);
  const pattern = /^[\s\S]*?[.!?](?:\s|$)/;
  while (pattern.test(rest)) {
    const match = rest.match(pattern);
    if (!match) break;
    spoken.current += match[0];
    rest = rest.slice(match[0].length);
    const sentence = match[0].trim();
    if (sentence) sentences.push(sentence);
  }
  if (done && rest.trim()) {
    spoken.current = full;
    sentences.push(rest.trim());
  }
  return sentences;
}

function shortVoice(label: string): string {
  if (label.toLowerCase().includes("chatterbox")) return "Chatterbox";
  if (label.startsWith("Piper")) return "Piper · Lessac";
  const cut = label.split(" (")[0];
  return cut.length > 18 ? `${cut.slice(0, 16)}…` : cut;
}

async function blobToTranscript(blob: Blob): Promise<string> {
  const context = new AudioContext({ sampleRate: 16000 });
  const decoded = await context.decodeAudioData(await blob.arrayBuffer());
  const wav = encodeWav(decoded.getChannelData(0), decoded.sampleRate);
  await context.close();
  return api.transcribeWav(wavBase64(wav));
}

async function playWav(
  path: string,
  audio: RefObject<HTMLAudioElement | null>,
  stop: RefObject<boolean>,
) {
  if (stop.current) return;
  const { convertFileSrc } = await import("@tauri-apps/api/core");
  const player = new Audio(convertFileSrc(path));
  audio.current = player;
  await new Promise<void>((resolve, reject) => {
    let settled = false;
    const finish = () => {
      if (settled) return;
      settled = true;
      resolve();
    };
    player.onended = finish;
    player.onpause = finish;
    player.onerror = () => {
      if (settled) return;
      settled = true;
      const media = player.error;
      reject(new Error(media?.message || "The speech file is not playable audio."));
    };
    void player.play().catch((reason: unknown) => {
      if (settled) return;
      settled = true;
      reject(reason instanceof Error ? reason : new Error("The speech file is not playable audio."));
    });
  });
}
