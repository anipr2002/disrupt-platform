/**
 * Better Auth as the platform uses it: people sign in with an email and a password
 * (sign-up is closed: the first admin is made from the environment, `bootstrap.ts`,
 * and others are invited), belong to organisations with a role (`roles.ts`), sign in a
 * program on another device with a code (device authorization, RFC 8628), and make API
 * keys that belong to an organisation, for robots, CI and scripts. Its keys sign the
 * tokens the platform's server checks (`/api/auth/jwks`), handed out by `token.ts`.
 */
import { apiKey } from "@better-auth/api-key";
import { betterAuth } from "better-auth";
import {
  bearer,
  deviceAuthorization,
  jwt,
  organization,
} from "better-auth/plugins";
import type { Pool } from "pg";
import { audit } from "./audit.ts";
import { ac, roles } from "./roles.ts";

/** The program that signs in on another device: the app's engine. */
export const DEVICE_CLIENT_ID = "disrupt-app";

export interface AuthSettings {
  /** The shared database. */
  pool: Pool;
  /** Where people reach this service, such as `http://127.0.0.1:4894`. */
  baseURL: string;
  /** At least 32 characters, kept secret: it encrypts the signing keys at rest. */
  secret: string;
  /** How often a program waiting for its code to be typed may ask: 5 s unless given. */
  pollInterval?: `${number}s`;
}

export function makeAuth({
  pool,
  baseURL,
  secret,
  pollInterval = "5s",
}: AuthSettings) {
  return betterAuth({
    appName: "Disrupt platform",
    baseURL,
    secret,
    database: pool,
    emailAndPassword: { enabled: true, disableSignUp: true },
    // Requests come from the app's engine and from this service's own pages, never
    // from another site.
    trustedOrigins: [baseURL],
    plugins: [
      organization({ ac, roles, allowUserToCreateOrganization: false }),
      // The plugin's own tokens keep its default audience (this service's address), so
      // the server, which wants `disrupt-platform`, never takes one; only `token.ts`
      // gives tokens for the server.
      jwt(),
      bearer(),
      deviceAuthorization({
        verificationUri: "/device",
        expiresIn: "10m",
        interval: pollInterval,
        validateClient: (clientId) => clientId === DEVICE_CLIENT_ID,
      }),
      apiKey({
        references: "organization",
        enableMetadata: true,
        defaultPrefix: "dsp_",
        rateLimit: { enabled: false },
      }),
    ],
    databaseHooks: {
      session: {
        create: {
          after: async (session) => {
            await audit(pool, session.userId, "sign-in", null, {
              userAgent: session.userAgent ?? null,
            });
          },
        },
      },
    },
  });
}

export type Auth = ReturnType<typeof makeAuth>;
