import { describe, expect, it } from "vitest";
import { isSourceField, resolveSource } from "./mediaSource";

describe("comfy source resolver", () => {
  it("turns a bare filename into a Comfy input view url", () => {
    const resolved = resolveSource("angry_broccoli.png", "http://127.0.0.1:8188", "image");
    expect(resolved).toEqual({
      mode: "url",
      url: "http://127.0.0.1:8188/view?filename=angry_broccoli.png&type=input",
      kind: "image",
    });
  });

  it("splits a subfolder and filename", () => {
    const resolved = resolveSource("clips/drinking_unicorn.mp4", "http://127.0.0.1:8188/", "image");
    expect(resolved).toEqual({
      mode: "url",
      url: "http://127.0.0.1:8188/view?filename=drinking_unicorn.mp4&type=input&subfolder=clips",
      kind: "video",
    });
  });

  it("keeps an absolute path for the asset protocol", () => {
    const resolved = resolveSource("D:\\ComfyUI\\input\\snowboarder.mp4", "http://127.0.0.1:8188", "video");
    expect(resolved).toEqual({
      mode: "file",
      path: "D:\\ComfyUI\\input\\snowboarder.mp4",
      kind: "video",
    });
  });

  it("treats a File widget and a VHS video widget as sources", () => {
    expect(isSourceField({ name: "file", kind: "other", label: "File" }, "empty_room_assembly.mp4")).toBe("video");
    expect(isSourceField({ name: "video", kind: "video", classType: "VHS_LoadVideo" }, "drinking_unicorn.mp4")).toBe("video");
    expect(isSourceField({ name: "image", kind: "image", classType: "LoadImage" }, "angry_broccoli.png")).toBe("image");
    expect(isSourceField({ name: "text", kind: "text", label: "Prompt" }, "a red boat.png in the harbor")).toBeNull();
  });
});
