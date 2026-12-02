import { useEffect, useState } from "react";
import { api } from "../api";
import type { AppSettings, DiscoveredMcpServer, McpServerConfig, PluginRow } from "../types";
import { PillSelect } from "./PillSelect";

const APPROVAL_OPTIONS = [
  { id: "writes", label: "Writes/commands ask" },
  { id: "always", label: "Ask every call" },
  { id: "never", label: "No approval" },
];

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
  const [url, setUrl] = useState("");
  const [discovered, setDiscovered] = useState<DiscoveredMcpServer[] | null>(null);
  const [selectedImport, setSelectedImport] = useState<Record<string, boolean>>({});
  const [importApproval, setImportApproval] = useState<Record<string, string>>({});
  const [notice, setNotice] = useState("");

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
        mcpServers: settings.mcpServers.map((server) =>
          server.id === row.id ? { ...server, enabled: !server.enabled } : server,
        ),
      });
      onChange(next);
    }
  }

  async function updateApproval(serverId: string, approval: string) {
    const next = await api.saveSettings({
      ...settings,
      mcpServers: settings.mcpServers.map((server) =>
        server.id === serverId ? { ...server, approval } : server,
      ),
    });
    onChange(next);
  }

  async function addMcp() {
    if (!name.trim() || (!command.trim() && !url.trim())) return;
    const next = await api.saveSettings({
      ...settings,
      mcpServers: [
        ...settings.mcpServers,
        {
          id: crypto.randomUUID(),
          name: name.trim(),
          command: command.trim(),
          args: args.split(" ").filter(Boolean),
          url: url.trim(),
          approval: "writes",
          enabled: true,
        },
      ],
    });
    onChange(next);
    setName("");
    setCommand("");
    setArgs("");
    setUrl("");
  }

  async function discoverLocal() {
    setNotice("");
    try {
      const found = await api.discoverLocalMcpServers();
      setDiscovered(found);
      if (found.length === 0) {
        setNotice("No local MCP config files (Gemini, Claude Desktop, Cursor) were found.");
        return;
      }
      const checked: Record<string, boolean> = {};
      const rules: Record<string, string> = {};
      for (const srv of found) {
        checked[srv.name] = true;
        rules[srv.name] = "writes";
      }
      setSelectedImport(checked);
      setImportApproval(rules);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Could not scan local MCP configs.");
    }
  }

  async function importSelected() {
    if (!discovered) return;
    const chosen: McpServerConfig[] = discovered
      .filter((srv) => selectedImport[srv.name])
      .map((srv) => ({
        id: "",
        name: srv.name,
        command: srv.command,
        args: srv.args,
        url: srv.url,
        headers: srv.headers,
        env: srv.env,
        approval: importApproval[srv.name] || "writes",
        enabled: true,
      }));
    if (chosen.length === 0) {
      setNotice("Select at least one MCP server to import.");
      return;
    }
    try {
      const next = await api.importLocalMcpServers(chosen);
      onChange(next);
      setDiscovered(null);
      setNotice(`Imported ${chosen.length} local MCP server(s). Turn on MCP in the Chat Tools menu to use them.`);
    } catch (reason) {
      setNotice(reason instanceof Error ? reason.message : "Could not import local MCP servers.");
    }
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
      <div className="card-head-row">
        <h2>Plugins &amp; MCP</h2>
        <button type="button" className="primary row-btn" onClick={() => void discoverLocal()}>
          Import local MCP servers
        </button>
      </div>
      <p className="hint">
        Add-on tools for chat. Shell, file writes, and desktop actions still ask before they run. 1-click import reads your configured MCP servers (such as unreal-mcp, blender-mcp, and parallel-search).
      </p>

      {discovered && discovered.length > 0 ? (
        <div className="mcp-import-box">
          <strong>Discovered local MCP servers ({discovered.length})</strong>
          {discovered.map((srv) => (
            <div key={srv.name} className="mcp-discover-row">
              <label className="check">
                <input
                  type="checkbox"
                  checked={Boolean(selectedImport[srv.name])}
                  onChange={(event) =>
                    setSelectedImport((current) => ({ ...current, [srv.name]: event.target.checked }))
                  }
                />
                <span>
                  <strong>{srv.name}</strong>
                  <small>
                    {srv.transport.toUpperCase()} · {srv.url || `${srv.command} ${srv.args.join(" ")}`.trim()}
                    {srv.alreadyImported ? " · already configured (will update)" : ""}
                  </small>
                </span>
              </label>
              <PillSelect
                label={`Approval for ${srv.name}`}
                value={importApproval[srv.name] || "writes"}
                options={APPROVAL_OPTIONS}
                onChange={(value) => setImportApproval((current) => ({ ...current, [srv.name]: value }))}
              />
            </div>
          ))}
          <div className="choice-row">
            <button type="button" className="primary" onClick={() => void importSelected()}>
              Import selected
            </button>
            <button type="button" className="secondary" onClick={() => setDiscovered(null)}>
              Cancel
            </button>
          </div>
        </div>
      ) : null}

      {notice ? <p className="hint">{notice}</p> : null}

      {rows.map((row) => {
        const mcpServer = row.kind === "mcp" ? settings.mcpServers.find((s) => s.id === row.id) : undefined;
        return (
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
                <small>{row.detail ? `${row.approval} · ${row.detail}` : row.approval}</small>
              </span>
            </label>
            {row.kind === "mcp" && mcpServer ? (
              <div className="choice-row">
                <PillSelect
                  label={`Approval rule for ${row.name}`}
                  value={mcpServer.approval || "writes"}
                  options={APPROVAL_OPTIONS}
                  onChange={(value) => void updateApproval(mcpServer.id, value)}
                />
                <button type="button" className="secondary" onClick={() => void remove(row)}>
                  Remove
                </button>
              </div>
            ) : null}
          </div>
        );
      })}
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
      <p className="hint">One Stop ends the main reply and every helper. Cloud helpers run up to 4 in parallel; local 12 GB helpers run sequentially.</p>
      <div className="plugin-install">
        <label className="field">
          Name
          <input aria-label="Plugin name" value={name} placeholder="Name" onChange={(event) => setName(event.target.value)} />
        </label>
        <label className="field">
          Command (stdio)
          <input aria-label="Plugin command" value={command} placeholder="uvx.exe or npx" onChange={(event) => setCommand(event.target.value)} />
        </label>
        <label className="field">
          Arguments
          <input aria-label="Plugin arguments" value={args} placeholder="blender-mcp" onChange={(event) => setArgs(event.target.value)} />
        </label>
        <label className="field">
          Or HTTP MCP URL
          <input aria-label="Plugin URL" value={url} placeholder="http://127.0.0.1:8000/mcp" onChange={(event) => setUrl(event.target.value)} />
        </label>
        <button type="button" className="secondary" onClick={() => void addMcp()}>
          Install MCP
        </button>
      </div>
    </section>
  );
}
