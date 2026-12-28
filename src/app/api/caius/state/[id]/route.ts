import { db } from "@/db";
import { ready } from "@/db/ready";
import { workspaces } from "@/db/schema";
import { eq } from "drizzle-orm";

export const dynamic = "force-dynamic";

const MAX_BYTES = 4 * 1024 * 1024;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

type Context = { params: Promise<{ id: string }> };

const fail = (status: number, error: string) => Response.json({ error }, { status });

// The random id is made by the browser and works like a key: only its owner knows it.
export async function GET(_: Request, { params }: Context) {
  const { id } = await params;
  if (!UUID.test(id)) return fail(400, "bad id");
  try {
    await ready();
    const [row] = await db.select().from(workspaces).where(eq(workspaces.id, id));
    if (!row) return new Response(null, { status: 204 });
    return Response.json(row.state, { headers: { "cache-control": "no-store" } });
  } catch (e) {
    console.error("caius state read failed", e);
    return fail(500, "could not read");
  }
}

export async function PUT(request: Request, { params }: Context) {
  const { id } = await params;
  if (!UUID.test(id)) return fail(400, "bad id");
  if (Number(request.headers.get("content-length") ?? 0) > MAX_BYTES) return fail(413, "too large");
  const raw = await request.text();
  if (raw.length > MAX_BYTES) return fail(413, "too large");
  let state: unknown;
  try {
    // PostgreSQL cannot store the NUL character inside jsonb.
    state = JSON.parse(raw.replaceAll("\\u0000", ""));
  } catch {
    return fail(400, "not JSON");
  }
  if (typeof state !== "object" || state === null || !("chats" in state)) return fail(400, "not a state");
  try {
    await ready();
    const updatedAt = new Date();
    await db
      .insert(workspaces)
      .values({ id, state, updatedAt })
      .onConflictDoUpdate({ target: workspaces.id, set: { state, updatedAt } });
    return Response.json({ ok: true });
  } catch (e) {
    console.error("caius state write failed", e);
    return fail(500, "could not save");
  }
}
