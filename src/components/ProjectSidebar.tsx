import { useEffect, useState } from "react";
import { api, isTauri } from "../api";
import type { ChatSummary, KbCollection, Project } from "../types";
import { PillSelect } from "./PillSelect";

export function ProjectSidebar({
  projects,
  chats,
  activeProjectId,
  onSelectProject,
  onProjectsChanged,
  onError,
}: {
  projects: Project[];
  chats: ChatSummary[];
  activeProjectId: string;
  onSelectProject: (id: string) => void;
  onProjectsChanged: () => Promise<void>;
  onError: (msg: string) => void;
}) {
  const [editing, setEditing] = useState<Project | null>(null);
  const [collections, setCollections] = useState<KbCollection[]>([]);

  useEffect(() => {
    if (!editing) return;
    void api.listCollections().then(setCollections).catch(() => setCollections([]));
  }, [editing]);

  const activeProject = projects.find((project) => project.id === activeProjectId) ?? null;

  function openNew() {
    setEditing({
      id: "",
      name: "",
      description: "",
      workspace: "",
      kbCollectionId: "",
      instructions: "",
      comfySubfolder: "",
    });
  }

  async function pickWorkspace() {
    if (!editing || !isTauri()) return;
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked === "string") {
      setEditing({ ...editing, workspace: picked });
    }
  }

  async function save() {
    if (!editing) return;
    try {
      const saved = await api.saveProject(editing);
      await onProjectsChanged();
      onSelectProject(saved.id);
      setEditing(null);
    } catch (reason) {
      onError(reason instanceof Error ? reason.message : "Could not save project.");
    }
  }

  async function remove(id: string) {
    try {
      await api.deleteProject(id);
      await onProjectsChanged();
      if (activeProjectId === id) onSelectProject("");
      setEditing(null);
    } catch (reason) {
      onError(reason instanceof Error ? reason.message : "Could not delete project.");
    }
  }

  return (
    <div className="project-hub">
      <div className="project-hub-head">
        <span className="project-hub-label">Projects</span>
        <button type="button" className="secondary row-btn" onClick={openNew}>
          + Project
        </button>
      </div>
      <div className="project-pills">
        <button
          type="button"
          className={!activeProjectId ? "chip on" : "chip"}
          onClick={() => onSelectProject("")}
        >
          All ({chats.length})
        </button>
        {projects.map((project) => {
          const count = chats.filter((chat) => chat.projectId === project.id).length;
          return (
            <button
              key={project.id}
              type="button"
              className={activeProjectId === project.id ? "chip on" : "chip"}
              onClick={() => onSelectProject(project.id)}
              title={project.description || project.workspace || project.name}
            >
              {project.name} ({count})
            </button>
          );
        })}
      </div>
      {activeProject ? (
        <div className="project-summary">
          <div className="project-summary-head">
            <strong>{activeProject.name}</strong>
            <button type="button" className="secondary row-btn" onClick={() => setEditing({ ...activeProject })}>
              Edit
            </button>
          </div>
          {activeProject.workspace ? (
            <span className="project-meta" title={activeProject.workspace}>
              Workspace: {shortPath(activeProject.workspace)}
            </span>
          ) : null}
          {activeProject.comfySubfolder ? (
            <span className="project-meta">ComfyUI: outputs/create/{activeProject.comfySubfolder}</span>
          ) : null}
          {activeProject.instructions ? (
            <span className="project-meta">Custom instructions active</span>
          ) : null}
        </div>
      ) : null}
      {editing ? (
        <div className="project-editor">
          <strong>{editing.id ? "Edit project" : "New project hub"}</strong>
          <label className="field">
            Name
            <input
              aria-label="Project name"
              placeholder="e.g. UE5 Fantasy RPG"
              value={editing.name}
              onChange={(event) => setEditing({ ...editing, name: event.target.value })}
            />
          </label>
          <label className="field">
            Overview
            <input
              aria-label="Project overview"
              placeholder="Short description"
              value={editing.description}
              onChange={(event) => setEditing({ ...editing, description: event.target.value })}
            />
          </label>
          <label className="field">
            Code workspace folder
            <div className="inline-pick">
              <input
                aria-label="Project workspace"
                placeholder="C:\Unreal Projects\..."
                value={editing.workspace}
                onChange={(event) => setEditing({ ...editing, workspace: event.target.value })}
              />
              {isTauri() ? (
                <button type="button" className="secondary row-btn" onClick={() => void pickWorkspace()}>
                  Browse
                </button>
              ) : null}
            </div>
          </label>
          <label className="field">
            Knowledge base
            <PillSelect
              label="Project knowledge base"
              value={editing.kbCollectionId}
              options={[
                { id: "", label: "None" },
                ...collections.map((item) => ({ id: item.id, label: item.name })),
              ]}
              onChange={(id) => setEditing({ ...editing, kbCollectionId: id })}
            />
          </label>
          <label className="field">
            ComfyUI output subfolder
            <input
              aria-label="ComfyUI subfolder"
              placeholder="e.g. FantasyRPG/concepts"
              value={editing.comfySubfolder}
              onChange={(event) => setEditing({ ...editing, comfySubfolder: event.target.value })}
            />
          </label>
          <label className="field">
            Project instructions
            <textarea
              aria-label="Project instructions"
              rows={3}
              placeholder="Always follow UE 5.8 GAS conventions…"
              value={editing.instructions}
              onChange={(event) => setEditing({ ...editing, instructions: event.target.value })}
            />
          </label>
          <div className="choice-row">
            <button type="button" className="primary row-btn" onClick={() => void save()}>
              Save
            </button>
            <button type="button" className="secondary row-btn" onClick={() => setEditing(null)}>
              Cancel
            </button>
            {editing.id ? (
              <button type="button" className="secondary row-btn" onClick={() => void remove(editing.id)}>
                Delete
              </button>
            ) : null}
          </div>
        </div>
      ) : null}
    </div>
  );
}

function shortPath(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  if (parts.length <= 2) return path;
  return `…\\${parts.slice(-2).join("\\")}`;
}
