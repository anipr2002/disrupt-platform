/**
 * The roles a person or key has in an organisation, which the platform's server reads
 * from each token (`crates/platform-server/src/auth.rs`): a viewer lists and reads
 * recordings, a member also adds devices and uploads, an admin also deletes and reads the
 * audit log, and makes and revokes the organisation's API keys. An owner, whoever made
 * the organisation, is an admin to the server.
 */
import { createAccessControl } from "better-auth/plugins/access";
import {
  adminAc,
  defaultStatements,
  memberAc,
  ownerAc,
} from "better-auth/plugins/organization/access";

const statements = {
  ...defaultStatements,
  apiKey: ["create", "read", "update", "delete"],
} as const;

export const ac = createAccessControl(statements);

const keys = { apiKey: ["create", "read", "update", "delete"] } as const;

export const roles = {
  owner: ac.newRole({ ...ownerAc.statements, ...keys }),
  admin: ac.newRole({ ...adminAc.statements, ...keys }),
  member: ac.newRole({ ...memberAc.statements }),
  viewer: ac.newRole({}),
};

/** The roles the server knows, least first. */
export const PLATFORM_ROLES = ["viewer", "member", "admin"] as const;
export type PlatformRole = (typeof PLATFORM_ROLES)[number];

/**
 * The role a member's `role` field gives on the platform: Better Auth keeps several as
 * `admin,member`, and the most a member has is what counts. Nothing the server knows
 * gives none.
 */
export function platformRole(stored: string): PlatformRole | null {
  let best: PlatformRole | null = null;
  for (const raw of stored.split(",")) {
    const name = raw.trim() === "owner" ? "admin" : raw.trim();
    const at = PLATFORM_ROLES.indexOf(name as PlatformRole);
    if (at >= 0 && (best === null || at > PLATFORM_ROLES.indexOf(best))) {
      best = PLATFORM_ROLES[at];
    }
  }
  return best;
}
