import {
  MODEL_SORT_OPTIONS,
  ROLE_FILTER_CHIPS,
  type ModelRoleFilter,
  type ModelSortMode,
} from "../lib/modelCatalog";
import { SearchIcon, StarIcon } from "./Icons";
import { PillSelect } from "./PillSelect";

export function ModelFilterBar({
  query,
  onQuery,
  role,
  onRole,
  sort,
  onSort,
  includeNonChat = false,
  compact = false,
}: {
  query: string;
  onQuery: (value: string) => void;
  role: ModelRoleFilter;
  onRole: (value: ModelRoleFilter) => void;
  sort: ModelSortMode;
  onSort: (value: ModelSortMode) => void;
  includeNonChat?: boolean;
  compact?: boolean;
}) {
  const chips = ROLE_FILTER_CHIPS.filter((chip) => includeNonChat || !chip.nonChatOnly);
  return (
    <div className={compact ? "model-filter-bar compact" : "model-filter-bar"}>
      <div className="model-filter-top">
        <div className="search-field">
          <SearchIcon size={13} />
          <input
            value={query}
            onChange={(event) => onQuery(event.target.value)}
            placeholder="Search models, families, or tags…"
            aria-label="Search models"
          />
        </div>
        <PillSelect
          label="Sort models"
          value={sort}
          options={MODEL_SORT_OPTIONS.map((opt) => ({
            id: opt.id,
            label: `Sort: ${opt.label}`,
            short: opt.label,
          }))}
          onChange={(id) => onSort(id as ModelSortMode)}
        />
      </div>
      <div className="chip-row model-role-chips" role="group" aria-label="Filter models by function">
        {chips.map((chip) => (
          <button
            key={chip.id}
            type="button"
            className={role === chip.id ? "chip on" : "chip"}
            onClick={() => onRole(chip.id)}
          >
            {chip.id === "pinned" ? <StarIcon size={12} filled={role === "pinned"} /> : null}
            {chip.label}
          </button>
        ))}
      </div>
    </div>
  );
}
