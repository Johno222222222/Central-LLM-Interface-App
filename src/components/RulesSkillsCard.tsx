import { useEffect, useState } from "react";
import { api } from "../api";
import type { Project, RuleEntry, SkillSummary } from "../types";
import { PillSelect } from "./PillSelect";

export function RulesSkillsCard({ onNotice }: { onNotice: (text: string) => void }) {
  const [rules, setRules] = useState<RuleEntry[]>([]);
  const [skills, setSkills] = useState<SkillSummary[]>([]);
  const [projects, setProjects] = useState<Project[]>([]);
  const [name, setName] = useState("");
  const [scope, setScope] = useState<"global" | "project" | "glob">("global");
  const [projectId, setProjectId] = useState("");
  const [globPattern, setGlobPattern] = useState("*.cpp, *.h");
  const [content, setContent] = useState("");

  async function reload() {
    const [nextRules, nextSkills, nextProjects] = await Promise.all([
      api.listRules().catch(() => []),
      api.listDiscoveredSkills().catch(() => []),
      api.listProjects().catch(() => []),
    ]);
    setRules(nextRules);
    setSkills(nextSkills);
    setProjects(nextProjects);
  }

  useEffect(() => {
    void reload();
  }, []);

  async function addRule() {
    if (!content.trim()) return;
    try {
      await api.saveRule({
        id: "",
        name: name.trim() || content.trim().slice(0, 40),
        scope,
        projectId: scope === "project" ? projectId : "",
        globPattern: scope === "glob" ? globPattern.trim() : "",
        content: content.trim(),
        enabled: true,
      });
      setName("");
      setContent("");
      await reload();
      onNotice("Saved rule.");
    } catch (reason) {
      onNotice(reason instanceof Error ? reason.message : "Could not save rule.");
    }
  }

  async function toggleRule(rule: RuleEntry) {
    await api.saveRule({ ...rule, enabled: !rule.enabled });
    await reload();
  }

  async function removeRule(id: string) {
    await api.deleteRule(id);
    await reload();
  }

  return (
    <section className="card" data-setting="rules">
      <h2>Rules &amp; On-Demand SKILL.md Library</h2>
      <p className="hint">
        Global, Project, and File-Glob rules inject automatically into chat prompts (along with workspace <code>.cllm/rules.md</code> or <code>AGENTS.md</code>). Use <code>/learn &lt;rule&gt;</code> in Chat to distill lessons on the fly.
      </p>
      {rules.length > 0 ? (
        <ul className="rules-list">
          {rules.map((rule) => (
            <li key={rule.id} className={rule.enabled ? "rule-item" : "rule-item disabled"}>
              <div className="rule-item-head">
                <label className="check">
                  <input
                    type="checkbox"
                    checked={rule.enabled}
                    onChange={() => void toggleRule(rule)}
                  />
                  <strong>{rule.name}</strong>
                </label>
                <span className="tag-bubble">{rule.scope}</span>
                {rule.scope === "glob" && rule.globPattern ? (
                  <span className="tag-bubble accent">{rule.globPattern}</span>
                ) : null}
                <button type="button" className="secondary row-btn" onClick={() => void removeRule(rule.id)}>
                  Delete
                </button>
              </div>
              <p className="hint">{rule.content}</p>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted">No custom rules yet. Add one below or type /learn in Chat.</p>
      )}
      <div className="rule-form">
        <div className="choice-row">
          <input
            aria-label="Rule name"
            placeholder="Rule name (e.g. UE 5.8 GAS Safety)"
            value={name}
            onChange={(event) => setName(event.target.value)}
          />
          <PillSelect
            label="Rule scope"
            value={scope}
            options={[
              { id: "global", label: "Global (all chats)" },
              { id: "project", label: "Project-scoped" },
              { id: "glob", label: "File-glob (*.cpp, *.rs)" },
            ]}
            onChange={(id) => setScope(id as "global" | "project" | "glob")}
          />
        </div>
        {scope === "project" ? (
          <PillSelect
            label="Target project"
            value={projectId}
            options={[
              { id: "", label: "Pick a project" },
              ...projects.map((p) => ({ id: p.id, label: p.name })),
            ]}
            onChange={setProjectId}
          />
        ) : null}
        {scope === "glob" ? (
          <input
            aria-label="File glob pattern"
            placeholder="Comma-separated globs, e.g. *.cpp, *.h, Source/**/*.cs"
            value={globPattern}
            onChange={(event) => setGlobPattern(event.target.value)}
          />
        ) : null}
        <textarea
          aria-label="Rule instructions"
          rows={2}
          placeholder="Instruction the model must follow whenever this rule matches…"
          value={content}
          onChange={(event) => setContent(event.target.value)}
        />
        <button type="button" className="primary" disabled={!content.trim()} onClick={() => void addRule()}>
          Add rule
        </button>
      </div>

      <h3>Discovered SKILL.md Guides ({skills.length})</h3>
      <p className="hint">
        Scanned from app skills, workspace <code>.cllm/skills</code>, and <code>~/.gemini/config/skills</code>. Models see only a 1-line index and call <code>read_skill</code> on demand.
      </p>
      {skills.length === 0 ? (
        <p className="muted">No SKILL.md folders found.</p>
      ) : (
        <ul className="rules-list">
          {skills.map((skill) => (
            <li key={skill.id} className="rule-item">
              <div className="rule-item-head">
                <strong>{skill.name}</strong>
                <span className="tag-bubble">{skill.source}</span>
              </div>
              <p className="hint">{skill.description}</p>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
