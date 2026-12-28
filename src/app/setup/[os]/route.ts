import { origin, script } from "@/lib/host";

export const dynamic = "force-dynamic";

type Context = { params: Promise<{ os: string }> };

/** The setup script for one kind of computer, with this server's address and a pairing code inside. */
export async function GET(request: Request, { params }: Context) {
  const { os } = await params;
  const text = script(os, origin(request), new URL(request.url).searchParams.get("code") ?? "");
  if (!text) return new Response("Unknown system or code.\n", { status: 404 });
  const headers: Record<string, string> = { "content-type": "text/plain; charset=utf-8", "cache-control": "no-store" };
  if (os === "windows") headers["content-disposition"] = 'attachment; filename="Caius Setup.cmd"';
  return new Response(text, { headers });
}
