import { useEffect, useState } from "react";
import { DiffEditor, Editor } from "@monaco-editor/react";
import { api, isTauri } from "../api";
import type { Chat, CodeProposal } from "../types";

export function CodePanel({
  chat,
  revision,
  onWorkspace,
  onError,
}: {
  chat: Chat;
  revision: number;
  onWorkspace: (path: string) => void;
  onError: (message: string) => void;
}) {
  const [tree, setTree] = useState("");
  const [file, setFile] = useState("");
  const [text, setText] = useState("");
  const [edits, setEdits] = useState<CodeProposal[]>([]);
  const [picked, setPicked] = useState<Record<string, number[]>>({});

  useEffect(() => {
    if (!chat.settings.workspace) {
      setTree("");
      setEdits([]);
      return;
    }
    void api.listCodeTree(chat.id).then(setTree).catch((reason: unknown) => onError(messageOf(reason)));
    void api.listCodeEdits(chat.id).then(setEdits).catch((reason: unknown) => onError(messageOf(reason)));
  }, [chat.id, chat.settings.workspace, revision, onError]);

  async function chooseFolder() {
    if (!isTauri()) {
      onError("Choose the workspace folder from the installed Windows app.");
      return;
    }
    const { open } = await import("@tauri-apps/plugin-dialog");
    const pickedPath = await open({ directory: true, multiple: false });
    if (typeof pickedPath === "string") onWorkspace(pickedPath);
  }

  async function openFile(path: string) {
    if (path.endsWith("/")) return;
    setFile(path);
    try {
      setText(await api.readCodeFile(chat.id, path));
    } catch (reason) {
      onError(messageOf(reason));
    }
  }

  async function resolve(edit: CodeProposal, accept: boolean) {
    const hunks = accept ? picked[edit.id] ?? edit.hunks.map((_, index) => index) : [];
    try {
      await api.resolveCodeEdit(chat.id, edit.id, accept, hunks);
      setEdits(await api.listCodeEdits(chat.id));
      if (accept && file === edit.path) setText(await api.readCodeFile(chat.id, edit.path));
    } catch (reason) {
      onError(messageOf(reason));
    }
  }

  const active = edits.find((edit) => edit.path === file) ?? edits[0];

  return (
    <aside className="code-panel">
      <div className="code-toolbar">
        <strong>Code</strong>
        <button type="button" className="secondary" onClick={() => void chooseFolder()}>
          {chat.settings.workspace ? "Change folder" : "Choose folder"}
        </button>
      </div>
      <p className="hint">{chat.settings.workspace || "Pick a workspace folder. The model can read it and propose diffs."}</p>
      <div className="code-body">
        <ul className="code-tree">
          {tree.split("\n").filter(Boolean).map((path) => (
            <li key={path}>
              <button type="button" className={path === file ? "linkish on" : "linkish"} onClick={() => void openFile(path)}>
                {path}
              </button>
            </li>
          ))}
        </ul>
        <div className="code-editor">
          {active ? (
            <>
              <p className="hint">Proposed change to {active.path}</p>
              <DiffEditor
                height="280px"
                theme="vs-dark"
                original={active.original}
                modified={active.proposed}
                options={{ readOnly: true, renderSideBySide: false, minimap: { enabled: false } }}
              />
              <ul className="hunk-list">
                {active.hunks.map((hunk, index) => {
                  const selected = (picked[active.id] ?? active.hunks.map((_, item) => item)).includes(index);
                  return (
                    <li key={`${active.id}-${index}`}>
                      <label className="check">
                        <input
                          type="checkbox"
                          checked={selected}
                          onChange={() => {
                            const current = picked[active.id] ?? active.hunks.map((_, item) => item);
                            const next = selected ? current.filter((item) => item !== index) : [...current, index];
                            setPicked((value) => ({ ...value, [active.id]: next }));
                          }}
                        />
                        Hunk {index + 1}
                      </label>
                      <pre className="code-block">{hunk.lines.map((line) => `${line.kind === "add" ? "+" : line.kind === "remove" ? "-" : " "}${line.text}`).join("\n")}</pre>
                    </li>
                  );
                })}
              </ul>
              <div className="choice-row">
                <button type="button" className="primary" onClick={() => void resolve(active, true)}>
                  Accept
                </button>
                <button type="button" className="secondary" onClick={() => void resolve(active, false)}>
                  Reject
                </button>
              </div>
            </>
          ) : (
            <Editor
              height="360px"
              theme="vs-dark"
              path={file || "untitled"}
              value={text}
              options={{ readOnly: true, minimap: { enabled: false } }}
            />
          )}
        </div>
      </div>
    </aside>
  );
}

function messageOf(reason: unknown): string {
  return reason instanceof Error ? reason.message : "Could not use that workspace.";
}
