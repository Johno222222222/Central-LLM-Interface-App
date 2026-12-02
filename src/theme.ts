import type { Appearance, ThemePalette } from "./types";

export const THEME_PALETTES: {
  id: ThemePalette;
  label: string;
  hint: string;
  swatches: [string, string, string];
}[] = [
  {
    id: "obsidian-amber",
    label: "Obsidian Amber",
    hint: "Warm studio dark with amber gold accents",
    swatches: ["#12141a", "#1b1e26", "#e0a15a"],
  },
  {
    id: "midnight-cyan",
    label: "Midnight Cyan",
    hint: "Deep navy glass with electric cyan focus",
    swatches: ["#090e18", "#131c2e", "#38bdf8"],
  },
  {
    id: "oled-black",
    label: "OLED Black",
    hint: "True pitch black with crisp emerald accents",
    swatches: ["#000000", "#0c0e12", "#4ade80"],
  },
  {
    id: "ue5-slate",
    label: "UE5 Slate",
    hint: "Unreal Engine 5 editor charcoal with Unreal Blue",
    swatches: ["#151515", "#242424", "#26bbff"],
  },
];

export function normalizePalette(value?: string): ThemePalette {
  if (
    value === "obsidian-amber" ||
    value === "midnight-cyan" ||
    value === "oled-black" ||
    value === "ue5-slate"
  ) {
    return value;
  }
  return "obsidian-amber";
}

export function nextPalette(current?: string): ThemePalette {
  const normalized = normalizePalette(current);
  const idx = THEME_PALETTES.findIndex((item) => item.id === normalized);
  return THEME_PALETTES[(idx + 1) % THEME_PALETTES.length].id;
}

export function applyTheme(appearance: Appearance, palette?: string): void {
  const theme =
    appearance === "system"
      ? window.matchMedia("(prefers-color-scheme: light)").matches
        ? "light"
        : "dark"
      : appearance;
  document.documentElement.dataset.theme = theme;
  document.documentElement.dataset.palette = normalizePalette(palette);
}
