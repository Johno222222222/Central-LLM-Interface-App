// Converts official templates with ComfyUI's own app.graphToPrompt and checks
// that POST /prompt accepts them. Run while ComfyUI is already up:
//   COMFY_ORIGIN=http://127.0.0.1:8188 node scripts/comfy-frontend-prompt.mjs
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const origin = process.env.COMFY_ORIGIN || "http://127.0.0.1:8188";
const modelsRoot = process.env.COMFY_MODELS || "/tmp/ComfyUI/models";
const templates = [
  {
    name: "Qwen Image 2.1 Turbo text-to-image",
    file: process.env.QWEN_TEMPLATE ||
      "/home/ubuntu/.local/lib/python3.12/site-packages/comfyui_workflow_templates_json/templates/image_qwen_image_2_1_turbo_t2i.json",
  },
  {
    name: "ACE Step 1.5",
    file: process.env.ACE_TEMPLATE ||
      "/home/ubuntu/.local/lib/python3.12/site-packages/comfyui_workflow_templates_json/templates/audio_ace_step_1_5_checkpoint.json",
  },
  {
    name: "LTX 2 text-to-video",
    file: process.env.VIDEO_TEMPLATE ||
      "/home/ubuntu/.local/lib/python3.12/site-packages/comfyui_workflow_templates_json/templates/video_ltx2_t2v_distilled.json",
  },
];

const folders = [
  "checkpoints",
  "diffusion_models",
  "text_encoders",
  "clip",
  "clip_vision",
  "vae",
  "loras",
  "unet",
  "upscale_models",
  "latent_upscale_models",
  "audio_encoders",
  "embeddings",
  "model_patches",
];

function stubModels(prompt) {
  const names = new Set();
  const text = JSON.stringify(prompt);
  for (const match of text.matchAll(/([A-Za-z0-9_./+-]+\.(?:safetensors|ckpt|pt|pth|bin|gguf))/g)) {
    names.add(match[1].split("/").pop());
  }
  for (const folder of folders) mkdirSync(join(modelsRoot, folder), { recursive: true });
  for (const name of names) {
    for (const folder of folders) {
      const path = join(modelsRoot, folder, name);
      try {
        writeFileSync(path, "");
      } catch {
        // A folder may not be writable. The prompt check reports a missing file.
      }
    }
  }
}

async function chrome() {
  const profile = mkdtempSync(join(tmpdir(), "comfy-chrome-"));
  const chrome = spawn(
    "google-chrome",
    ["--headless=new", "--disable-gpu", "--remote-debugging-port=9222", `--user-data-dir=${profile}`, "about:blank"],
    { stdio: "ignore" },
  );
  let version;
  for (let attempt = 0; attempt < 40; attempt += 1) {
    try {
      version = await (await fetch("http://127.0.0.1:9222/json/version")).json();
      break;
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
  }
  if (!version) throw new Error("Chrome did not open a debugging port.");
  const browser = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    browser.addEventListener("open", resolve);
    browser.addEventListener("error", reject);
  });
  let id = 0;
  const pending = new Map();
  browser.addEventListener("message", (event) => {
    const message = JSON.parse(event.data);
    if (message.id && pending.has(message.id)) {
      pending.get(message.id)(message);
      pending.delete(message.id);
    }
  });
  function send(method, params = {}, sessionId) {
    const messageId = ++id;
    return new Promise((resolve) => {
      pending.set(messageId, resolve);
      browser.send(JSON.stringify({ id: messageId, method, params, sessionId }));
    });
  }
  const { result: target } = await send("Target.createTarget", { url: origin });
  const { result: attached } = await send("Target.attachToTarget", { targetId: target.targetId, flatten: true });
  const session = attached.sessionId;
  await send("Runtime.enable", {}, session);
  const deadline = Date.now() + 60000;
  while (Date.now() < deadline) {
    const ready = await send(
      "Runtime.evaluate",
      { expression: "Boolean(window.app && window.app.loadGraphData && window.app.graphToPrompt)", returnByValue: true },
      session,
    );
    if (ready.result?.result?.value === true) break;
    await new Promise((resolve) => setTimeout(resolve, 400));
  }
  return {
    chrome,
    async convert(workflow) {
      const expression = `window.__workflow = ${JSON.stringify(workflow)};
        (async () => {
          await window.app.loadGraphData(window.__workflow);
          const converted = await window.app.graphToPrompt();
          if (!converted || !converted.output) throw new Error("ComfyUI did not return an API prompt.");
          return converted.output;
        })()`;
      const reply = await send(
        "Runtime.evaluate",
        { expression, awaitPromise: true, returnByValue: true },
        session,
      );
      if (reply.result?.exceptionDetails) {
        throw new Error(JSON.stringify(reply.result.exceptionDetails).slice(0, 500));
      }
      return reply.result?.result?.value;
    },
    async close() {
      browser.close();
      chrome.kill();
    },
  };
}

async function queue(prompt) {
  const response = await fetch(`${origin}/prompt`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ prompt, client_id: "central-llm-test" }),
  });
  const body = await response.json();
  if (body.prompt_id) {
    await fetch(`${origin}/interrupt`, { method: "POST" }).catch(() => {});
  }
  return { status: response.status, body };
}

const page = await chrome();
const failures = [];
try {
  for (const template of templates) {
    const workflow = JSON.parse(readFileSync(template.file, "utf8"));
    const prompt = await page.convert(workflow);
    const classTypes = Object.values(prompt).map((node) => node.class_type);
    if (classTypes.includes("PrimitiveNode") || classTypes.includes("Reroute") || classTypes.includes("Note")) {
      failures.push(`${template.name}: frontend node leaked into the prompt (${classTypes.filter((item) => ["PrimitiveNode", "Reroute", "Note"].includes(item)).join(", ")})`);
      continue;
    }
    stubModels(prompt);
    const queued = await queue(prompt);
    const errors = queued.body.node_errors && Object.keys(queued.body.node_errors).length > 0;
    if (!queued.body.prompt_id || errors) {
      failures.push(`${template.name}: HTTP ${queued.status} ${JSON.stringify(queued.body).slice(0, 800)}`);
    } else {
      console.log(`accepted ${template.name} (${Object.keys(prompt).length} nodes)`);
    }
  }
} finally {
  await page.close();
}
if (failures.length) {
  console.error(failures.join("\n\n"));
  process.exit(1);
}
console.log("All three templates were accepted by /prompt with no node_errors.");
