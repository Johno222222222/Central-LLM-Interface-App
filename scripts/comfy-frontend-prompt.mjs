// Converts official templates with ComfyUI's own app.graphToPrompt and checks
// that POST /prompt accepts them. Run while ComfyUI is already up:
//   COMFY_ORIGIN=http://127.0.0.1:8188 node scripts/comfy-frontend-prompt.mjs
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, mkdirSync, writeFileSync, copyFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const origin = process.env.COMFY_ORIGIN || "http://127.0.0.1:8188";
const modelsRoot = process.env.COMFY_MODELS || "/tmp/ComfyUI/models";
const inputRoot = process.env.COMFY_INPUT || "/tmp/ComfyUI/input";
const tinyPng = join(tmpdir(), "cllm-tiny.png");
const tinyMp4 = join(tmpdir(), "cllm-tiny.mp4");
writeFileSync(
  tinyPng,
  Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAF0lEQVR4nGP4z8BAEiJN9aiGUQ1DSgMAkPn/Afnh+ngAAAAASUVORK5CYII=",
    "base64",
  ),
);
try {
  execFileSync("ffmpeg", ["-y", "-f", "lavfi", "-i", "color=c=red:s=16x16:d=0.2", "-pix_fmt", "yuv420p", tinyMp4], { stdio: "ignore" });
} catch {
  writeFileSync(tinyMp4, Buffer.alloc(32));
}
const root = process.env.COMFY_TEMPLATES ||
  "/home/ubuntu/.local/lib/python3.12/site-packages/comfyui_workflow_templates_json/templates";
const templates = [
  ["Pixal3D", "3d_pixal3d_trellis2_image_to_model.json"],
  ["Tripo splat", "3d_triposplat_image_to_gaussian_splat.json"],
  ["ACE Step 1.5", "audio_ace_step_1_5_checkpoint.json"],
  ["FastVideo H3 t2v", "video_fastvideo_fasth3_t2v.json"],
  ["FastVideo H3 i2v", "video_fastvideo_fasth3_i2v.json"],
  ["FastVideo H3 ref2v", "video_fasth3_ominiref_r2v.json"],
  ["Capybara edit", "Image_capybara_v0_1_image_edit.json"],
  ["Frame interpolation", "utility_video_frame_interpolation.json"],
  ["RelayVSR", "utility_relayvsr_video_x2_upscale.json"],
  ["SAM3 segment", "utility_image_segment_sam3.json"],
  ["SAM3 video", "utility_video_segment_sam3.json"],
  ["Depth Anything 3", "utility_depth_anything3_image_depth_estimation.json"],
  ["SDPose single", "utility_sdpose_ood_image_to_pose.json"],
  ["SDPose multi", "utility_sdpose_multi_person.json"],
  ["Qwen Multiview", "template_qwen_multiangle.app.json"],
  ["MoGe", "utility_moge_depth_estimation.json"],
  ["Hunyuan 1.5", "video_hunyuan_video_1.5_720p_i2v.json"],
  ["VOID inpaint", "utility_void_video_inpainting.json"],
].map(([name, file]) => ({ name, file: `${root}/${file}` }));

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
  "controlnet",
  "clip_vision",
  "style_models",
  "detection",
  "sams",
  "ultralytics",
  "insightface",
  "photomaker",
  "ipadapter",
  "animatediff_models",
  "animatediff_motion_lora",
  "vae_approx",
  "frame_interpolation",
  "optical_flow",
  "geometry_estimation",
  "background_removal",
];

function stubModels(prompt) {
  const names = new Set();
  const media = new Set();
  const text = JSON.stringify(prompt);
  for (const match of text.matchAll(/([A-Za-z0-9_./+-]+\.(?:safetensors|ckpt|pt|pth|bin|gguf))/g)) {
    names.add(match[1].split("/").pop());
  }
  for (const match of text.matchAll(/([A-Za-z0-9_./+-]+\.(?:png|jpe?g|webp|mp4|webm|gif))/gi)) {
    media.add(match[1].split("/").pop());
  }
  mkdirSync(inputRoot, { recursive: true });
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
  for (const name of media) {
    const dest = join(inputRoot, name);
    const lower = name.toLowerCase();
    copyFileSync(lower.endsWith(".mp4") || lower.endsWith(".webm") || lower.endsWith(".gif") ? tinyMp4 : tinyPng, dest);
  }
}

async function chrome() {
  const profile = mkdtempSync(join(tmpdir(), "comfy-chrome-"));
  const chrome = spawn(
    "google-chrome",
    ["--headless=new", "--disable-gpu", "--no-sandbox", "--remote-debugging-port=9333", `--user-data-dir=${profile}`, "about:blank"],
    { stdio: "ignore" },
  );
  let version;
  for (let attempt = 0; attempt < 40; attempt += 1) {
    try {
      version = await (await fetch("http://127.0.0.1:9333/json/version")).json();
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
          let workflow = window.__workflow;
          if (workflow && workflow.workflow && workflow.workflow.nodes && !workflow.nodes) workflow = workflow.workflow;
          await window.app.loadGraphData(workflow, true, false);
          const root = window.app.rootGraph || window.app.graph;
          const visit = (graph) => {
            const nodes = (graph && (graph._nodes || graph.nodes)) || [];
            for (const node of nodes) {
              for (const widget of node.widgets || []) {
                if (widget && typeof widget.beforeQueued === "function") {
                  try { widget.beforeQueued({ isPartialExecution: false }); } catch { /* widget callback */ }
                }
              }
              if (node && node.subgraph) visit(node.subgraph);
            }
          };
          visit(root);
          const converted = await window.app.graphToPrompt(root);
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
    const primitives = Object.entries(prompt)
      .filter(([, node]) => String(node.class_type || "").toLowerCase().startsWith("primitive"))
      .map(([id, node]) => `${node.class_type} ${id}`);
    if (primitives.length) console.log(`  primitives kept for inlining: ${primitives.join(", ")}`);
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
console.log("Every listed template was accepted by /prompt with no node_errors.");
