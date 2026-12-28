"use client";

import { useEffect, useRef, useState } from "react";

type Props = { code: string; state: string; refused: string };

/**
 * Completes the sign-in. Only the browser that started it can: the server checks the state against its session.
 * If Caius runs inside a frame its session is not visible here, so the code goes to the window that opened this one.
 */
export default function Finish({ code, state, refused }: Props) {
  const [told, setTold] = useState(refused ? "The sign-in was not completed." : "Finishing the sign-in…");
  const [bad, setBad] = useState(Boolean(refused));
  const once = useRef(false);

  useEffect(() => {
    if (once.current) return;
    once.current = true;
    // The code works once. It should not stay in the history.
    history.replaceState(null, "", location.pathname);
    const opener = window.opener as Window | null;
    // Told once, or Caius would take the second message for the end of the next step.
    const tell = (message: object) => {
      if (opener) return opener.postMessage({ caius: "composio", ...message }, location.origin);
      if (!("BroadcastChannel" in window)) return;
      const channel = new BroadcastChannel("caius-composio");
      channel.postMessage(message);
      channel.close();
    };
    const end = (ok: boolean, text: string) => {
      setBad(!ok);
      setTold(text);
      // Caius uses this window again for the app that is connected next, and closes it afterwards.
      if (ok) setTimeout(() => window.close(), opener ? 15_000 : 900);
    };
    (async () => {
      if (!code) return tell({ ok: false });
      const answer = await fetch("/api/cloud/composio/finish", {
        method: "POST",
        headers: { "content-type": "application/json", "x-caius": "1" },
        body: JSON.stringify({ code, state }),
      }).catch(() => null);
      if (answer?.ok) {
        tell({ ok: true });
        return end(true, "Your Composio account is linked. You can go back to Caius.");
      }
      if (answer?.status === 409 && opener) {
        tell({ code, state });
        return end(true, "Signed in. Caius finishes the rest in its own window.");
      }
      const why = ((await answer?.json().catch(() => null)) as { error?: string } | null)?.error;
      tell({ ok: false });
      end(false, `${why ?? "The server did not answer."} Open Caius in its own tab and connect there.`);
    })();
  }, [code, state]);

  return (
    <main className="back">
      <h1>{bad ? "Not linked yet" : "Composio"}</h1>
      <p role="status">{told}</p>
      <button className="btn go" onClick={() => window.close()}>
        Close this window
      </button>
    </main>
  );
}
