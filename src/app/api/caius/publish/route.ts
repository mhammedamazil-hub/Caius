import { randomUUID } from "node:crypto";
import { eq } from "drizzle-orm";
import { db } from "@/db";
import { ready } from "@/db/ready";
import { published } from "@/db/schema";

export const dynamic = "force-dynamic";

const MAX = 2 * 1024 * 1024;
const fail = (status: number, error: string) => Response.json({ error }, { status });

/** Share an artifact by link, update what the link shows, or take the link away with an empty body. */
export async function POST(request: Request) {
  if (request.headers.get("x-caius") !== "1") return fail(403, "This request did not come from Caius.");
  const v = (await request.json().catch(() => null)) as Record<string, unknown> | null;
  const word = (k: string) => (typeof v?.[k] === "string" ? (v[k] as string) : "");
  const [source, name, kind, body] = [word("source"), word("name").slice(0, 200), word("kind").slice(0, 20), word("body")];
  if (source.length < 40 || source.length > 200) return fail(400, "Unknown artifact.");
  if (body.length > MAX) return fail(413, "This artifact is too large to share.");
  await ready();
  if (!body) {
    await db.delete(published).where(eq(published.source, source));
    return Response.json({ id: null });
  }
  const [old] = await db.select({ id: published.id }).from(published).where(eq(published.source, source));
  const id = old?.id ?? randomUUID();
  const row = { source, name, kind, body, updatedAt: new Date() };
  await db.insert(published).values({ id, ...row }).onConflictDoUpdate({ target: published.id, set: row });
  return Response.json({ id });
}
