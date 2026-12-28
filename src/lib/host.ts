import { and, eq } from "drizzle-orm";
import { lookup } from "node:dns/promises";
import { readFileSync } from "node:fs";
import path from "node:path";
import { db } from "@/db";
import { ready } from "@/db/ready";
import { vault } from "@/db/schema";
import { handle, initSync, setup } from "@/server/caius_server.js";

let started = false;

/** Load the Rust server (rust/apps/caius-server) once per process. */
function start() {
  if (started) return;
  initSync({ module: readFileSync(path.join(process.cwd(), "src/server/caius_server_bg.wasm")) });
  started = true;
}

const row = (owner: string, kind: string, id: string) => and(eq(vault.owner, owner), eq(vault.kind, kind), eq(vault.id, id));

/** All the Rust server needs from outside: sealed rows, host names and settings. */
const host = {
  async get(owner: string, kind: string, id: string) {
    const [r] = await db.select({ sealed: vault.sealed }).from(vault).where(row(owner, kind, id));
    return r?.sealed ?? null;
  },
  async list(owner: string, kind: string) {
    const rows = await db.select({ id: vault.id, sealed: vault.sealed }).from(vault).where(and(eq(vault.owner, owner), eq(vault.kind, kind)));
    return JSON.stringify(rows.map((r) => [r.id, r.sealed]));
  },
  async put(owner: string, kind: string, id: string, sealed: string) {
    const updatedAt = new Date();
    await db
      .insert(vault)
      .values({ owner, kind, id, sealed, updatedAt })
      .onConflictDoUpdate({ target: [vault.owner, vault.kind, vault.id], set: { sealed, updatedAt } });
  },
  async del(owner: string, kind: string, id: string) {
    await db.delete(vault).where(row(owner, kind, id));
  },
  async lookup(name: string) {
    const found = await lookup(name, { all: true }).catch(() => []);
    return JSON.stringify(found.map((f) => f.address));
  },
  /** Optional extra secret, mixed into every key. */
  pepper: process.env.CAIUS_SECRET ?? "",
  /** Only for tests/: a mock of Composio, and model servers on this computer. */
  composio: process.env.CAIUS_TEST_COMPOSIO,
  testing: process.env.CAIUS_TEST === "1",
};

/**
 * This server's address as the visitor sees it, also behind a proxy. Sign-ins return to it and cookies depend on it.
 * A browser that says the request is same-origin has checked that its own words name this server.
 */
export function origin(request: Request): string {
  const own = request.headers.get("origin") ?? request.headers.get("referer");
  if (own && request.headers.get("sec-fetch-site") === "same-origin" && URL.canParse(own)) return new URL(own).origin;
  const first = (name: string) => request.headers.get(name)?.split(",")[0].trim();
  const name = first("x-forwarded-host") ?? first("host") ?? new URL(request.url).host;
  // Without a word from the proxy: everything but this computer is reached over https.
  const proto = first("x-forwarded-proto") ?? (/^(localhost|127\.|\[::1\])/.test(name) ? "http" : "https");
  return `${proto}://${name}`;
}

export async function answer(request: Request, where: string): Promise<Response> {
  start();
  await ready();
  return handle(request, where, origin(request), host);
}

export function script(os: string, from: string, code: string): string | undefined {
  start();
  return setup(os, from, code);
}
