import { describe, expect, it } from "vitest";
import type { Auth } from "./auth.ts";
import { devicePage } from "./pages.ts";

// Showing the form asks nothing of Better Auth.
const noAuth = {} as Auth;

describe("devicePage", () => {
  it("should fill in the code a link carries", async () => {
    const page = await devicePage(
      noAuth,
      new Request("http://127.0.0.1:4894/device?user_code=ABCD1234"),
    );

    expect(await page.text()).toContain('value="ABCD1234"');
  });

  it("should show a code with markup in it as text, never as markup", async () => {
    const page = await devicePage(
      noAuth,
      new Request(
        `http://127.0.0.1:4894/device?user_code=${encodeURIComponent('"><script>alert(1)</script>')}`,
      ),
    );

    const text = await page.text();
    expect(text).not.toContain("<script>");
    expect(text).toContain("&#34;&#62;&#60;script&#62;");
  });

  it("should forbid scripts and framing", async () => {
    const page = await devicePage(
      noAuth,
      new Request("http://127.0.0.1:4894/device"),
    );

    expect(page.headers.get("content-security-policy")).toContain(
      "default-src 'none'",
    );
    expect(page.headers.get("x-frame-options")).toBe("DENY");
  });
});
