import { useEffect, useState } from "react";
import { api } from "../api";
import { previewHash, previewMemories, previewSearch } from "../lib/studioPreview";
import type { AppSettings, ChatSearchHit, MemoryFact } from "../types";

export function MemoryCard({
  settings,
  onChange,
}: {
  settings: AppSettings;
  onChange: (settings: AppSettings) => void;
}) {
  const [facts, setFacts] = useState<MemoryFact[]>(() => (previewHash() === "memory-preview" ? previewMemories : []));
  const [text, setText] = useState("");
  const [query, setQuery] = useState(previewHash() === "memory-preview" ? "salmon" : "");
  const [hits, setHits] = useState<ChatSearchHit[]>(() => (previewHash() === "memory-preview" ? previewSearch : []));

  useEffect(() => {
    void api.listMemories("").then(setFacts).catch(() => setFacts([]));
  }, []);

  useEffect(() => {
    if (!query.trim()) {
      setHits([]);
      return;
    }
    void api.searchChats(query).then(setHits).catch(() => setHits([]));
  }, [query]);

  return (
    <section className="card" data-setting="memory">
      <h2>Memory</h2>
      <p className="hint">Facts the app keeps about you. A new fact asks in the chat unless you turn automatic memory on.</p>
      <label className="check">
        <input
          type="checkbox"
          checked={settings.memoryAuto}
          onChange={(event) => void api.saveSettings({ ...settings, memoryAuto: event.target.checked }).then(onChange)}
        />
        Save new facts without asking
      </label>
      {facts.map((fact) => (
        <div key={fact.id} className="folder-row">
          <input
            aria-label={`Fact ${fact.text}`}
            value={fact.text}
            onChange={(event) =>
              setFacts((list) => list.map((item) => (item.id === fact.id ? { ...item, text: event.target.value } : item)))
            }
            onBlur={() => void api.saveMemory(fact)}
          />
          <button type="button" className="secondary" onClick={() => void api.deleteMemory(fact.id).then(() => api.listMemories("").then(setFacts))}>
            Delete
          </button>
        </div>
      ))}
      <div className="folder-row">
        <input aria-label="New fact" value={text} placeholder="Add a fact" onChange={(event) => setText(event.target.value)} />
        <button
          type="button"
          className="secondary"
          onClick={() => {
            if (!text.trim()) return;
            void api
              .saveMemory({ id: "", agentId: "", text: text.trim(), createdAt: "" })
              .then(() => api.listMemories("").then(setFacts));
            setText("");
          }}
        >
          Add
        </button>
      </div>
      <label className="field">
        Search chats
        <input aria-label="Search chats" value={query} onChange={(event) => setQuery(event.target.value)} />
      </label>
      {hits.map((hit) => (
        <p key={hit.chatId} className="search-hit">
          <strong>{hit.title}</strong> {hit.snippet}
        </p>
      ))}
    </section>
  );
}
