import { describe, expect, it } from "vitest";
import { SDK_LANGUAGES, sdkCode } from "./sdk-code";

const plain = { address: "localhost:18080", keyId: null };
const keyed = { address: "pi.local:8080", keyId: "e2e-key-id" };

describe("sdkCode", () => {
  it("reaches the machine at its address in each language", () => {
    for (const language of SDK_LANGUAGES) {
      expect(sdkCode(language, plain)).toContain('"localhost:18080"');
    }
  });

  it("goes straight to the machine, with TLS if it has it and plain gRPC if not", () => {
    const python = sdkCode("python", plain);
    const go = sdkCode("go", plain);

    expect(python).toContain("disable_webrtc=True");
    expect(python).toContain("allow_insecure_downgrade=True");
    expect(go).toContain("rpc.DialWebRTCOptions{Disable: true}");
    expect(go).toContain("rpc.WithAllowInsecureDowngrade()");
  });

  it("names the key's ID and reads the key itself from the environment", () => {
    for (const language of SDK_LANGUAGES) {
      const code = sdkCode(language, keyed);

      expect(code).toContain('"e2e-key-id"');
      expect(code).toContain("VIAM_API_KEY");
    }
  });

  it("lets a key go over plain gRPC when the machine offers no TLS", () => {
    expect(sdkCode("python", keyed)).toContain(
      "allow_insecure_with_creds_downgrade=True",
    );
    expect(sdkCode("go", keyed)).toContain(
      "rpc.WithAllowInsecureWithCredentialsDowngrade()",
    );
  });

  it("leaves Python's own direct dialer alone with a key, which fails over plain gRPC", () => {
    expect(sdkCode("python", keyed)).not.toContain("disable_webrtc");
  });

  it("asks for no key and imports nothing for one when the machine takes none", () => {
    expect(sdkCode("python", plain)).not.toContain("VIAM_API_KEY");
    expect(sdkCode("go", plain)).not.toContain('"os"');
    expect(sdkCode("go", keyed)).toContain('"os"');
  });

  it("writes an address that needs escaping as a valid string", () => {
    expect(
      sdkCode("python", { address: 'odd"name:8080', keyId: null }),
    ).toContain('"odd\\"name:8080"');
  });

  it("indents Go with tabs, as gofmt does, and Python with four spaces", () => {
    expect(sdkCode("go", plain)).toMatch(/\n\tctx := context.Background\(\)/);
    expect(sdkCode("python", plain)).toMatch(/\n {4}options = /);
  });
});
