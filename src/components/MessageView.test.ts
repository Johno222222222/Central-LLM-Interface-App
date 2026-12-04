import { describe, expect, it } from "vitest";
import { planCardMeta } from "./MessageView";

describe("planCardMeta", () => {
  it("returns null outside planMode", () => {
    expect(planCardMeta(false, "pending", false)).toBeNull();
    expect(planCardMeta(undefined, "audit", false)).toBeNull();
  });

  it("renders a read-only Audit card without approval actions when planState is audit", () => {
    expect(planCardMeta(true, "audit", true)).toEqual({
      isAudit: true,
      label: "Audit · Inspecting (read-only)",
      showActions: false,
    });
    expect(planCardMeta(true, "audit", false)).toEqual({
      isAudit: true,
      label: "Audit · Complete",
      showActions: false,
    });
  });

  it("renders Plan card states and actions appropriately", () => {
    expect(planCardMeta(true, "pending", false)).toEqual({
      isAudit: false,
      label: "Plan · Ready for review",
      showActions: true,
    });
    expect(planCardMeta(true, "approved", false)).toEqual({
      isAudit: false,
      label: "Plan · Approved",
      showActions: false,
    });
    expect(planCardMeta(true, "revised", false)).toEqual({
      isAudit: false,
      label: "Plan · Revised",
      showActions: true,
    });
  });
});
