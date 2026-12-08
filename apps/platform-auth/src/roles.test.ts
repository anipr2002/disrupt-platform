import { describe, expect, it } from "vitest";
import { platformRole } from "./roles.ts";

describe("platformRole", () => {
  it("should take an owner as an admin", () => {
    expect(platformRole("owner")).toBe("admin");
  });

  it("should take the most of several roles", () => {
    expect(platformRole("viewer, admin,member")).toBe("admin");
    expect(platformRole("viewer,member")).toBe("member");
  });

  it("should give none for roles the platform does not know", () => {
    expect(platformRole("auditor")).toBeNull();
    expect(platformRole("")).toBeNull();
  });
});
