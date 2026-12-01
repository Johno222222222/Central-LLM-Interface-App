import { describe, expect, it } from "vitest";
import { encodeWav } from "./wav";

describe("wav encoder", () => {
  it("writes a 16-bit mono header", () => {
    const wav = encodeWav(new Float32Array([0, 0.5, -0.5]), 16000);
    const text = String.fromCharCode(...wav.slice(0, 4));
    expect(text).toBe("RIFF");
    expect(wav.length).toBe(44 + 6);
  });
});
