"use client";

import { useEffect, useState } from "react";
import { SPLASH } from "./splash";

const HOST = { __html: "" };
const OPENING = { __html: SPLASH };

/** An empty element that the Rust interface (public/caius) fills. React never renders inside it. */
export default function CaiusHost() {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    // The mark appears from here on. Rust waits until it is complete.
    const splash = document.getElementById("splash");
    if (splash) splash.dataset.at ??= String(Date.now());
    if (document.querySelector("script[data-caius]")) return;
    const script = document.createElement("script");
    script.type = "module";
    script.src = "/caius/boot.js";
    script.dataset.caius = "";
    script.onerror = () => {
      splash?.remove();
      setFailed(true);
    };
    document.body.append(script);
  }, []);

  return (
    <>
      <div id="splash" aria-hidden="true" suppressHydrationWarning dangerouslySetInnerHTML={OPENING} />
      <div id="caius" suppressHydrationWarning dangerouslySetInnerHTML={HOST} />
      {failed && <p role="alert">Caius could not load. Reload the page to try again.</p>}
      <noscript>Caius needs JavaScript and WebAssembly.</noscript>
    </>
  );
}
