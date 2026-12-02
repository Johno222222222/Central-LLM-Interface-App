# Adding a tool

Tools live in one registry so a later tool does not need a new menu or a new permission system.

## Where the pieces are

| Piece | File | What it owns |
| --- | --- | --- |
| Spec | `crates/core/src/tools.rs` | Name, description, JSON schema, and whether each call needs approval |
| Toggle | `ToolToggles` in `crates/core/src/types.rs` and the Tools menu | Whether this chat may offer the tool |
| Handler | `run_tool` in `src-tauri/src/tool_runtime.rs` | The actual work: network, disk, or a process |
| Request | `build_body` in `crates/core/src/providers.rs` | OpenAI, Anthropic, and Gemini tool shapes |

The chat loop already streams tool calls, runs the handler, and shows each step in the thread. A new tool joins that loop when its spec is enabled.

## Steps

1. Add a `ToolSpec` in `builtin_tools`. The name is the function name sent to the model. Use letters, digits, and underscores.
2. If the user must accept every call, add the name to `approval_for`. Shell is the pattern. The prompt is the same one the composer already shows.
3. Add a boolean to `ToolToggles`, with `#[serde(default)]`, and a row in `TOOL_TOGGLES` in `src/types.ts`.
4. Handle the name in `run_tool`. Return plain text. The loop stores it on the assistant message and sends it back to the model.
5. If the tool needs a secret, store it through the keychain with `require_account`, not in settings JSON.

Leave the tool off by default when it can read private files or run a command.

## Behavior the handlers already share

- On Windows every child process is created with `CREATE_NO_WINDOW`. Screenshot does not start PowerShell. It copies the primary screen with GDI and writes a BMP.
- `path_is_inside` treats a drive root as the whole drive. `C:\` contains `C:\Users\Public\ComfyUI`. Comparison is case-insensitive and ignores slash style and a trailing separator. The path does not have to exist yet.
- File listings returned to the model are capped at 60 names and 4,000 characters. File reads are capped at 8,000 characters.
- When any tool is enabled, the request starts with a short system note that lists the approved folders. The model is told not to invent paths outside that list.

## App tools

The App toggle (on by default) exposes `get_app_state`, `list_settings`, `list_models`, `list_threads`, `get_server_status`, `update_settings`, and `open_tab`.

Reads return plain text and do not ask. `list_settings` reports each provider key as set or not set. `update_settings` is in `approval_for`, so every change waits for Approve or Deny and shows the old and new value. The whitelist lives in `crates/core/src/app_awareness.rs`. It refuses API keys, approved folders, shell approval mode, and any attempt to turn Shell or Files on.

## Code mode

When a chat's Code toggle is on, `code_list`, `code_read`, `code_search`, and `code_edit` are added even if Files is off. They only touch the workspace folder chosen in that chat. `code_edit` stores a diff and does not write. The Code panel accepts or rejects hunks. Shell is also offered, and each command still needs Approve. The process is created with `CREATE_NO_WINDOW` and the app job object, with the workspace as its working directory.

## v0.8 add-ons

Calculator, weather, `remember`, `forget`, `search_knowledge`, and `spawn_subagent` are added beside the built-in row when Code mode is off. Code mode does not receive them. `remember` asks unless automatic memory is on. A helper cannot call `spawn_subagent`. Shell, desktop, and any tool whose name writes, deletes, or runs a command still use `needs_command_approval`.

## Reserved names

These names are already in `approval_for` and are not built yet. Use them when their milestone arrives so the approval behavior stays the same.

| Name | Milestone | Behavior |
| --- | --- | --- |
| `desktop_click`, `desktop_type`, `desktop_key` | Desktop control, near the end | One approval for each pointer or keyboard action. Screenshot stays the separate look-around tool from v0.1.1. |

## MCP

An MCP server configured in Settings is not a new built-in spec. When the MCP toggle is on, the app starts the server, lists its tools, and prefixes each name with `mcp_`. Those names go through the same request and the same step list. A server tool does not get an approval prompt unless its prefixed name is added to `approval_for`.
