import { useEffect, useState } from "react";
import { api, isTauri } from "../api";
import { UndoIcon } from "./Icons";
import type { Chat, CodeCheckpoint, CodeProposal } from "../types";

type TreeNode = { name: string; path: string; dir: boolean; open?: boolean; loading?: boolean; children?: TreeNode[] };

export function CodePanel({
  chat,
  revision,
  onWorkspace,
  onError,
  onAttach,
}: {
  chat: Chat;
  revision: number;
  onWorkspace: (path: string) => void;
  onError: (message: string) => void;
  onAttach: (path: string, excerpt: string) => void;
}) {
  const [tree, setTree] = useState<TreeNode[]>([]);
  const [treeNote, setTreeNote] = useState("");
  const [file, setFile] = useState("");
  const [text, setText] = useState("");
  const [edits, setEdits] = useState<CodeProposal[]>([]);
  const [checkpoints, setCheckpoints] = useState<CodeCheckpoint[]>([]);
  const [undoNote, setUndoNote] = useState("");

  async function refreshTree() {
    if (!chat.settings.workspace) {
      setTree([]);
      setTreeNote("");
      return;
    }
    const entries = await api.listCodeTree(chat.id, "");
    setTree(entries.map((entry) => ({ ...entry })));
    setTreeNote("");
  }

  useEffect(() => {
    if (!chat.settings.workspace) {
      setTree([]);
      setTreeNote("");
      setEdits([]);
      setCheckpoints([]);
      return;
    }
    let cancel = false;
    setTreeNote("");
    const slow = window.setTimeout(() => {
      if (!cancel) setTreeNote("The folder list is taking too long. Open a smaller folder, or try again.");
    }, 8000);
    void api
      .listCodeTree(chat.id, "")
      .then((entries) => {
        if (cancel) return;
        window.clearTimeout(slow);
        setTree(entries.map((entry) => ({ ...entry })));
        setTreeNote("");
      })
      .catch((reason: unknown) => {
        if (cancel) return;
        window.clearTimeout(slow);
        setTreeNote(messageOf(reason));
      });
    void api.listCodeEdits(chat.id).then(setEdits).catch((reason: unknown) => onError(messageOf(reason)));
    void api.listCodeCheckpoints(chat.id).then(setCheckpoints).catch(() => setCheckpoints([]));
    return () => {
      cancel = true;
      window.clearTimeout(slow);
    };
  }, [chat.id, chat.settings.workspace, revision, onError]);

  async function toggleDir(path: string) {
    const current = findNode(tree, path);
    if (!current?.dir) return;
    if (current.open) {
      setTree((nodes) => updateNode(nodes, path, { open: false }));
      return;
    }
    if (current.children) {
      setTree((nodes) => updateNode(nodes, path, { open: true }));
      return;
    }
    setTree((nodes) => updateNode(nodes, path, { open: true, loading: true }));
    try {
      const entries = await api.listCodeTree(chat.id, path.replace(/\/$/, ""));
      setTree((nodes) =>
        updateNode(nodes, path, {
          open: true,
          loading: false,
          children: entries.map((entry) => ({ ...entry })),
        }),
      );
    } catch (reason) {
      setTree((nodes) => updateNode(nodes, path, { loading: false, open: false }));
      onError(messageOf(reason));
    }
  }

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
    const hunks = accept ? edit.hunks.map((_, index) => index) : [];
    try {
      await api.resolveCodeEdit(chat.id, edit.id, accept, hunks);
      setEdits(await api.listCodeEdits(chat.id));
      setCheckpoints(await api.listCodeCheckpoints(chat.id));
      if (accept) {
        await refreshTree();
        if (file === edit.path) setText(await api.readCodeFile(chat.id, edit.path));
      }
    } catch (reason) {
      onError(messageOf(reason));
    }
  }

  async function undoLast() {
    try {
      const msg = await api.undoLastCodeEdit(chat.id);
      setUndoNote(msg);
      const next = await api.listCodeCheckpoints(chat.id);
      setCheckpoints(next);
      await refreshTree();
      if (file) {
        setText(await api.readCodeFile(chat.id, file));
      }
    } catch (reason) {
      onError(messageOf(reason));
    }
  }

  const active = edits.find((edit) => edit.path === file) ?? edits[0];

  return (
    <aside className="code-panel">
      <div className="code-toolbar">
        <strong>Code</strong>
        <div className="choice-row">
          {checkpoints.length > 0 ? (
            <button
              type="button"
              className="secondary row-btn"
              title={`Undo last accepted edit (${checkpoints[0].path})`}
              onClick={() => void undoLast()}
            >
              <UndoIcon size={13} />
              <span>Undo ({checkpoints.length})</span>
            </button>
          ) : null}
          <button type="button" className="secondary" onClick={() => void chooseFolder()}>
            {chat.settings.workspace ? "Change folder" : "Choose folder"}
          </button>
        </div>
      </div>
      {undoNote ? <p className="hint">{undoNote}</p> : null}
      <p className="hint">{chat.settings.workspace || "Pick a workspace folder. The model can read it and propose diffs."}</p>
      <div className="code-body">
        <ul className="code-tree">
          {treeNote ? <li className="muted">{treeNote}</li> : null}
          {tree.map((node) => (
            <TreeRows
              key={node.path}
              node={node}
              depth={0}
              selected={file}
              onOpen={(path) => void openFile(path)}
              onToggle={(path) => void toggleDir(path)}
            />
          ))}
        </ul>
        <div className="code-editor">
          {file ? (
            <FileView
              path={file}
              text={text}
              proposal={active && active.path === file ? active : null}
              onOpenIde={() => void api.openInEditor(file).catch((reason: unknown) => onError(messageOf(reason)))}
              onAttach={() => onAttach(file, text.slice(0, 1500))}
              onAccept={active && active.path === file ? () => void resolve(active, true) : undefined}
              onReject={active && active.path === file ? () => void resolve(active, false) : undefined}
            />
          ) : (
            <p className="muted">Click a file to read it.</p>
          )}
        </div>
      </div>
    </aside>
  );
}

function FileView({
  path,
  text,
  proposal,
  onOpenIde,
  onAttach,
  onAccept,
  onReject,
}: {
  path: string;
  text: string;
  proposal: CodeProposal | null;
  onOpenIde: () => void;
  onAttach: () => void;
  onAccept?: () => void;
  onReject?: () => void;
}) {
  const image = /\.(png|jpe?g|gif|webp)$/i.test(path);
  const notice = text.startsWith("This file is binary") || text.startsWith("This file is too large");
  return (
    <>
      <div className="code-file-head">
        <strong>{path}</strong>
        <button type="button" className="secondary row-btn" onClick={onOpenIde}>Open in VS Code</button>
        <button type="button" className="secondary row-btn" onClick={onAttach}>Attach to chat as context</button>
        {onAccept ? <button type="button" className="primary row-btn" onClick={onAccept}>Accept</button> : null}
        {onReject ? <button type="button" className="secondary row-btn" onClick={onReject}>Reject</button> : null}
      </div>
      {image ? <p className="hint">This is an image. Open it in VS Code or the Create tab to view it.</p> : null}
      {notice ? <p className="hint">{text}</p> : null}
      {!image && !notice ? <pre className="code-view">{text || "This file is empty."}</pre> : null}
      {proposal ? <pre className="code-view">{proposal.diff}</pre> : null}
    </>
  );
}

function TreeRows({
  node,
  depth,
  selected,
  onOpen,
  onToggle,
}: {
  node: TreeNode;
  depth: number;
  selected: string;
  onOpen: (path: string) => void;
  onToggle: (path: string) => void;
}) {
  return (
    <>
      <li>
        <button
          type="button"
          className={node.path === selected ? "linkish on" : "linkish"}
          style={{ paddingLeft: 6 + depth * 10 }}
          onClick={() => (node.dir ? onToggle(node.path) : onOpen(node.path))}
        >
          {node.dir ? (node.open ? "▾ " : "▸ ") : ""}
          {node.name}
        </button>
      </li>
      {node.loading ? <li className="muted">Loading…</li> : null}
      {node.open
        ? node.children?.map((child) => (
            <TreeRows
              key={child.path}
              node={child}
              depth={depth + 1}
              selected={selected}
              onOpen={onOpen}
              onToggle={onToggle}
            />
          ))
        : null}
    </>
  );
}

function findNode(nodes: TreeNode[], path: string): TreeNode | undefined {
  for (const node of nodes) {
    if (node.path === path) return node;
    const nested = node.children ? findNode(node.children, path) : undefined;
    if (nested) return nested;
  }
  return undefined;
}

function updateNode(nodes: TreeNode[], path: string, patch: Partial<TreeNode>): TreeNode[] {
  return nodes.map((node) => {
    if (node.path === path) return { ...node, ...patch };
    if (!node.children) return node;
    return { ...node, children: updateNode(node.children, path, patch) };
  });
}

function messageOf(reason: unknown): string {
  return reason instanceof Error ? reason.message : "Could not use that workspace.";
}
