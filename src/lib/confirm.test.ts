import { describe, expect, it } from "vitest";
import { deleteAfterYes } from "./confirm";

describe("delete confirmation", () => {
  it("leaves the thread alone until Yes, including while the dialog is still open", async () => {
    let deleted = false;
    let resolveAnswer: (value: boolean) => void = () => {};
    const answer = new Promise<boolean>((resolve) => {
      resolveAnswer = resolve;
    });
    const running = deleteAfterYes(answer, async () => {
      deleted = true;
    });
    await Promise.resolve();
    expect(deleted).toBe(false);
    resolveAnswer(false);
    await expect(running).resolves.toBe(false);
    expect(deleted).toBe(false);
  });

  it("deletes only after Yes", async () => {
    const removed: string[] = [];
    const yes = deleteAfterYes(Promise.resolve(true), async () => {
      removed.push("chat");
    });
    await expect(yes).resolves.toBe(true);
    expect(removed).toEqual(["chat"]);
  });
});
