import { api } from "../api";

export const DESKTOP_PREVIEW_SHOT =
  "data:image/svg+xml," +
  encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="480" height="270" viewBox="0 0 480 270">
      <rect width="480" height="270" fill="#1b1e26"/>
      <rect x="36" y="28" width="180" height="28" rx="6" fill="#333846"/>
      <text x="48" y="47" fill="#f4f1ea" font-family="Segoe UI, sans-serif" font-size="14">Save</text>
      <circle cx="210" cy="140" r="16" fill="none" stroke="#e05046" stroke-width="3"/>
      <path d="M210 124 v32 M194 140 h32" stroke="#e05046" stroke-width="2"/>
    </svg>`,
  );

export function DesktopApproval({
  callId,
  label,
  preview,
}: {
  callId: string;
  label: string;
  preview?: string;
}) {
  return (
    <div className="approval-card desktop-approval">
      <strong>{label}</strong>
      {preview ? <img src={preview} alt="Screen with the target marked" /> : null}
      <div className="choice-row">
        <button type="button" className="primary" onClick={() => void api.resolveToolApproval(callId, true, "allow")}>
          Allow
        </button>
        <button type="button" className="secondary" onClick={() => void api.resolveToolApproval(callId, true, "allow_all")}>
          Allow all for this task
        </button>
        <button type="button" className="secondary" onClick={() => void api.resolveToolApproval(callId, false, "stop")}>
          Stop
        </button>
      </div>
    </div>
  );
}

export function DesktopBanner({ onStop }: { onStop: () => void }) {
  return (
    <div className="desktop-banner" role="status">
      <span>Desktop control active</span>
      <button type="button" className="chip" onClick={onStop}>
        Stop
      </button>
    </div>
  );
}
