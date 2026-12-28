// Set the look before the interface loads, so the page never flashes the wrong one.
import "./host.js";
const root = document.documentElement;
const saved = (key) => {
  try { return localStorage.getItem(`caius-${key}`); } catch { return null; }
};
const theme = saved("theme");
const dark = theme === "dark" || (theme !== "light" && matchMedia("(prefers-color-scheme: dark)").matches);
root.dataset.theme = dark ? "dark" : "light";
for (const key of ["font", "reply", "motion", "contrast"]) root.dataset[key] = saved(key) ?? "";
try {
  const { default: init } = await import("./caius-ui.js");
  await init({ module_or_path: new URL("./caius-ui_bg.wasm", import.meta.url) });
} catch (e) {
  // Nobody should be left in front of the opening screen.
  document.getElementById("splash")?.remove();
  const note = document.createElement("p");
  note.setAttribute("role", "alert");
  note.style.cssText = "max-width:34em;margin:20vh auto;padding:0 20px;text-align:center;font:16px/1.5 system-ui";
  note.textContent = "Caius could not start. Reload the page. If that does not help, update your browser: Caius needs WebAssembly.";
  document.body.append(note);
  throw e;
}
