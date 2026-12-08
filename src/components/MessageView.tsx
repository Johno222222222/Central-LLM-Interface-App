import { useState, type ReactNode } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { api, isTauri } from "../api";
import { formatElapsed, providerLabel, splitToolJson, stripToolJson } from "../lib/chatText";
import { modelDisplayName } from "../lib/modelCatalog";
import type { CatalogModel, ChatMessage, CreateOutput, ToolStep } from "../types";
import { ApplyFileIcon, CheckIcon, ChevronLeftIcon, ChevronRightIcon, CopyIcon } from "./Icons";
import { MeshView } from "./MeshView";
import { PillSelect } from "./PillSelect";
import { SplatView } from "./SplatView";

const CONTEXT_STEPS = [2048, 4096, 8192, 16384, 32768, 65536, 131072];

export function contextSteps(max: number): number[] {
  const ceiling = Math.max(2048, max || 131072);
  const steps = CONTEXT_STEPS.filter((step) => step <= ceiling);
  return steps.length ? steps : [2048];
}

export interface PlanCardMeta {
  isAudit: boolean;
  label: string;
  showActions: boolean;
}

export function planCardMeta(planMode?: boolean, planState?: string, streaming?: boolean): PlanCardMeta | null {
  if (!planMode) return null;
  if (planState === "audit") {
    return {
      isAudit: true,
      label: streaming ? "Audit · Inspecting (read-only)" : "Audit · Complete",
      showActions: false,
    };
  }
  const suffix =
    planState === "approved"
      ? "Approved"
      : planState === "revised"
        ? "Revised"
        : streaming
          ? "Investigating (read-only)"
          : "Ready for review";
  return {
    isAudit: false,
    label: `Plan · ${suffix}`,
    showActions: !streaming && planState !== "approved",
  };
}

export function mediaUrlForPath(path: string): string {
  if (!path) return "";
  if (path.startsWith("data:") || path.startsWith("blob:") || path.startsWith("http://") || path.startsWith("https://")) {
    return path;
  }
  return isTauri() ? convertFileSrc(path) : path;
}

export function MessageView({
  message,
  streaming,
  models,
  busy,
  onEdit,
  onRetry,
  onBranch,
  onFeedback,
  onZoomImage,
  onApprovePlan,
  onRevisePlan,
  codeWorkspaceActive = false,
  onApplyCodeBlock,
  onSwitchBranch,
  onLearnRule,
  now,
}: {
  message: ChatMessage;
  streaming: boolean;
  models: CatalogModel[];
  busy: boolean;
  now: number;
  onEdit: (message: ChatMessage) => void;
  onRetry: (message: ChatMessage, modelId?: string) => void;
  onBranch: (message: ChatMessage) => void;
  onFeedback: (message: ChatMessage, rating: "up" | "down", note: string) => void;
  onZoomImage?: (src: string, name: string) => void;
  onApprovePlan?: (message: ChatMessage) => void;
  onRevisePlan?: (message: ChatMessage, feedback: string) => void;
  codeWorkspaceActive?: boolean;
  onApplyCodeBlock?: (path: string, content: string) => Promise<void>;
  onSwitchBranch?: (message: ChatMessage, delta: number) => void;
  onLearnRule?: (text: string) => void;
}) {
  const user = message.role === "user";
  const cardMeta = planCardMeta(!user && message.planMode, message.planState, streaming);
  const body = message.content || (streaming ? (message.provider === "local" ? "Loading model…" : "…") : "");
  const [open, setOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const [note, setNote] = useState("");
  const [rating, setRating] = useState<"up" | "down" | null>(null);
  const [retryModel, setRetryModel] = useState("");
  const [reviseOpen, setReviseOpen] = useState(false);
  const [reviseDraft, setReviseDraft] = useState("");
  const choices = models.filter((model) => model.installed);
  const msgModel =
    !user && message.modelId
      ? models.find((m) => m.id === message.modelId && (!message.provider || m.provider === message.provider)) ??
        models.find((m) => m.id === message.modelId)
      : undefined;
  const shownModelLabel = msgModel ? modelDisplayName(msgModel, true) : message.modelId;

  function copy() {
    void navigator.clipboard?.writeText(message.content).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1200);
    });
  }

  const codeRenderer = ({ className, children }: { className?: string; children?: ReactNode }) => (
    <CodeBlock
      className={className}
      codeWorkspaceActive={codeWorkspaceActive}
      onApplyCodeBlock={onApplyCodeBlock}
    >
      {children}
    </CodeBlock>
  );

  return (
    <article className={user ? "msg user" : "msg assistant"}>
      <div className="who" title={!user && message.modelId ? message.modelId : undefined}>
        {user ? "You" : "Assistant"}
        {!user && shownModelLabel ? ` · ${shownModelLabel}` : ""}
        {!user && message.provider ? ` · ${providerLabel(message.provider)}` : ""}
      </div>
      <div className={`msg-actions${open ? " open" : ""}`}>
        <button type="button" onClick={copy} disabled={!message.content}>
          {copied ? "Copied" : "Copy"}
        </button>
        {user ? (
          <button type="button" disabled={busy || streaming} onClick={() => onEdit(message)}>
            Edit
          </button>
        ) : (
          <>
            <button
              type="button"
              className={rating === "up" ? "choice on" : "choice"}
              onClick={() => {
                setRating("up");
                onFeedback(message, "up", note);
              }}
            >
              Thumbs up
            </button>
            <button
              type="button"
              className={rating === "down" ? "choice on" : "choice"}
              onClick={() => setRating("down")}
            >
              Thumbs down
            </button>
            <button type="button" disabled={busy || streaming} onClick={() => onRetry(message)}>
              Retry
            </button>
            <div className="overflow">
              <button type="button" aria-label="Retry with another model" onClick={() => setOpen((value) => !value)}>
                Retry with
              </button>
              {open ? (
                <div className="overflow-menu">
                  <label className="menu-field">
                    Retry with another model
                    <PillSelect
                      label="Retry with another model"
                      value={retryModel}
                      options={[
                        { id: "", label: "Pick a model" },
                        ...choices.map((model) => ({ id: model.id, label: modelDisplayName(model) })),
                      ]}
                      onChange={setRetryModel}
                    />
                  </label>
                  <button
                    type="button"
                    disabled={busy || streaming || !retryModel}
                    onClick={() => {
                      setOpen(false);
                      onRetry(message, retryModel);
                    }}
                  >
                    Retry with another model
                  </button>
                  <button
                    type="button"
                    disabled={busy || streaming}
                    onClick={() => {
                      setOpen(false);
                      onBranch(message);
                    }}
                  >
                    Branch
                  </button>
                  {onLearnRule ? (
                    <button
                      type="button"
                      disabled={busy || streaming}
                      onClick={() => {
                        const distilled = note.trim() || message.content.split("\n")[0]?.slice(0, 220) || "";
                        if (distilled) onLearnRule(distilled);
                        setOpen(false);
                      }}
                    >
                      Save as rule (/learn)
                    </button>
                  ) : null}
                  {rating === "down" ? (
                    <form
                      className="menu-note"
                      onSubmit={(event) => {
                        event.preventDefault();
                        onFeedback(message, "down", note);
                        setOpen(false);
                      }}
                    >
                      <input value={note} placeholder="Optional note" onChange={(event) => setNote(event.target.value)} />
                      <button type="submit">Save</button>
                    </form>
                  ) : null}
                </div>
              ) : null}
            </div>
          </>
        )}
      </div>
      <div className={cardMeta ? (cardMeta.isAudit ? "bubble plan-card audit-card" : "bubble plan-card") : "bubble"}>
        {cardMeta ? (
          <div className="plan-card-head">
            <span className={cardMeta.isAudit ? "tag-bubble audit-badge" : "tag-bubble plan-badge"}>
              {cardMeta.label}
            </span>
          </div>
        ) : null}
        {message.toolSteps?.length ? (
          <div className="tool-steps">
            {groupToolSteps(message.toolSteps).map((group) =>
              group.kind === "reads" ? (
                <details key={group.steps.map((step) => step.id).join("-")} className="thinking">
                  <summary>Read {group.steps.length} {group.steps.length === 1 ? "file" : "files"}</summary>
                  {group.steps.map((step) => (
                    <p key={step.id}>
                      <strong>{pathOf(step)}</strong>
                      {step.result ? ` — ${step.result.slice(0, 180)}` : ` · ${step.status}`}
                    </p>
                  ))}
                </details>
              ) : (
                <ToolStepCard key={group.step.id} step={group.step} now={now} onZoomImage={onZoomImage} />
              ),
            )}
          </div>
        ) : null}
        {message.thinking ? (
          <details className="thinking" open={streaming && !message.thinkingFinishedAt}>
            <summary>
              Thinking
              {phaseDuration(message.thinkingStartedAt, message.thinkingFinishedAt, now, streaming && !message.thinkingFinishedAt)
                ? ` · ${phaseDuration(message.thinkingStartedAt, message.thinkingFinishedAt, now, streaming && !message.thinkingFinishedAt)}`
                : ""}
            </summary>
            <p>{message.thinking}</p>
          </details>
        ) : null}
        {message.attachments.length > 0 ? (
          <div className="msg-attachments">
            {message.attachments.map((file) => {
              const src = mediaUrlForPath(file.path);
              return (
                <button
                  key={`${file.path}-${file.name}`}
                  type="button"
                  className="vision-thumb-btn"
                  title={`Click to zoom ${file.name}`}
                  onClick={() => onZoomImage?.(src, file.name)}
                >
                  <img className="vision-thumb" src={src} alt={file.name} />
                  <span>{file.name}</span>
                </button>
              );
            })}
          </div>
        ) : null}
        {message.toolSteps?.some((step) => step.name === "code_read" || step.name === "code_list") ? (
          <ReactMarkdown remarkPlugins={[remarkGfm]} components={{ code: codeRenderer }}>
            {stripToolJson(splitServerLog(body).summary)}
          </ReactMarkdown>
        ) : (
          splitToolJson(splitServerLog(body).summary).map((part, index) =>
            part.kind === "reads" ? (
              <details key={`reads-${index}`} className="thinking">
                <summary>{part.title}</summary>
                <pre className="code-block">{part.raw}</pre>
              </details>
            ) : (
              <ReactMarkdown key={`text-${index}`} remarkPlugins={[remarkGfm]} components={{ code: codeRenderer }}>
                {part.text}
              </ReactMarkdown>
            ),
          )
        )}
        {cardMeta?.showActions ? (
          <div className="plan-card-actions">
            <div className="choice-row">
              <button
                type="button"
                className="primary"
                disabled={busy}
                onClick={() => onApprovePlan?.(message)}
              >
                Approve &amp; Execute
              </button>
              <button
                type="button"
                className="secondary"
                disabled={busy}
                onClick={() => setReviseOpen((value) => !value)}
              >
                Revise
              </button>
            </div>
            {reviseOpen ? (
              <form
                className="plan-revise-form"
                onSubmit={(event) => {
                  event.preventDefault();
                  if (!reviseDraft.trim()) return;
                  onRevisePlan?.(message, reviseDraft.trim());
                  setReviseDraft("");
                  setReviseOpen(false);
                }}
              >
                <input
                  aria-label="Plan revision notes"
                  placeholder="What should be changed in this plan?"
                  value={reviseDraft}
                  onChange={(event) => setReviseDraft(event.target.value)}
                />
                <button type="submit" className="primary row-btn" disabled={busy || !reviseDraft.trim()}>
                  Send revision
                </button>
              </form>
            ) : null}
          </div>
        ) : null}
        {splitServerLog(body).log ? (
          <details>
            <summary>Server log</summary>
            <pre className="code-block">{splitServerLog(body).log}</pre>
          </details>
        ) : null}
        {!user ? <ReplyStatus message={message} streaming={streaming} now={now} /> : null}
        {(message.branchCount ?? 0) > 1 && onSwitchBranch ? (
          <div className="branch-stepper" role="group" aria-label="Message versions">
            <button
              type="button"
              className="branch-arrow"
              disabled={busy || streaming || (message.branchIndex ?? 1) <= 1}
              aria-label="Previous version"
              onClick={() => onSwitchBranch(message, -1)}
            >
              <ChevronLeftIcon size={12} />
            </button>
            <span className="branch-count">
              {message.branchIndex ?? 1} / {message.branchCount}
            </span>
            <button
              type="button"
              className="branch-arrow"
              disabled={busy || streaming || (message.branchIndex ?? 1) >= (message.branchCount ?? 1)}
              aria-label="Next version"
              onClick={() => onSwitchBranch(message, 1)}
            >
              <ChevronRightIcon size={12} />
            </button>
          </div>
        ) : null}
      </div>
    </article>
  );
}

function groupToolSteps(steps: ToolStep[]): Array<{ kind: "reads"; steps: ToolStep[] } | { kind: "one"; step: ToolStep }> {
  const groups: Array<{ kind: "reads"; steps: ToolStep[] } | { kind: "one"; step: ToolStep }> = [];
  let reads: ToolStep[] = [];
  const flush = () => {
    if (reads.length === 0) return;
    groups.push({ kind: "reads", steps: reads });
    reads = [];
  };
  for (const step of steps) {
    if (step.name === "code_read" || step.name === "code_list") reads.push(step);
    else {
      flush();
      groups.push({ kind: "one", step });
    }
  }
  flush();
  return groups;
}

function desktopStepTitle(detail: string) {
  const text = detail.trim();
  return text.length > 80 ? `${text.slice(0, 77)}…` : text;
}

function pathOf(step: ToolStep): string {
  try {
    const value = JSON.parse(step.arguments) as { path?: string; query?: string };
    return value.path || value.query || step.name;
  } catch {
    return step.name;
  }
}

function ToolStepCard({
  step,
  now,
  onZoomImage,
}: {
  step: ToolStep;
  now: number;
  onZoomImage?: (src: string, name: string) => void;
}) {
  if (step.name === "desktop" && step.status === "approval") {
    return <p className="step-status">{desktopStepTitle(step.arguments)} · approval</p>;
  }
  if (step.name === "remember" && step.status === "approval") {
    return (
      <p className="memory-chip">
        {step.arguments}
        <button type="button" className="primary" onClick={() => void api.resolveToolApproval(step.id, true)}>
          Keep
        </button>
        <button type="button" className="secondary" onClick={() => void api.resolveToolApproval(step.id, false)}>
          Skip
        </button>
      </p>
    );
  }
  if (step.name === "subagent" || step.name === "spawn_subagent") {
    return (
      <details className="thinking subagent" open>
        <summary>
          {step.arguments || "Helper"} · {step.status}
        </summary>
        {step.children?.map((child) => (
          <ToolStepCard key={child.id} step={child} now={now} onZoomImage={onZoomImage} />
        ))}
        {step.result ? <p>{step.result}</p> : null}
      </details>
    );
  }
  const comfyPreview = step.name === "run_comfy_workflow" ? parseComfyPreview(step.preview) : null;
  return (
    <details className="thinking" open={step.status === "running" || step.status === "approval" || Boolean(comfyPreview)}>
      <summary>
        {step.name === "desktop" ? desktopStepTitle(step.arguments) : step.name} · {step.status}
        {stepDuration(step, now) ? ` · ${stepDuration(step, now)}` : ""}
      </summary>
      {comfyPreview ? <ComfyInlinePreview payload={comfyPreview} onZoomImage={onZoomImage} /> : null}
      {(step.name === "desktop" || step.name === "desktop_screenshot") && step.preview ? (
        <img
          className="desktop-shot"
          src={step.preview}
          alt="Annotated desktop screenshot"
          onClick={() => onZoomImage?.(step.preview!, "Desktop Screenshot")}
        />
      ) : null}
      {step.name === "update_settings" && step.status === "approval" ? (
        <div className="approval-card">
          <strong>Change setting</strong>
          <p>{step.arguments}</p>
          <div className="choice-row">
            <button type="button" className="primary" onClick={() => void api.resolveToolApproval(step.id, true)}>
              Approve
            </button>
            <button type="button" className="secondary" onClick={() => void api.resolveToolApproval(step.id, false)}>
              Deny
            </button>
          </div>
        </div>
      ) : (
        <pre className="code-block">{step.arguments}</pre>
      )}
      {step.result ? <p>{step.result}</p> : null}
    </details>
  );
}

interface ComfyPreviewPayload {
  kind: "comfy_outputs";
  workflow: string;
  workflowKind: string;
  outputs: CreateOutput[];
}

function parseComfyPreview(raw?: string): ComfyPreviewPayload | null {
  if (!raw || !raw.startsWith("{")) return null;
  try {
    const parsed = JSON.parse(raw) as Partial<ComfyPreviewPayload>;
    if (parsed.kind === "comfy_outputs" && Array.isArray(parsed.outputs) && parsed.outputs.length > 0) {
      return {
        kind: "comfy_outputs",
        workflow: parsed.workflow || "ComfyUI",
        workflowKind: parsed.workflowKind || "image",
        outputs: parsed.outputs,
      };
    }
  } catch {
    return null;
  }
  return null;
}

function ComfyInlinePreview({
  payload,
  onZoomImage,
}: {
  payload: ComfyPreviewPayload;
  onZoomImage?: (src: string, name: string) => void;
}) {
  const [index, setIndex] = useState(0);
  const current = payload.outputs[index] ?? payload.outputs[0];
  if (!current) return null;
  const src = mediaUrlForPath(current.path);
  const lower = current.filename.toLowerCase();
  const isSplat = lower.endsWith(".spz") || lower.endsWith(".ply") || lower.endsWith(".splat");
  const isMesh = lower.endsWith(".glb") || lower.endsWith(".gltf");
  const isVideo = current.kind === "video" || /\.(mp4|webm|mov)$/i.test(lower);
  const isAudio = current.kind === "audio" || /\.(mp3|wav|flac|ogg|m4a)$/i.test(lower);

  return (
    <div className="comfy-inline-card">
      <div className="comfy-inline-head">
        <strong>{payload.workflow}</strong>
        <span className="hint">{current.filename}</span>
        <button type="button" className="secondary row-btn" onClick={() => void api.revealInFolder(current.path)}>
          Reveal in folder
        </button>
      </div>
      <div className="comfy-inline-stage">
        {isSplat ? (
          <SplatView url={src} filename={current.filename} />
        ) : isMesh ? (
          <MeshView url={src} />
        ) : isVideo ? (
          <video controls playsInline loop src={src} />
        ) : isAudio ? (
          <audio controls src={src} />
        ) : (
          <button
            type="button"
            className="comfy-img-btn"
            title="Click to zoom"
            onClick={() => onZoomImage?.(src, current.filename)}
          >
            <img src={src} alt={current.filename} />
          </button>
        )}
      </div>
      {payload.outputs.length > 1 ? (
        <div className="chip-row">
          {payload.outputs.map((item, i) => (
            <button
              key={`${item.path}-${i}`}
              type="button"
              className={i === index ? "chip on" : "chip"}
              onClick={() => setIndex(i)}
            >
              {item.filename}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}

function splitServerLog(body: string): { summary: string; log: string } {
  const marker = "\n\n<details-log>\n";
  const index = body.indexOf(marker);
  if (index < 0) return { summary: body, log: "" };
  return { summary: body.slice(0, index), log: body.slice(index + marker.length) };
}

function ReplyStatus({ message, streaming, now }: { message: ChatMessage; streaming: boolean; now: number }) {
  const elapsed = phaseDuration(message.createdAt, message.finishedAt, now, streaming);
  if (!streaming && !message.status) return null;
  const label = streaming ? "Working" : statusLabel(message.status, message.stopReason);
  const kind = streaming ? "working" : message.status || "done";
  const tpsText = !streaming && message.genTps && message.genTps > 0 ? `${message.genTps.toFixed(1)} tok/s` : "";
  const ttftText =
    !streaming && message.ttftMs && message.ttftMs > 0
      ? message.ttftMs >= 1000
        ? `${(message.ttftMs / 1000).toFixed(2)}s TTFT`
        : `${message.ttftMs}ms TTFT`
      : "";
  return (
    <p className={`reply-meta ${kind}`}>
      {label}
      {elapsed ? ` · ${elapsed}` : ""}
      {tpsText ? <span className="telemetry-chip">{tpsText}</span> : null}
      {ttftText ? <span className="telemetry-chip">{ttftText}</span> : null}
    </p>
  );
}

function statusLabel(status?: string, reason?: string) {
  if (status === "stopped") return "Stopped";
  if (status === "cut_off") return reason ? `Cut off · ${reason}` : "Cut off";
  if (status === "error") return reason ? `Error · ${reason}` : "Error";
  return "Done";
}

function stepDuration(step: { startedAt?: string; finishedAt?: string; status: string }, now: number) {
  const live = step.status === "running" || step.status === "approval";
  return phaseDuration(step.startedAt, step.finishedAt, now, live);
}

function phaseDuration(start: string | undefined, end: string | undefined, now: number, live: boolean) {
  if (!start) return "";
  const from = Date.parse(start);
  if (Number.isNaN(from)) return "";
  const to = !live && end ? Date.parse(end) : now;
  if (Number.isNaN(to)) return "";
  return formatElapsed(Math.max(0, to - from));
}

function detectPathFromCode(text: string): string {
  const firstLine = text.split("\n")[0]?.trim() ?? "";
  const match = firstLine.match(/^(?:\/\/|#|\/\*|--)\s*(?:file:\s*)?([A-Za-z0-9_./-]+\.[A-Za-z0-9]{1,8})\s*(?:\*\/)?$/);
  return match?.[1] ?? "";
}

function CodeBlock({
  className,
  children,
  codeWorkspaceActive = false,
  onApplyCodeBlock,
}: {
  className?: string;
  children?: ReactNode;
  codeWorkspaceActive?: boolean;
  onApplyCodeBlock?: (path: string, content: string) => Promise<void>;
}) {
  const text = String(children).replace(/\n$/, "");
  const inline = !className && !text.includes("\n");
  const [copied, setCopied] = useState(false);
  const [applyOpen, setApplyOpen] = useState(false);
  const [targetPath, setTargetPath] = useState(() => detectPathFromCode(text));
  const [applied, setApplied] = useState(false);
  const [applying, setApplying] = useState(false);
  if (inline) return <code className="inline-code">{text}</code>;
  const language = className?.replace("language-", "") ?? "code";
  const detectedPath = detectPathFromCode(text);

  async function submitApply() {
    const clean = targetPath.trim();
    if (!clean || !onApplyCodeBlock || applying) return;
    setApplying(true);
    try {
      await onApplyCodeBlock(clean, text);
      setApplied(true);
      setApplyOpen(false);
      window.setTimeout(() => setApplied(false), 2000);
    } finally {
      setApplying(false);
    }
  }

  return (
    <div className="code-card">
      <div className="code-card-head">
        <span className="code-card-lang">{language}</span>
        {detectedPath ? <span className="code-card-path">{detectedPath}</span> : null}
        <div className="code-card-actions">
          {codeWorkspaceActive && onApplyCodeBlock ? (
            <button
              type="button"
              className="code-head-btn"
              title="Propose applying this code block to a workspace file for diff review"
              onClick={() => {
                if (detectedPath && !applyOpen) {
                  setTargetPath(detectedPath);
                }
                setApplyOpen((v) => !v);
              }}
            >
              <ApplyFileIcon size={12} />
              <span>{applied ? "Staged diff" : "Apply"}</span>
            </button>
          ) : null}
          <button
            type="button"
            className="code-head-btn"
            onClick={() => {
              void navigator.clipboard?.writeText(text).then(() => {
                setCopied(true);
                window.setTimeout(() => setCopied(false), 1200);
              });
            }}
          >
            {copied ? <CheckIcon size={12} /> : <CopyIcon size={12} />}
            <span>{copied ? "Copied" : "Copy"}</span>
          </button>
        </div>
      </div>
      {applyOpen ? (
        <div className="code-apply-bar">
          <input
            aria-label="Relative workspace path"
            placeholder="e.g. src/main.rs or Source/Player.cpp"
            value={targetPath}
            onChange={(event) => setTargetPath(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                void submitApply();
              }
            }}
          />
          <button
            type="button"
            className="primary row-btn"
            disabled={applying || !targetPath.trim()}
            onClick={() => void submitApply()}
          >
            {applying ? "Staging…" : "Stage diff"}
          </button>
        </div>
      ) : null}
      <pre className="code-block">
        <code className={className}>{text}</code>
      </pre>
    </div>
  );
}
