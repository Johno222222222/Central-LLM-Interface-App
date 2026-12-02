import { useEffect, useRef, useState } from "react";

export function PillSelect({
  label,
  value,
  options,
  disabled,
  placement = "down",
  onChange,
}: {
  label: string;
  value: string;
  options: { id: string; label: string; short?: string; disabled?: boolean }[];
  disabled?: boolean;
  placement?: "up" | "down";
  onChange: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const current = options.find((option) => option.id === value);
  useEffect(() => {
    if (!open) return;
    function close(event: MouseEvent) {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    }
    window.addEventListener("mousedown", close);
    return () => window.removeEventListener("mousedown", close);
  }, [open]);
  return (
    <div className="pill-select" ref={root}>
      <button
        type="button"
        className={open ? "chip on" : "chip"}
        disabled={disabled}
        title={current?.label || label}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        {current?.short || current?.label || label}
      </button>
      {open ? (
        <ul className={placement === "up" ? "pill-menu up" : "pill-menu"} role="listbox" aria-label={label}>
          {options.map((option) => (
            <li key={option.id}>
              <button
                type="button"
                role="option"
                aria-selected={option.id === value}
                className={option.id === value ? "on" : ""}
                disabled={option.disabled}
                onClick={() => {
                  onChange(option.id);
                  setOpen(false);
                }}
              >
                {option.label}
              </button>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
