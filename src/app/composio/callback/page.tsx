import type { Metadata } from "next";
import Finish from "./finish";

export const metadata: Metadata = { title: "Back to Caius", referrer: "no-referrer" };

type Props = { searchParams: Promise<Record<string, string | string[] | undefined>> };

/** Composio sends the browser here after someone signed in to their own account. */
export default async function CallbackPage({ searchParams }: Props) {
  const q = await searchParams;
  const one = (k: string) => (typeof q[k] === "string" ? q[k] : "");
  return <Finish code={one("code")} state={one("state")} refused={one("error_description") || one("error")} />;
}
