# Central LLM Interface App

Product and technical spec. This is the source of truth for the app. Decisions at the end were answered on Nov 23, 2026, in the America/Detroit time zone. Items 2 and 3 were left to the build and can be changed later.

The app is a personal Windows desktop AI studio for Johno. It keeps the chat and models experience he already likes from Locally Uncensored, and adds Create screens that can drive any ComfyUI workflow, including a real image slot for image-to-3D. It is built in small steps for an RTX 5070 with 12 GB of VRAM.

## Why this app

Locally Uncensored cannot feed a new picture into a custom image-to-3D workflow from its Image tab. On import, this app should parse the ComfyUI graph, build real input controls, and file the workflow under Create by its output type. A mesh or `.glb` workflow lands under 3D, with an image slot if it loads an image.

Johno likes about 90 percent of the Locally Uncensored interface, especially the chat screen, and already uses ComfyUI Desktop for image, video, music, and 3D workflows. He does not want to wait on Locally Uncensored updates to get full workflow support. This is a personal Windows desktop app, built in a public GitHub repo by Cursor cloud agents, in small steps.

| | |
| --- | --- |
| Name | Central LLM Interface App |
| Repo | Public GitHub repo Central-LLM-Interface-App |
| Hardware | RTX 5070, 12 GB VRAM, Windows |
| ComfyUI | Existing Desktop install at `C:\Users\borna\AppData\Local\Comfy-Desktop\ComfyUI-Installs\ComfyUI\ComfyUI` |
| Reference app | UE5 Systems Trainer, public repo Johno222222222/UE5-Systems-Trainer |
| Direction | Player and user perspective, not micro hand-holding. Johno is new to C++ and UE5 and learns fast. This app is not a C++ project, but the same tone applies. |

## Goals and non-goals

Goals:

- One app for local and hosted chat, plus image, video, music, and 3D.
- Clone the Locally Uncensored chat screen closely, with Code and Voice as toggles inside chat, not separate screens.
- Import any ComfyUI workflow and auto-generate real inputs from the graph.
- Classify workflows by output, so a 3D graph shows up under 3D, not Image.
- Local GGUF chat from Hugging Face, plus bring-your-own keys and OpenRouter.
- Store API keys in the OS keychain, not in a plaintext file.
- Connect to the ComfyUI install he already has. Do not replace it.
- Ship in small milestones he can pause between.

Non-goals:

- Cloning every Locally Uncensored feature on day one, including Compare, Benchmark, and the full plugin and tools set.
- A separate Voice tab or a separate coding screen.
- Replacing or forking ComfyUI Desktop, or offering a git-pull update button for it.
- Paid cloud generators such as Higgsfield in the first versions.
- A public model marketplace, accounts, or telemetry.
- Inventing new image or 3D models. The app wraps ComfyUI and Hugging Face.
- Chat plugins in v0.1.
- Shipping macOS or Linux until one of the very last steps. Windows only until then.

## Stack

Tauri 2 with a React and TypeScript UI. A native shell plus a web UI stays familiar, and Tauri keeps the installer and RAM use smaller than Electron, which matters when llama.cpp and ComfyUI already share a 12 GB card and system memory. The Rust side owns the llama.cpp connection, filesystem access, the OS keychain, and the ComfyUI HTTP and websocket client.

| | |
| --- | --- |
| Shell | Tauri 2 |
| UI | React and TypeScript |
| Local chat | Bundled llama.cpp llama-server (CUDA), auto-started, speaking its OpenAI-compatible API. A custom server URL in Settings is optional. |
| Hosted chat | OpenAI, Anthropic, Gemini, DeepSeek, OpenRouter as a catch-all, and Ollama Cloud |
| Creative backend | The existing ComfyUI Desktop install, by host and port |
| 3D preview | three.js, for `.glb` and `.gltf` |
| Model search | Hugging Face, filtered to GGUF and fit |
| Secrets | OS keychain, never plaintext on disk |
| Persistence | SQLite for chats, settings refs, tags, and model records. Original workflow JSON kept on disk |
| Chat GGUFs | An app-managed folder, not the ComfyUI models folder |
| Installer | A simple Windows installer with a Start menu shortcut and an uninstaller |

llama.cpp is the default local runtime because GGUF files from Hugging Face are what Johno already uses, sampling and vision `mmproj` files are straightforward, and it does not add a second model manager. Ollama is an extra backend: the local app at `http://127.0.0.1:11434`, and Ollama Cloud at `https://ollama.com` with a Bearer key named `OLLAMA_API_KEY` in the OS keychain. Chat uses the OpenAI-compatible `/v1` endpoint, so sampling stays top-level. A signed-in local Ollama app can also run cloud models under `:cloud` names.

## Architecture

The UI never talks to providers or ComfyUI on its own. It calls Tauri commands. The core routes chat to llama.cpp or a hosted API, stores threads locally, reads and writes keys only through the keychain, searches Hugging Face for GGUF files, and drives ComfyUI with its documented HTTP and websocket API. Output files stay in the ComfyUI output folder, and the app previews them in a gallery or the 3D viewer.

```text
App UI (React and TypeScript)
        | commands
        v
Tauri core (Rust)
        |-- Local runtime (llama.cpp, keychain, SQLite)
        |-- Hosted services (cloud APIs, Ollama Cloud, and Hugging Face)
        |-- Local Ollama (optional, OpenAI-compatible)
        +-- ComfyUI Desktop (HTTP and websocket)
```

## Screens

The top menu is Chat, Create, Benchmark, Models, and Settings. Benchmark times local chat models. There is no Compare section, and no separate Voice tab. Appearance should feel close to Locally Uncensored, especially in chat. Do not redesign the composer for sport.

### Chat

Clone the Locally Uncensored chat screen closely: a conversation column, a model picker grouped by family, and a composer bar at the bottom. Code (coding mode) and Voice sit on that composer as toggles, instead of a different screen inside chat or a top-menu option.

Chat models come from three sources, shown in one picker: local GGUF files run by llama.cpp; bring-your-own keys for OpenAI, Anthropic, Gemini, and DeepSeek; and OpenRouter as a catch-all for other hosted models. A conversation can switch models between turns.

| Composer feature | When |
| --- | --- |
| Agent mode toggle | Later, with tools |
| Sandbox toggle | Later, with tools |
| Context meter, e.g. 118.8K/256K | v0.1 |
| Attach files or images | v0.1 for images; docs later |
| Mic | v0.5, push-to-talk in chat |
| Think toggle | Later |
| Reasoning effort: Default, Low, Medium, High | Later |
| Docs side panel for PDF, DOCX, and TXT | Later |
| Plugins: reverse engineering, Neurons steering, Caveman, Persona, group chat | Later |
| Tools toggles: Web, System, Files, Shell, Screenshot, Image, Video, Workflows, MCP | Later |
| Sampling popover: temperature, top P, max tokens, plus room for think budget and custom params | v0.1, without think budget as a required behavior |
| Model picker grouped by family, with Unload all models | v0.1 |
| Phone button | Later |
| Small-Model toggle | Later |
| Code toggle, inside chat | v0.6 |
| Voice toggle, inside chat | v0.5 |

Features marked later may appear in the composer as disabled controls so the layout stays close to Locally Uncensored, but they must not be fake-working. v0.1 needs a real streaming reply, persisted threads, the context meter, the sampling popover, and a picker that can reach local and hosted models.

### Create

Never git-pull a Desktop-managed ComfyUI. Locally Uncensored's updater failed that way on this install. The app connects by host and port, and may show the install path for context. Missing custom nodes can be offered as a git URL install of that node pack. There is no core Update ComfyUI button.

Create has four headers: Image, Video, Music, and 3D. Locally Uncensored-style sub-tools such as Edit, Cutout, Enhance, Animate, Character, and Extend become sub-options under the header they belong to. Each sub-option runs either a built-in recipe (a known-good workflow the app ships later) or any imported ComfyUI workflow classified into that header.

Create itself stays in v0.2. That milestone ships import and auto-generated inputs first. Built-in recipes, including the Generate modes below, follow once import is solid.

| Header | Sub-options |
| --- | --- |
| Image | Generate, Edit, Cutout, Enhance, and Character |
| Video | Generate, with choices for Text to video, Image to video, and Multiview to video; plus Animate and Extend |
| Music | Generate |
| 3D | Generate, with choices for Text to 3D, Image to 3D, and Multiview to 3D |

Every header also has a Workflows list for imported graphs of that output type.

| Output from the graph | Create header |
| --- | --- |
| Mesh, `.glb`, `.gltf`, or similar 3D save nodes | 3D |
| Video save or video combine nodes | Video |
| Audio or music save nodes | Music |
| Image save nodes, or anything unclear | Image |

On import, parse both ComfyUI UI format and API format. Walk the nodes and widgets, then build a real control panel:

| Graph node or widget | Control in the app |
| --- | --- |
| LoadImage | Image slot, with upload and a preview |
| LoadVideo | Video slot |
| LoadAudio | Audio slot |
| Text prompt or a multiline text widget | Text area |
| Seed | Seed field, with a randomize action |
| Sampler name or scheduler | Dropdown from the node's options |
| Numeric widgets such as steps, CFG, or batch size | Number field or slider, with the node's min, max, and default |

A run uses ComfyUI's public API only: upload inputs with `/upload/image` (and the equivalent for video or audio when needed), queue with `/prompt`, follow progress on the websocket, then fetch outputs with `/history` and `/view`. Default batch size to 1, and warn before a setting that is likely to exhaust 12 GB. Image, video, and audio land in a gallery. 3D outputs open in a built-in three.js viewer, and the user can reveal the file in the ComfyUI output folder.

```text
App -> ComfyUI: Upload input
App -> ComfyUI: POST /prompt
ComfyUI -> App: Progress on the websocket
App -> ComfyUI: GET /history and /view
ComfyUI -> App: Image, video, or .glb
```

If the graph uses custom nodes that the connected ComfyUI does not have, show the missing class names and, when a git URL is known or pasted, offer to install that pack. Tags can still group a workflow with the model files it needs, but the header placement comes from output type, not from tags alone.

### Models

This screen has two sides, close to Locally Uncensored's layout: an Installed list, and a Get new browser over Hugging Face. Installed is grouped by Chat, Image, Video, and LoRAs. Get new is aimed at chat GGUF files first, with a quant picker, an optional vision `mmproj` add-on, size buckets, and category filters for Agent and tools, Sees images, Coding, Reasoning, and Small and fast.

Fit badges are computed for this 12 GB card. Use a simple budget of about 10 GB so Windows and the desktop stay comfortable, based on file size plus a buffer for context. Runs on your PC means it should load with useful context. Tight fit means it may load, but context will be short or the model may spill into system RAM. Do not recommend IQ2 quants as the default pick on this card. Prefer Q4_K_M or higher when the model still fits. A smaller model at Q6 is usually the better 12 GB choice than a 24B squeezed to Q2.

### Settings

- Providers and keys: OpenAI, Anthropic, Gemini, DeepSeek, and OpenRouter, each with a test-connection action. Keys go to the OS keychain.
- Local runtime: bundled llama-server is auto-started, with an optional custom URL, the app's models folder, and unload behavior.
- ComfyUI connection: host, port, and optional install path. Default the path to the Desktop install above. Usual port is 8188, but it must be editable. Show connected or not, with a clear error if Desktop is not running. This connection UI is part of v0.2.
- Folders: chat GGUFs live in the app's own folder, not in the ComfyUI folder; plus ComfyUI models and output folders, and the app's own data directory.
- Appearance: system, light, or dark. Dark is the default.

### Benchmark

Times local chat models on the 12 GB card, one model at a time. The suite is short and fixed: chat, coding, reasoning, tool calling, and vision when the model sees images. Non-chat GGUFs are skipped. Ollama Cloud is off unless the user opts in. Each run records generation tokens per second, prompt tokens per second, time to first token, load time, and VRAM when the provider or the GPU reports it. Results stay in `studio.db`, can be re-run, and can be cleared after a confirm. The fastest model for a job gets a Recommended badge in the chat picker. The model is unloaded when its turn ends. Ollama uses `keep_alive: 0`.

## Data model

This is the shape to persist, not a wire format that must be copied character for character. Keys are not stored in these records. Only a provider id points at the keychain.

```ts
type CreateKind = "image" | "video" | "music" | "3d";
type Fit = "runs" | "tight" | "no";

interface Workflow {
  id: string;
  name: string;
  sourcePath?: string;
  graph: unknown; // original ComfyUI JSON, UI or API format
  format: "ui" | "api";
  kind: CreateKind; // from output nodes, not from tags alone
  tags: string[];
  inputs: WorkflowInput[];
  outputs: WorkflowOutput[];
  missingNodes: MissingNode[];
  importedAt: string;
}

interface WorkflowInput {
  nodeId: string;
  kind: "image" | "video" | "audio" | "text" | "seed" | "sampler" | "number" | "other";
  label: string;
  widget?: string;
  default?: unknown;
  min?: number;
  max?: number;
}

interface WorkflowOutput {
  nodeId: string;
  kind: CreateKind | "other";
}

interface MissingNode {
  classType: string;
  gitUrl?: string;
}

interface Tag {
  id: string;
  name: string;
}

interface Model {
  id: string;
  name: string;
  family?: string;
  source:
    | "local-gguf"
    | "huggingface"
    | "openai"
    | "anthropic"
    | "gemini"
    | "deepseek"
    | "openrouter"
    | "comfy"
    | "lora";
  repoId?: string;
  path?: string;
  quant?: string;
  sizeBytes?: number;
  vramEstimateMb?: number;
  fit?: Fit;
  modalities: Array<"text" | "vision" | "audio">;
  categories: string[];
  mmprojPath?: string;
  installed: boolean;
}

interface Chat {
  id: string;
  title: string;
  createdAt: string;
  updatedAt: string;
  modelId: string;
  messages: ChatMessage[];
  settings: ChatSettings;
  documentIds: string[];
  contextUsed: number;
  contextLimit: number;
}

interface ChatMessage {
  id: string;
  role: "user" | "assistant" | "system";
  content: string;
  createdAt: string;
  attachments?: string[];
  thinking?: string;
}

interface ChatSettings {
  temperature: number;
  topP: number;
  maxTokens: number;
  thinkBudget?: number;
  customParams?: Record<string, unknown>;
  agent: boolean;
  sandbox: boolean;
  code: boolean;
  voice: boolean;
  think: boolean;
  effort: "default" | "low" | "medium" | "high";
}

interface AppSettings {
  llamaServerUrl: string;
  comfyHost: string;
  comfyPort: number;
  comfyPath?: string;
  imageModelsDir?: string; // older per-folder setting, migrated into comfyModelsDir
  videoModelsDir?: string;
  loraModelsDir?: string;
  comfyModelsDir?: string; // one ComfyUI models root; blank detects ComfyUI-Shared\models
  ollamaUrl?: string; // default http://127.0.0.1:11434
  ollamaEnabled?: boolean;
  modelsDir: string; // app-managed chat GGUFs, not the ComfyUI folder
  outputDir: string;
  appearance: "system" | "light" | "dark";
}
```

## Build plan

Each slice below is meant to be one cloud-agent run. Stop when that slice's acceptance line is true. Leave later slices alone. Windows is the only target, and CI should build only Windows. Chat plugins are out of scope for v0.1. macOS and Linux wait until one of the very last steps.

| Milestone | Focus | Runs |
| --- | --- | --- |
| v0.1 | App shell, Chat, and a Windows installer | 5 |
| v0.1.1 | Tools menu and extra GGUF folders | 1 |
| v0.1.2 | Context, hidden tools, vision projectors, message actions | 1 |
| v0.1.3 | App awareness: read the app and approve setting changes | 1 |
| v0.1.4 | Response timers, before Create | 1 |
| v0.2 | Create with ComfyUI import | 4 |
| v0.3 | Models browser, Ollama, and Create import fixes | 1 |
| Later | Benchmark, voice, code, desktop control, then Mac and Linux | As needed |
| Last | Smart context helper | 1 |

### v0.1 Chat

**0.1.1 App shell.** New public GitHub repo Central-LLM-Interface-App, Tauri 2 plus React and TypeScript, a desktop window, and top nav for Chat, Create, Benchmark, Models, and Settings. Benchmark is not a working suite. Create, Models, and Settings can be placeholders. Builds and CI are Windows-only: no macOS or Linux jobs. Done when the app launches on Windows, nav switches screens, CI is Windows-only, and there is no Compare or Voice tab.

**0.1.2 Providers and keychain.** Settings fields for OpenAI, Anthropic, Gemini, DeepSeek, and OpenRouter, each with a test-connection action. Done when a key can be saved and read back from the OS keychain, a bad key shows a clear error, and keys are not written to a plaintext config file.

**0.1.3 Local chat.** Bundle a CUDA llama-server and auto-start it. Chat GGUFs live in the app's own models folder, not in the ComfyUI folder. Settings can still point at a custom llama-server URL. Include the context meter, a sampling popover for temperature, top P, and max tokens, a family-grouped picker for installed local models, and Unload all models. Done when a local message streams without Johno installing llama.cpp himself, the thread survives a restart, and unload works.

**0.1.4 Hosted models in the same chat.** Add OpenAI-compatible adapters for OpenAI, DeepSeek, and OpenRouter, plus Anthropic and Gemini adapters. Sampling params go top-level on OpenAI-compatible calls. The picker groups models by family across local and hosted sources. Do not implement chat plugins. Done when the same thread can switch models, a hosted reply streams, and errors are readable.

**0.1.5 Simple Windows installer.** Ship a standard Windows installer (the Tauri bundle) that installs the app, the bundled llama-server, a Start menu shortcut, and an uninstaller. CI publishes that Windows artifact only. Done when Johno can install from one Windows download without building from source or unpacking a zip.

### v0.1.1 Tools and extra model folders

Two additions after the first installer, in one step.

**Tools.** The composer has a Tools menu, modeled on Locally Uncensored: one dropdown, a toggle and a status dot per tool. The first set is Web search, Web fetch, Files, Shell, Screenshot, and MCP.

- Web search uses Brave Search and the user's own key, saved in the OS keychain and set in Settings. The free Brave plan is enough to try it.
- Web fetch reads a public http or https page. Private and local addresses are refused.
- Files lists and reads only inside folders the user approved in Settings. It cannot write. The toggle starts off.
- Shell runs one command and asks for approval of that exact command before it runs. The toggle starts off.
- Screenshot captures the primary screen on Windows.
- MCP starts servers configured in Settings and exposes their tools in the same menu.

Providers that support tools get real tool calls: OpenAI-compatible APIs including OpenRouter and DeepSeek, Anthropic, Gemini, and llama-server when the model supports tools. Each call and its result shows in the thread as a collapsible step.

The tool list is a registry (`crates/core/src/tools.rs`). A new tool is a spec plus one handler in the desktop shell. How to add one is in `docs/TOOLS.md`. The registry already names the approval rule for later tools so they drop in without a new permission system:

- `update_settings` asks for approval of each change.
- `desktop_click`, `desktop_type`, and `desktop_key` ask for approval of each action.

Those names are reserved. They are not implemented in v0.1.1.

**Extra model folders.** Settings can add more GGUF folders. The app scans them next to its own models folder and does not copy the files. An Import from Locally Uncensored action looks for `%APPDATA%\Locally Uncensored\models`, and for a GGUF folder named in `%APPDATA%\locally-uncensored\config.json`. If neither is there, the user browses to the folder. Models from those folders show up in the chat picker and load through the bundled llama-server by absolute path. Moving them into the app folder is a later step, so extra folders stay a separate list from the app's own models folder.

### v0.1.2 Polish

From a real Windows test on an RTX 5070 with 12 GB. This stays inside chat and the local server. App awareness followed in v0.1.3. Response timers are v0.1.4, then v0.2 Create.

- The bundled llama-server picks a context from VRAM and model size. A 9B Q4_K_M on 12 GB gets about 32K, not the old 8.2K default. Settings and the chat meter have a per-model slider. The choice is saved, the server restarts when it changes, and the token pill shows that window.
- Screenshot captures the screen in the app process. Shell, screenshot, and MCP never open a console window.
- Installing over a running copy stops the app and llama-server first, so `llama.dll` is not locked. Closing the app, or a crash, also ends the bundled server: it runs in a Windows job that dies when the app process does.
- Approving a drive root such as `C:\` covers every path on that drive. The check ignores case, slash direction, and a trailing separator.
- A matching `mmproj*.gguf` next to a vision model, or in another scanned folder, is passed to llama-server. A picture sent to a model that cannot see it gets a plain explanation.
- HTTP 402 and similar credit errors name the provider and where to top up. DeepSeek points at its own site or OpenRouter.
- Tool schemas stay short. Long file listings are cut down. When tools are on, the model is told the exact approved folders.
- User messages can be copied or edited. An edit resends from that point and drops the later turns. Assistant messages can be copied, retried (with another model if wanted), branched into a new chat, or marked up or down with an optional note. Feedback stays on this computer, and Settings can export it.

### v0.1.3 App awareness

Chat can look at this app and, with a yes on each change, update settings. The Tools menu has an App toggle that starts on. Reads do not ask. Desktop mouse and keyboard stay a later milestone. Next is v0.1.4 response timers, then v0.2 Create with ComfyUI.

- `get_app_state` reports the open tab, selected model and provider, context size, enabled tools, approved folders, and the app version.
- `list_settings` lists setting values with a short description of each. Provider keys are only "set" or "not set".
- `list_models` lists local GGUF files with size, quant, mmproj, and folder, plus which cloud providers have a key.
- `list_threads` lists chat titles and dates.
- `get_server_status` reports llama-server state and VRAM in use.
- `update_settings` changes one whitelisted setting: theme, context, GPU layers, sampling, the selected model, per-model context, tool toggles, and model folders. The chat shows the old value and the new value with Approve and Deny. It cannot write API keys, change approved folders, change how shell approval works, or turn Shell or Files on.
- `open_tab` opens Chat, Create, Models, or Settings, and can scroll to a setting.

Imported workflows wait for v0.2. Nothing here deletes models or starts a ComfyUI run.

Johno tested this on Windows with a local Qwen 9B at 16K context and with Gemini through OpenRouter. App tools worked. The local reply stopped mid-thinking, and the hosted reply finished. That is why the next slice is response timers, not Create.

### v0.1.4 Response timers

Before v0.2 Create. A reply shows whether it is still working or already finished.

- A live elapsed counter for the whole assistant response, from send until the reply ends.
- A live elapsed counter on each active step: thinking, and each tool call. When a step ends, leave the final duration on it.
- At the end of every assistant message, a clear status: Done, Stopped, Cut off, or Error.
- For a local model, say why it stopped: context limit, max tokens, or an error. A cut-off mid-thinking should read as Cut off, not as a finished answer.

Done when Johno can tell a finished reply from one that is still running, and a local stop names the reason.

### Near the end: desktop look-around and control

After the creative tools and the model browser exist, the model can look at the desktop and then act on it.

Looking is the screenshot tool from v0.1.1, used on purpose so the model can see the screen before it asks to do something. Control is mouse and keyboard: `desktop_click`, `desktop_type`, and `desktop_key`. Each of those waits for approval of that one action, using the approval hook the registry already has. There is no mode that clicks or types without a yes. This stays one of the last steps, with Benchmark, voice, and the Mac and Linux builds.

### v0.2 Create

**0.2.1 ComfyUI connection.** Settings for host, port, and optional install path, plus a health check. No git-pull or Update ComfyUI action. Done when the app shows connected if Desktop is running, and a clear error if it is not.

**0.2.2 Import and classify.** Import UI-format and API-format workflow JSON, detect missing custom nodes, and classify by output type. Save the workflow and optional tags. Done when an image-to-model graph that saves a mesh or `.glb`, such as the Pixal3D plus TRELLIS.2 workflow, appears under Create, 3D, not under Image.

**0.2.3 Auto inputs and a run.** Generate controls from LoadImage, LoadVideo, LoadAudio, text, seed, sampler, and numeric widgets. Upload inputs, queue the prompt, show progress, and fetch outputs into a gallery. Default batch size is 1, with a warning on values likely to exhaust 12 GB. Done when Johno can pick a new image in the app, without editing the JSON, hit Create, and see the output in the gallery.

**0.2.4 3D viewer.** A three.js viewer for `.glb` and `.gltf` outputs from Create, 3D, plus a reveal-in-folder action. Done when a mesh from a run can be rotated and zoomed in the app.

Built-in recipes (Generate, Edit, Animate, and the rest) stay later. This slice is the connection, import, generated controls, a run, and the 3D viewer.

Import skips frontend-only nodes (`MarkdownNote`, `Note`, `Reroute`, and groups). Queueing does not convert the workflow itself. A hidden view of the running ComfyUI page follows the Queue button: `loadGraphData`, each widget's `beforeQueued`, the user's values written onto those live widgets, then `app.graphToPrompt`. That keeps dynamic-combo keys such as `resize_type.longer_size` and promoted widgets. If `graphToPrompt` still leaves a PrimitiveInt, PrimitiveString, or PrimitiveNode in the prompt, the app copies that widget's value onto the inputs that use it and names the node if the value is empty. A debug log in the app data folder records those nodes. Blank form fields do not erase a value the page already produced. The form is built from that API prompt. Each field label includes the node title, so two "Weight Dtype" rows stay distinct. Expression and Viewport State stay under Advanced, with the model file pickers. A rejected run shows ComfyUI's `node_errors` in plain English. GLB previews load through the asset protocol. Gaussian splat files (`.spz`, `.ply`) offer Reveal in folder. A video that cannot decode says so instead of showing an empty box.

### v0.3 Models

**0.3.1 Installed list.** One ComfyUI models folder, not a path per category. Detect `ComfyUI-Shared\models` first, then `extra_model_paths.yaml` or the Desktop config, then the install `models` folder. Show the root, a Change button, and per-category counts and sizes. Real file sizes only; empty `put_*_here` placeholders are skipped. Chat GGUFs in the app models folder are listed with size, a 12 GB fit badge, the same tags as Ollama, and Delete. TTS and embedding GGUFs such as chatterbox get a "Not a chat model" tag and stay out of the chat picker. Hugging Face downloads save in the app models folder, with an Open folder button. The Hugging Face hub cache can be shown read-only. Done when a GGUF in the app folder shows up here, a chat GGUF is in the picker, and ComfyUI's shared models folder is the one being summarized.

**0.3.2 Get new, from Hugging Face.** Search GGUF chat models, with size buckets, the category filters listed above, a quant picker, and an optional vision mmproj add-on. Show Runs on your PC or Tight fit for 12 GB. Do not default to IQ2. Done when Johno can search, see a fit badge, download a small GGUF into the app's models folder (`%APPDATA%\app.central-llm-interface\models`, not the ComfyUI folder), and pick it in chat.

**Ollama, pulled forward from Later.** Settings has a local Ollama section: base URL (default `http://127.0.0.1:11434`), an enable toggle, and Test connection. Installed models come from `/api/tags` and show in the chat picker by family. Chat streams through the OpenAI-compatible `/v1` endpoint. No key. "Ollama is not running" and "no models are pulled yet" are plain messages. Ollama Cloud uses `https://ollama.com`, `Authorization: Bearer`, and the key `OLLAMA_API_KEY` in the OS keychain (never plaintext, never logged, Rust side only). Cloud models come from `https://ollama.com/api/tags`. `glm-5.3-flash` is the suggested default. HTTP 401, 402, 404, and 429 map to a bad key, a need for credits, a wrong model name, and a usage limit. The same Settings note says a signed-in local Ollama app can run cloud models as `:cloud` tags.

### v0.4 Benchmark

**0.4.1 Local suite.** A Benchmark tab that runs Ollama models and chat GGUFs in the app models folder, skipping non-chat files such as chatterbox. Ollama Cloud is optional and off by default. One model at a time. Tasks are chat, coding, reasoning, a valid `add` tool call, and a one-word color question when the model sees images. Record generation and prompt tokens per second, time to first token, load time, and VRAM. Generation speed counts reasoning tokens and prefers llama-server `predicted_per_second` or Ollama `eval_count` / `eval_duration`. Thinking is off for the run, with a budget large enough that a thinking model can still answer. The load column says cold or warm. Ollama VRAM is `/api/ps` `size_vram`. GGUF VRAM is the nvidia-smi change after the previous model is unloaded. A failed row shows the real error in a tooltip. An incomplete GGUF (`llama_model_load` tensor bounds) says to re-download it in Chat, Benchmark, and Models. Show a sortable history and a line such as "Fastest for coding: gemma4:12b (42 tok/s)." Store every run in `studio.db`. Cancel stops before the next task. Unload the model afterwards. Done when Johno can run a local model, see the table, and find a Recommended badge on the winner in the chat picker.

### v0.5 Voice

**0.5.1 Speech in chat.** Hold Mic in the composer. Releasing the button, or 20 seconds, stops the recording. Whisper (whisper.cpp, CPU) writes the transcript into the box and sends it when auto-send is on. A mic or Whisper failure is shown in the chat. Speak replies uses the voice chosen in the chat menu and in Settings: Piper on the CPU, or Chatterbox. Chatterbox speaks with `chatterbox-q8_0.gguf` through audio.cpp, on the GPU when about 3.5 GB is free and on the CPU otherwise. It stays out of the chat picker. An incomplete GGUF is disabled in that picker and shows the Incomplete file badge. Done when a held mic fills the box, the chosen voice can be stopped, and Chatterbox is the active engine when it is selected.

**Create runs.** A finished ComfyUI job is detected from history and from websocket `executed` events, including temp previews and nested node ids such as `167:49`. A run that stays on one node with no file for 8 minutes stops with that node id. An execution error is one line in the form (node, exception, and an Out of VRAM hint). The traceback stays in `create-debug.log`. Before a run, the app asks ComfyUI to free GPU memory and unloads a loaded llama-server model. If ComfyUI closes mid-run, the form says it crashed or restarted. Done when Video-SAM3 can finish or time out with a named node, and an out-of-memory run does not paste a tensor dump into the form.

### v0.6 Code mode

**0.6.1 Workspace in chat.** The Code toggle opens a panel in Chat: a workspace folder, a file tree, and a Monaco editor. The model can list, read, and search that folder, and propose a full-file edit. The edit stays a diff until the user accepts or rejects it, per hunk or for the whole file. A terminal command still waits for Approve, then runs with no console window and is stopped if the app exits. Local GGUF, Ollama, and enabled cloud models use the same tool loop. Done when Johno can pick a folder, see a proposed diff, and accept or reject it.

**App 0.6.1.** Chat loads the selected GGUF with `llama-server -m <file> -ngl <layers> -c <context>`, and `--mmproj` only when the projector matches that model. The exact command and the server's stderr go to `llama-server.log` and into the chat error. Chat versus embedding comes from `general.architecture` and a chat template. `gemma4` is a chat model. `mmproj` and `clip` files are vision projectors: hidden from the picker, paired under the matching base, and marked unmatched when the size does not match (a 27B projector does not attach to a 9B). Split GGUFs group as one model and show Incomplete file when a part is missing. Mic is granted for the app origin in WebView2, click toggles as well as hold, and a level meter plus the real error show while listening. The Settings microphone list asks for permission so device names and the chosen device apply. Chatterbox speech is checked as WAV and converted to 16-bit PCM before playback; a bad file shows the runtime error. Delete confirm sits on the row being deleted. Code mode does not restart llama-server when the model file, mmproj, and GPU layers stay the same. Chat waits until `/health` is ok and retries a 503 `Loading model` before showing it. The Code tree lists one folder at a time, off the main thread, and skips `.git`, `Binaries`, `Intermediate`, `Saved`, `DerivedDataCache`, `.vs`, and `node_modules`. A slow listing shows an error instead of staying on Loading. Form dropdowns use the same pill as the chat model picker. Model rows, including Ollama and ComfyUI files, share one layout with space between entries. Workflow move buttons are the same 24px pill as Remove. The asset protocol can read `C:`, `D:`, and the home folder, and a failed asset URL falls back to the file bytes. Code mode stops after 12 tool steps, does not run the same call twice, and answers from the files it already read. A missing path lists the real neighboring files. Create source previews load a bare ComfyUI input name from `GET /view`, including video. Benchmark starts the selected GGUF, waits until `/health` is ok, and marks a row Failed with the load error instead of a dash. Fastest-for lines use only successful rows. Create previews are downloaded by the app from ComfyUI, using the input and output folders reported by `/system_stats`, so the WebView does not fetch them itself. Code mode puts the real project files into the prompt, cites those paths, and stops a reply that starts repeating.

### v0.7 Desktop control

**0.7.1 See and act, with a yes.** The Desktop toggle in Chat lets the selected model see the primary monitor and take one action at a time: click, double-click, right-click, type, a key combination, scroll, or open an app or file. The screenshot is about 1280 pixels wide. Coordinates map back onto that monitor, including its place on a multi-monitor desktop. Each action is a card with the target marked. Allow runs that step. Allow all for this task runs the rest of this message only, and the next message asks again. Stop, and Ctrl+Alt+Esc, end the task. There is no hands-off mode. The app hides itself while it acts, then comes back, and it will not click its own window. A small always-on-top banner stays up while a task is running. Screenshots and the action log go to `%APPDATA%\app.central-llm-interface\desktop-log`. A local model without a vision add-on is told plainly. The step cap defaults to 25 and is in Settings. Done when a vision model can open Notepad and type after each action is allowed.

### v0.8 Agents, plugins, memory, and knowledge

**0.8.1 Chat add-ons and helpers.** The desktop approval card is shown once, pinned under the stop banner. The chat row for that step is status text. Plugins add calculator, weather, and MCP servers the user installs, each with an on/off switch and its approval rule. Shell, file writes, and desktop actions keep the existing approval. Personas and agents are picked from the chat bar. A persona is a saved system prompt. An agent is a name, model, prompt, tools, and its own memory. `spawn_subagent` runs helpers one at a time so a second local model is not loaded. Each helper is a collapsible card. The main reply merges the results. Helpers cannot spawn. The whole reply, including helpers, stops at the agent step cap in Settings (default 25) or at the one Stop button. `remember` asks with a small chip unless automatic memory is on. `forget` removes a matching fact. Settings has a Memory page. The chat sidebar searches every chat. A knowledge collection takes PDF, text, Markdown, Word, and code, including Unreal `.h` and `.cpp` files. Search uses a local embedding model when one is available and keyword search otherwise. Answers cite the file and section. Re-index rebuilds the collection. A one-time Move models from LU action lists Locally Uncensored GGUF folders with sizes, moves those files into the app models folder by type, and stops scanning the old folders. A separate button deletes the leftover folders only after confirmation. ComfyUI models stay where they are.

### Later

- Agent tools: Web, Files, Shell, Screenshot, and the rest of the Locally Uncensored tools row, with clear permission prompts.
- Docs side panel for PDF, DOCX, and TXT.
- Plugins still later: group chat, Caveman, Neurons, and reverse engineering. Personas and add-on tools shipped in v0.8.
- Think, reasoning effort, Phone, and Small-Model.
- Built-in Create recipes, once import is reliable: Image tools, Video and 3D Generate modes (text, image, and multiview), plus Animate, Extend, and the rest of the agreed sub-options.
- macOS and Linux, near the end, not right after v0.1.

App awareness shipped in v0.1.3. Do not build it again.

### Last: Smart context helper

The last milestone, after Create, the model browser, Benchmark, voice, code, desktop control, and the Mac and Linux builds. Docs only until that slice is started.

When a chat hits the context limit on a local model, raise that model's context as far as VRAM allows, including KV-cache quantization if that is what makes a larger window fit. Restart the bundled server and resume the reply. If the context cannot go higher, show a plain-English popup that says why, such as VRAM full, and offer three choices: summarize and continue, start a fresh chat, or switch to a cloud model.

Done when a local chat that runs out of context either continues in a larger window on its own, or stops with that popup and those three choices.

## Decisions

1. App name: Central LLM Interface App.
2. Stack: Tauri 2 with React and TypeScript, llama.cpp as the default local runtime, and Ollama as an extra local and cloud backend. Decided by Jules, changeable. Rationale: Tauri stays lighter than Electron while local models and ComfyUI already use memory, and llama.cpp runs the GGUF files Johno already uses without adding a second model manager.
3. Bundle a CUDA llama-server with the app and auto-start it. Settings can still point at a custom server URL. Decided by Jules, changeable. Rationale: a simple Windows installer should just work, without a separate llama.cpp setup, and a Settings override still covers an existing server.
4. GitHub repo named after the app, Central-LLM-Interface-App, and public.
5. Windows only for now. macOS and Linux are one of the very last steps, not part of v0.1 and not the step right after it.
6. Keep Create for v0.2 as planned. Import and auto-generated inputs come first in that milestone. Built-in recipes follow once import is solid.
7. Downloaded GGUF chat models live in the app's own folder, not in the ComfyUI folder, so ComfyUI's files stay untouched.
8. Chat plugins come later, not in v0.1.
9. Ship a simple Windows installer: a standard setup that adds a Start menu shortcut and an uninstaller. The alternative was a portable zip you unpack yourself, or building the app from source with Rust and Node.

## Notes for cloud agents

- Treat this page as the source of truth. If something about Locally Uncensored is not written here, do not invent it.
- Give Johno player and user-perspective direction in the app: clear next actions, not micro hand-holding, and no walls of jargon.
- One slice per run. Stop at that slice's acceptance line. Do not start the next slice unless he asks.
- Windows only, including CI and build artifacts. Do not add macOS or Linux targets until that last-steps milestone. Budget for an RTX 5070 with 12 GB of VRAM. Default batch size to 1 on Create runs.
- Bundle and auto-start llama-server. Put downloaded chat GGUFs in the app's own folder, never in the ComfyUI folder.
- Do not implement chat plugins in v0.1.
- Never add a git-pull or Update ComfyUI action for Desktop-managed installs.
- Never store API keys in source, logs, or plaintext config.
- Product choices are in the Decisions section. If one would change the current slice, ask before overriding it.
