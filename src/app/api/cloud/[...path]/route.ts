import { answer } from "@/lib/host";

export const dynamic = "force-dynamic";
export const maxDuration = 600;

const MAX_BYTES = 12 * 1024 * 1024;

type Context = { params: Promise<{ path: string[] }> };

/** Everything here is decided by Rust: see rust/apps/caius-server. */
async function pass(request: Request, { params }: Context) {
  if (Number(request.headers.get("content-length") ?? 0) > MAX_BYTES) return Response.json({ error: "This message is too large." }, { status: 413 });
  try {
    return await answer(request, (await params).path.join("/"));
  } catch (e) {
    console.error("cloud request failed", e);
    return Response.json({ error: "The server could not do this. Try again." }, { status: 500 });
  }
}

export { pass as GET, pass as POST };
