import { eq } from "drizzle-orm";
import { db } from "@/db";
import { ready } from "@/db/ready";
import { published } from "@/db/schema";

export const dynamic = "force-dynamic";

type Context = { params: Promise<{ id: string }> };

/** A shared artifact. The sandbox gives it no origin, so it cannot touch Caius or its cookies. */
export async function GET(_: Request, { params }: Context) {
  const { id } = await params;
  const gone = new Response("This artifact is not shared any more.", { status: 404 });
  if (!/^[0-9a-f-]{36}$/.test(id)) return gone;
  await ready();
  const [row] = await db.select().from(published).where(eq(published.id, id));
  if (!row) return gone;
  return new Response(row.body, {
    headers: {
      "content-type": row.kind === "svg" ? "image/svg+xml" : "text/html; charset=utf-8",
      "content-security-policy":
        "sandbox allow-scripts allow-forms allow-modals allow-popups; default-src 'none'; script-src 'unsafe-inline' https://cdnjs.cloudflare.com https://cdn.jsdelivr.net; style-src 'unsafe-inline' https://fonts.googleapis.com; font-src data: https://fonts.gstatic.com; img-src data: blob: https:; media-src data: blob:",
      "x-content-type-options": "nosniff",
      "referrer-policy": "no-referrer",
      "cache-control": "no-store",
    },
  });
}
