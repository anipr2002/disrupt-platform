/**
 * The first admin and the organisation, made from the environment the first time the
 * service starts, since sign-up is closed: the organisation with the ID the platform's
 * server is given (`DISRUPT_PLATFORM_ORGANIZATION`), and its owner. Nothing is changed
 * once they are there, so a password changed since is kept.
 */
import type { Auth } from "./auth.ts";

export interface Bootstrap {
  /** The organisation's ID, which the server is given too. */
  organizationId: string;
  /** Its name, as people see it. */
  organizationName: string;
  /** The first admin's email and password. */
  email: string;
  password: string;
}

/** Makes what is missing of `wanted`, saying what it made. */
export async function bootstrap(
  auth: Auth,
  wanted: Bootstrap,
): Promise<string[]> {
  const context = await auth.$context;
  const adapter = context.adapter;
  const made: string[] = [];
  let user = await context.internalAdapter.findUserByEmail(wanted.email);
  if (!user) {
    if (wanted.password.length < 8) {
      throw new Error("the first admin's password needs at least 8 characters");
    }
    const created = await context.internalAdapter.createUser(
      {
        email: wanted.email,
        name: wanted.email.split("@")[0] ?? wanted.email,
        emailVerified: true,
      },
      { method: "email-password" },
    );
    await context.internalAdapter.linkAccount({
      userId: created.id,
      providerId: "credential",
      accountId: created.id,
      password: await context.password.hash(wanted.password),
    });
    user = { user: created, accounts: [] };
    made.push(`the admin ${wanted.email}`);
  }
  const organization = await adapter.findOne({
    model: "organization",
    where: [{ field: "id", value: wanted.organizationId }],
  });
  if (!organization) {
    await adapter.create({
      model: "organization",
      forceAllowId: true,
      data: {
        id: wanted.organizationId,
        name: wanted.organizationName,
        slug: wanted.organizationId,
        createdAt: new Date(),
      },
    });
    made.push(
      `the organisation ${wanted.organizationName} (${wanted.organizationId})`,
    );
  }
  const member = await adapter.findOne({
    model: "member",
    where: [
      { field: "organizationId", value: wanted.organizationId },
      { field: "userId", value: user.user.id },
    ],
  });
  if (!member) {
    await adapter.create({
      model: "member",
      data: {
        organizationId: wanted.organizationId,
        userId: user.user.id,
        role: "owner",
        createdAt: new Date(),
      },
    });
    made.push(`${wanted.email} as its owner`);
  }
  return made;
}
