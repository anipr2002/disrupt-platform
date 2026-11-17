/**
 * Code that reaches a machine with Viam's own SDKs, for the Connect page: a program
 * that connects and lists what is on the machine, ready to run.
 *
 * Every choice here was tried against a real viam-server, with and without TLS and an
 * API key (`docs/learnings.md`), and the end-to-end tests run the code this writes:
 *
 * - Straight to the machine, never WebRTC through Viam's cloud, as this app does.
 * - TLS when the machine offers it, plain gRPC when not, as a machine run from a local
 *   file offers none.
 * - The key's ID is written in; the key itself is read from `VIAM_API_KEY`, so it is
 *   never shown here and never pasted into a file.
 * - Python with a key uses the SDK's own dialer: its direct one fails to send a key
 *   over plain gRPC (viam-sdk 0.85.2).
 */

export const SDK_LANGUAGES = ["python", "go"] as const;
export type SdkLanguage = (typeof SDK_LANGUAGES)[number];

/** What the code is for: where the machine is, and the ID of its key, if it takes one. */
export interface SdkTarget {
  address: string;
  keyId: string | null;
}

/** Each language as people name it, its file, how to get the SDK, and the version tried. */
export const SDK_WORDS: Record<
  SdkLanguage,
  { name: string; file: string; install: string; tried: string }
> = {
  python: {
    name: "Python",
    file: "main.py",
    install: "pip install viam-sdk",
    tried: "viam-sdk 0.85.2",
  },
  go: {
    name: "Go",
    file: "main.go",
    install: "go get go.viam.com/rdk",
    tried: "go.viam.com/rdk v1.16.0",
  },
};

/** `text` as a string literal both Python and Go read the same way. */
const quoted = (text: string) => JSON.stringify(text);

/** A program in `language` that connects to `target` and prints what is on it. */
export function sdkCode(language: SdkLanguage, target: SdkTarget): string {
  return language === "python" ? python(target) : go(target);
}

function python({ address, keyId }: SdkTarget): string {
  const dial =
    keyId === null
      ? `        dial_options=DialOptions(
            # Straight to the machine, not through Viam's cloud.
            disable_webrtc=True,
            # TLS if the machine offers it, plain gRPC if not.
            allow_insecure_downgrade=True,
        )`
      : `        dial_options=DialOptions(
            auth_entity=${quoted(keyId)},
            credentials=Credentials(type="api-key", payload=os.environ["VIAM_API_KEY"]),
            # The key may go over plain gRPC when the machine offers no TLS.
            allow_insecure_with_creds_downgrade=True,
        )`;
  const imports =
    keyId === null
      ? `import asyncio

from viam.robot.client import RobotClient
from viam.rpc.dial import DialOptions`
      : `import asyncio
import os

from viam.robot.client import RobotClient
from viam.rpc.dial import Credentials, DialOptions`;
  return `${imports}


async def main():
    options = RobotClient.Options(
${dial}
    )
    machine = await RobotClient.at_address(${quoted(address)}, options)
    for name in machine.resource_names:
        print(f"{name.namespace}:{name.type}:{name.subtype}/{name.name}")
    await machine.close()


asyncio.run(main())
`;
}

function go({ address, keyId }: SdkTarget): string {
  const key =
    keyId === null
      ? ""
      : `
			// The key may go over plain gRPC when the machine offers no TLS.
			rpc.WithAllowInsecureWithCredentialsDowngrade(),
			rpc.WithEntityCredentials(${quoted(keyId)}, rpc.Credentials{
				Type:    rpc.CredentialsTypeAPIKey,
				Payload: os.Getenv("VIAM_API_KEY"),
			}),`;
  const os = keyId === null ? "" : `\n\t"os"`;
  return `package main

import (
	"context"
	"fmt"${os}

	"go.viam.com/rdk/logging"
	"go.viam.com/rdk/robot/client"
	"go.viam.com/utils/rpc"
)

func main() {
	ctx := context.Background()
	machine, err := client.New(ctx, ${quoted(address)}, logging.NewLogger("client"),
		client.WithDialOptions(
			// Straight to the machine, not through Viam's cloud.
			rpc.WithWebRTCOptions(rpc.DialWebRTCOptions{Disable: true}),
			// TLS if the machine offers it, plain gRPC if not.
			rpc.WithAllowInsecureDowngrade(),${key}
		),
	)
	if err != nil {
		panic(err)
	}
	defer machine.Close(ctx)
	for _, name := range machine.ResourceNames() {
		fmt.Println(name)
	}
}
`;
}
