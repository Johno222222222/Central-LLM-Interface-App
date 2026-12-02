import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { previewHash, previewPersonas } from "../lib/studioPreview";
import { usePopoverDismiss } from "../lib/usePopoverDismiss";
import type { Persona } from "../types";

export function PersonaMenu({
  personaId,
  disabled,
  onChange,
}: {
  personaId: string;
  disabled: boolean;
  onChange: (personaId: string) => void;
}) {
  const [open, setOpen] = useState(previewHash() === "persona-preview");
  const [personas, setPersonas] = useState<Persona[]>(() => (previewHash() === "persona-preview" ? previewPersonas : []));
  const [name, setName] = useState("");
  const [prompt, setPrompt] = useState("");
  const [editing, setEditing] = useState("");
  const btnRef = useRef<HTMLButtonElement>(null);
  const popRef = useRef<HTMLDivElement>(null);

  usePopoverDismiss([btnRef, popRef], open, () => setOpen(false));

  useEffect(() => {
    void api.listPersonas().then(setPersonas).catch(() => setPersonas([]));
  }, [open]);

  const selected = personas.find((persona) => persona.id === personaId);

  async function save() {
    if (!name.trim()) {
      if (personaId) setOpen(false);
      return;
    }
    const saved = await api.savePersona({ id: editing, name: name.trim(), prompt });
    setPersonas(await api.listPersonas());
    onChange(saved.id);
    setName("");
    setPrompt("");
    setEditing("");
    setOpen(false);
  }

  return (
    <>
      <button ref={btnRef} type="button" className={personaId ? "chip on" : "chip"} disabled={disabled} onClick={() => setOpen((value) => !value)}>
        {selected ? selected.name : "Persona"}
      </button>
      {open ? (
        <div ref={popRef} className="popover tools-menu" role="dialog" aria-label="Personas">
          {personas.map((persona) => (
            <button
              key={persona.id}
              type="button"
              className={persona.id === personaId ? "choice on" : "choice"}
              onClick={() => {
                onChange(persona.id === personaId ? "" : persona.id);
                setOpen(false);
              }}
            >
              {persona.name}
            </button>
          ))}
          <label className="field">
            Name
            <input aria-label="Persona name" value={name} onChange={(event) => setName(event.target.value)} placeholder="UE5 C++ tutor" />
          </label>
          <label className="field">
            System prompt
            <textarea aria-label="Persona prompt" value={prompt} rows={3} onChange={(event) => setPrompt(event.target.value)} />
          </label>
          <div className="choice-row">
            <button type="button" className="primary" onClick={() => void save()}>
              Save
            </button>
            <button
              type="button"
              className="secondary"
              disabled={!personaId}
              onClick={() => {
                const current = personas.find((persona) => persona.id === personaId);
                if (!current) return;
                setEditing(current.id);
                setName(current.name);
                setPrompt(current.prompt);
              }}
            >
              Edit
            </button>
            <button
              type="button"
              className="secondary"
              disabled={!personaId}
              onClick={() => {
                void api.deletePersona(personaId).then(() => api.listPersonas().then(setPersonas));
                onChange("");
                setOpen(false);
              }}
            >
              Delete
            </button>
            <button type="button" className="secondary" onClick={() => setOpen(false)}>
              Close
            </button>
          </div>
        </div>
      ) : null}
    </>
  );
}
