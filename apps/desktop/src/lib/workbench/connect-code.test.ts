import { describe, expect, it } from "vitest";
import { readConnectCode } from "./connect-code";

// The snippets below are shaped like the ones on the CONNECT tab of the Viam app, with
// "Include API key" turned on.

const PYTHON = `
async def connect():
    opts = RobotClient.Options.with_api_key(
        # Replace "<API-KEY>" (including brackets) with your machine's API key
        api_key='s3cret-value',
        # Replace "<API-KEY-ID>" (including brackets) with your machine's API key ID
        api_key_id='key-id-1'
    )
    return await RobotClient.at_address('rover-main.abc123.viam.cloud', opts)
`;

const TYPESCRIPT = `
const host = "rover-main.abc123.viam.cloud";

const machine = await VIAM.createRobotClient({
  host,
  credentials: {
    type: "api-key",
    /* Replace "<API-KEY>" (including brackets) with your machine's API key */
    payload: "s3cret-value",
    /* Replace "<API-KEY-ID>" (including brackets) with your machine's API key ID */
    authEntity: "key-id-1",
  },
  signalingAddress: "https://app.viam.com:443",
});
`;

const GO = `
machine, err := client.New(
    context.Background(),
    "rover-main.abc123.viam.cloud",
    logger,
    client.WithDialOptions(rpc.WithEntityCredentials(
    /* Replace "<API-KEY-ID>" (including brackets) with your machine's API key ID */
    "key-id-1",
    rpc.Credentials{
        Type:    rpc.CredentialsTypeAPIKey,
        /* Replace "<API-KEY>" (including brackets) with your machine's API key */
        Payload: "s3cret-value",
    })),
)
`;

const WHOLE = {
  address: "rover-main.abc123.viam.cloud",
  key: { id: "key-id-1", key: "s3cret-value" },
};

describe("readConnectCode", () => {
  it("reads the address and key from Python", () => {
    expect(readConnectCode(PYTHON)).toEqual(WHOLE);
  });

  it("reads the address and key from TypeScript", () => {
    expect(readConnectCode(TYPESCRIPT)).toEqual(WHOLE);
  });

  it("reads the address and key from Go", () => {
    expect(readConnectCode(GO)).toEqual(WHOLE);
  });

  it("reads a key from the viam CLI's login command", () => {
    expect(
      readConnectCode(
        "viam login api-key --key-id key-id-1 --key s3cret-value",
      ),
    ).toEqual({ address: null, key: WHOLE.key });
  });

  it("reads a key from labelled lines", () => {
    expect(
      readConnectCode("API key ID: key-id-1\nAPI key: s3cret-value"),
    ).toEqual({ address: null, key: WHOLE.key });
  });

  it("reads a key from the CLI's 'Key ID' and 'Key Value' lines", () => {
    expect(
      readConnectCode(
        "Successfully created key:\nKey ID: key-id-1\nKey Value: s3cret-value",
      ),
    ).toEqual({ address: null, key: WHOLE.key });
  });

  it("leaves the key out when the snippet still has its placeholders", () => {
    const hidden = PYTHON.replace("s3cret-value", "<API-KEY>").replace(
      "key-id-1",
      "<API-KEY-ID>",
    );

    expect(readConnectCode(hidden)).toEqual({
      address: WHOLE.address,
      key: null,
    });
  });

  it("leaves the key out when only half of it is there", () => {
    expect(readConnectCode("api_key_id='key-id-1'")).toEqual({
      address: null,
      key: null,
    });
  });

  it("finds nothing in a plain address", () => {
    expect(readConnectCode("192.168.1.42:8080")).toBeNull();
  });

  it("finds nothing in text that is not a connect code", () => {
    expect(readConnectCode("hello there")).toBeNull();
  });
});
