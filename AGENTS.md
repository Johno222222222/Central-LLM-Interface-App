# Central LLM Interface App — Project Rules

## Hardware & Local Model Routing (12 GB VRAM)
- Never assume two heavy local GGUF models can stay resident in VRAM simultaneously. Multi-model handoffs and specialist subagents must use sequential VRAM swapping (`local_subagent_vram_swap`) so one model unloads before the next loads.
- Attaching an image must auto-switch to the largest available local vision model when the active model lacks vision support, and ComfyUI generation/editing requests must route through the hard-wired image/editor workflow policies rather than freeform improvisation.

## Model Identity & Database Safety
- Keep custom user model labels in `model_prefs.display_name`; never mutate underlying canonical `modelId` identifiers.
- Always back up `C:\Users\borna\AppData\Roaming\app.central-llm-interface\studio.db` before running direct SQLite migrations or seeding, and verify `PRAGMA integrity_check == ok` after installs or DB operations.

## UI Layout & Chat Scroll Invariants
- Keep workspace screens (2-pane Settings quick-nav, Benchmark split cards, Chat thread) bounded to viewport height with internal scrolling rather than stretching the outer page.
- Chat auto-scroll (`.messages-wrap` / `.messages`) must detach immediately when the user scrolls up (wheel up or scrollbar drag) without fighting incoming streaming tokens, and re-attach on clicking the floating scroll-to-bottom button, returning near bottom (`<= 48px`), sending, retrying, or switching chats.
