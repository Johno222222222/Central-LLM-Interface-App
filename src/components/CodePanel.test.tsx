import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { PendingEditsBar } from "./CodePanel";
import type { CodeProposal } from "../types";

const makeProposal = (id: string, path: string, original: string, proposed: string): CodeProposal => ({
  id,
  path,
  diff: `--- a/${path}\n+++ b/${path}\n@@ -1,0 +1,1 @@\n+${proposed}`,
  hunks: [{ oldStart: 1, lines: [{ kind: "add", text: proposed }] }],
  original,
  proposed,
});

describe("PendingEditsBar", () => {
  it("renders nothing when there are no pending edits", () => {
    const html = renderToStaticMarkup(
      <PendingEditsBar
        edits={[]}
        selectedPath=""
        busy={false}
        onSelect={vi.fn()}
        onResolve={vi.fn()}
        onResolveAll={vi.fn()}
      />,
    );
    expect(html).toBe("");
  });

  it("renders brand-new staged files with a New badge and Accept/Reject controls", () => {
    const readmeEdit = makeProposal("edit-1", "README.md", "", "# Shadow Chronicles");
    const html = renderToStaticMarkup(
      <PendingEditsBar
        edits={[readmeEdit]}
        selectedPath="README.md"
        busy={false}
        onSelect={vi.fn()}
        onResolve={vi.fn()}
        onResolveAll={vi.fn()}
      />,
    );
    expect(html).toContain("Pending edits (1)");
    expect(html).toContain("README.md");
    expect(html).toContain("New");
    expect(html).toContain("Accept");
    expect(html).toContain("Reject");
    expect(html).not.toContain("Accept all");
  });

  it("shows Accept all and Reject all when multiple edits are queued", () => {
    const first = makeProposal("edit-1", "README.md", "", "# Overview");
    const second = makeProposal("edit-2", "Chapter_00_Pilot/Script.md", "# v1", "# v2");
    const html = renderToStaticMarkup(
      <PendingEditsBar
        edits={[first, second]}
        selectedPath="README.md"
        busy={false}
        onSelect={vi.fn()}
        onResolve={vi.fn()}
        onResolveAll={vi.fn()}
      />,
    );
    expect(html).toContain("Pending edits (2)");
    expect(html).toContain("Accept all");
    expect(html).toContain("Reject all");
    expect(html).toContain("Chapter_00_Pilot/Script.md");
  });
});
