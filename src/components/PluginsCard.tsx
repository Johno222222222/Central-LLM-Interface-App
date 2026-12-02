import { useEffect, useState } from "react";
import { api } from "../api";
import type { AppSettings, PluginRow } from "../types";

export function PluginsCard({
  settings,
  onChange,
}: {
  settings: AppSettings;
  onChange: (settings: AppSettings) => void;
}) {
  const [rows, setRows] = useState<PluginRow[]>([]);
  const [name, setName] = useState("");
  const [command, setCommand] = useState("");
  const [args, setArgs] = useState("");

  useEffect(() => {
    void api.listPlugins().then(setRows).catch(() => setRows([]));
  }, [settings.calculatorEnabled, settings.weatherEnabled, settings.mcpServers]);

  async function toggle(row: PluginRow) {
    if (row.id === "calculator") {
      const next = await api.saveSettings({ ...settings, calculatorEnabled: !settings.calculatorEnabled });
      onChange(next);
      return;
    }
    if (row.id === "weather") {
      const next = await api.saveSettings({ ...settings, weatherEnabled: !settings.weatherEnabled });
      onChange(next);
      return;
    }
    if (row.kind === "mcp") {
      const next = await api.saveSettings({
        ...settings,
        mcpServers: settings.mcpServers.map((server) => (server.id === row.id ? { ...server, enabled: !server.enabled } : server)),
      });
      onChange(next);
    }
  }

  async function addMcp() {
    if (!name.trim() || !command.trim()) return;
    const next = await api.saveSettings({
      ...settings,
      mcpServers: [
        ...settings.mcpServers,
        { id: crypto.randomUUID(), name: name.trim(), command: command.trim(), args: args.split(" ").filter(Boolean), enabled: true },
      ],
    });
    onChange(next);
    setName("");
    setCommand("");
    setArgs("");
  }

  async function remove(row: PluginRow) {
    if (row.kind !== "mcp") return;
    const next = await api.saveSettings({
      ...settings,
      mcpServers: settings.mcpServers.filter((server) => server.id !== row.id),
    });
    onChange(next);
  }

  return (
    <section className="card" data-setting="plugins">
      <h2>Plugins</h2>
      <p className="hint">Add-on tools for chat. Shell, file writes, and desktop actions still ask before they run.</p>
      {rows.map((row) => (
        <div key={row.id} className="plugin-row">
          <label className="check">
            <input
              type="checkbox"
              checked={row.enabled}
              disabled={row.kind === "shell" || row.kind === "files" || row.kind === "desktop"}
              onChange={() => void toggle(row)}
            />
            <span>
              <strong>{row.name}</strong>
              <small>{row.approval}</small>
            </span>
          </label>
          {row.kind === "mcp" ? (
            <button type="button" className="secondary" onClick={() => void remove(row)}>
              Remove
            </button>
          ) : null}
        </div>
      ))}
      <label className="field">
        Helper step cap
        <input
          type="number"
          min={1}
          max={100}
          aria-label="Helper step cap"
          value={settings.agentStepCap || 25}
          onChange={(event) => {
            const cap = Math.min(100, Math.max(1, Number(event.target.value) || 25));
            void api.saveSettings({ ...settings, agentStepCap: cap }).then(onChange);
          }}
        />
      </label>
      <p className="hint">One Stop ends the main reply and every helper. Helpers cannot spawn helpers.</p>
      <div className="plugin-install">
        <label className="field">
          Name
          <input aria-label="Plugin name" value={name} placeholder="Name" onChange={(event) => setName(event.target.value)} />
        </label>
        <label className="field">
          Command
          <input aria-label="Plugin command" value={command} placeholder="Command" onChange={(event) => setCommand(event.target.value)} />
        </label>
        <label className="field">
          Arguments
          <input aria-label="Plugin arguments" value={args} placeholder="Arguments" onChange={(event) => setArgs(event.target.value)} />
        </label>
        <button type="button" className="secondary" onClick={() => void addMcp()}>
          Install MCP
        </button>
      </div>
    </section>
  );
}
