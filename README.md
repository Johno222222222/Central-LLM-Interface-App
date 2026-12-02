# Central LLM Interface App

A personal Windows desktop app for local and hosted chat, ComfyUI Create, a GGUF model browser, a local benchmark, local voice, desktop control, plugins, agents, memory, and a knowledge base. The app version is 0.8.0. The full plan is in [docs/SPEC.md](docs/SPEC.md).

## Install on Windows

1. Open the latest successful run of the **CI** workflow on GitHub.
2. Download the **windows-installer** artifact.
3. Run the setup file (`Central LLM Interface App_0.8.0_x64-setup.exe`). It installs for the current user, adds a Start menu shortcut, and includes an uninstaller. You can run it while the app is open. The setup stops the app, llama-server, whisper-cli, and piper before it replaces files, so `llama.dll` is not left locked.
4. Start **Central LLM Interface App** from the Start menu.

You do not need Rust, Node, or a separate llama.cpp install. The setup includes a CUDA llama-server build (CUDA 13.5) so an RTX 5070 can run GGUF models. That binary comes from [llama.cpp](https://github.com/ggml-org/llama.cpp) (MIT). The pinned build is `b12887`. `qwen35` (Qwen3.5) has been supported since llama.cpp b7973; this pin is a current CUDA 13.5 Windows build.

WebView2 is installed by the setup if Windows does not already have it.

## First chat

1. Put `.gguf` chat models in the models folder. Settings shows the path and can open it. That folder belongs to this app. Leave the ComfyUI models folder alone.
2. Open Chat, pick the model, and send a message. The app starts llama-server for you.
3. For OpenAI, Anthropic, Gemini, DeepSeek, or OpenRouter, open Settings, paste a key, and choose **Test connection**. Keys are saved in Windows Credential Manager. They are not written to a file, and the app does not show a saved key again.

If you already run llama-server yourself, paste its URL under **Local runtime** and choose **Save and restart**. Leave the URL empty to use the bundled server.

**Unload all models** in the model picker frees the model the local server has loaded.

## What v0.1 includes

- Top menu: Chat, Create, Benchmark, Models, Settings. Benchmark is still a placeholder. There is no Compare section and no Voice tab.
- Chat: conversation list, streaming replies, markdown and code, context meter, sampling (temperature, top P, max tokens, think budget, custom parameters), Think and reasoning effort, image attach, and a model picker grouped by provider and family.
- Code and Voice are on the composer and stay off until a later version.
- Chats are stored on this computer and are still there after a restart.
- Appearance is dark by default. Light and system are in Settings.
- Tools, from the composer: web search (Brave, your own key), web fetch, files in folders you approve, shell with a yes on each command, screenshot, and MCP servers from Settings. Shell and Files start off.
- Extra GGUF folders in Settings, scanned in place. Import from Locally Uncensored fills in that app's model folder when it can find it.

## What v0.1.2 adds

- Local context follows the card and the model. A 9B Q4 on 12 GB is about 32K. Each model has a slider in Settings and next to the token pill. The pill shows that window, and changing it restarts the bundled server.
- Screenshot, shell, and MCP do not flash a console window. A whole drive approved for Files covers every folder on it.
- A matching mmproj GGUF beside a vision model is picked up automatically. A picture sent to a text-only model gets a clear message.
- An empty account (HTTP 402) says which provider is out of credit.
- Hover a message for Copy. User messages can be edited and resent. Assistant messages can be retried, branched, or marked up or down. Export feedback is in Settings.

App tools, on by default in the Tools menu, let a chat read the open tab, settings, models, chats, and the local server. A settings change shows the old and new value and waits for Approve. It cannot see or write API keys, and it cannot turn on Shell or Files.

Each assistant reply shows a live timer while it is working, including thinking and each tool call. When it ends, the line says Done, Stopped, Cut off (context limit or max tokens), or Error.

Create imports a ComfyUI workflow and files it under Image, Video, Music, or 3D. Start ComfyUI Desktop first. In Settings, set the host, port (usually 8188), and the install path, then choose Check connection. The default path is `C:\Users\borna\AppData\Local\Comfy-Desktop\ComfyUI-Installs\ComfyUI\ComfyUI`. There is no Update ComfyUI button. Notes, reroutes, and subgraph UUIDs are not reported as missing custom nodes. Built-in recipes come later.

The chat input keeps Send on the right. Think, Tools, Effort, Code, Voice, and Sampling sit on the top row, next to the context counter.

Ollama is in Settings. Local Ollama uses `http://127.0.0.1:11434` with no key. Ollama Cloud uses the Ollama Cloud key row; the key is saved in Windows Credential Manager and is not shown again. Cloud models can also be used through a signed-in local Ollama app as `:cloud` names.

Models lists installed chat GGUFs, local Ollama models, and Image, Video, and LoRA files. Get new searches Hugging Face for GGUF files and downloads them into the app models folder, not ComfyUI's. The quant picker starts at Q4_K_M or higher, not IQ2.

The last milestone is the smart context helper. Desktop control stays later.

## Run from source

On Windows, install Node.js 22, the Rust stable toolchain, and the Visual Studio C++ build tools. Then:

```powershell
npm install
npm run tauri dev
```

`tauri dev` uses a llama-server only if one is already bundled or you set a custom URL in Settings. To bundle the CUDA server the same way CI does:

```powershell
./scripts/fetch-llama-server.ps1
npm run tauri build
```

The setup file is written under `src-tauri/target/release/bundle/nsis/`.

Checks:

```powershell
npm run lint
npm run typecheck
npm test
cargo test --workspace
```

CI on GitHub runs those checks and builds the Windows installer. It does not build macOS or Linux.

## Where things live

| | |
| --- | --- |
| Chats and settings | The app data folder, in `studio.db` |
| API keys | Windows Credential Manager, service name `Central LLM Interface App` |
| GGUF models | The models folder shown in Settings |
| llama-server log | `llama-server.log` in the app data folder |

## Not in this version

Built-in Create recipes, chat plugins, and Mac or Linux builds. Those are later milestones in the spec. Desktop control is in v0.7: the Desktop toggle sees the primary monitor and asks before each click, key, or typed text. There is no hands-off mode.
