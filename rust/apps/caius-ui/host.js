// What differs between the desktop window (Tauri), the Android app and a browser page.
const phone = window.CaiusAndroid; // A message port the Android app gives only to its own page.
const onAndroid = (navigator.userAgent || "").includes("CaiusAndroid");
let androidFolder = null;
try { androidFolder = localStorage.getItem("caius-android-folder"); } catch {}
const tell = (what, more = {}) => phone?.postMessage(JSON.stringify({ do: what, ...more }));
const desk = window.__TAURI__?.core;
const waiting = new Map();
const early = [];
let listener = null;
let next = 1;
let popup = null;

function deliver(raw) {
  if (listener) listener(raw);
  else early.push(raw);
}

/** Called by the Android app with one JSON event. */
window.caiusEvent = (raw) => {
  const e = JSON.parse(raw);
  if (e.kind !== "reply") return deliver(raw);
  const w = waiting.get(e.request);
  waiting.delete(e.request);
  if (e.ok) w?.done(JSON.stringify(e.data ?? null));
  else w?.fail(e.error || "The request failed.");
};

// The page that ends a sign-in in another tab reports here. It only says "look now": the
// result always comes from Composio.
if (!phone && !desk && "BroadcastChannel" in window) {
  new BroadcastChannel("caius-composio").onmessage = (e) =>
    deliver(JSON.stringify({ kind: "composio_return", account: String(e.data?.account ?? ""), ok: e.data?.ok === true }));
}

// The same news from a window this page opened, which also works while Caius is shown in a frame.
addEventListener("message", async (e) => {
  const m = e.data;
  if (e.origin === location.origin && m?.caius === "composio") {
    if (m.code) deliver(JSON.stringify({ kind: "composio_code", code: String(m.code), state: String(m.state) }));
    else deliver(JSON.stringify({ kind: "composio_return", account: "", ok: m.ok === true }));
    return;
  }
  // Artifacts may ask for their own storage and for the model. Which one asks is told by its frame, not by its words.
  if (m?.caius !== "ask" || !artifact) return;
  const frame = [...document.querySelectorAll("iframe[data-artifact]")].find((f) => f.contentWindow === e.source);
  if (!frame) return;
  const { id, what, key, value, prompt } = m;
  const answer = JSON.parse(await artifact(JSON.stringify({ artifact: frame.dataset.artifact, what, key, value, prompt })));
  e.source.postMessage({ caius: "answer", id, ...answer }, "*");
});

/** The folder of this computer that Caius may use, chosen by the user in the browser's own dialog. */
let folder = null;
const place = async (path, create) => {
  const parts = path.split("/").filter(Boolean);
  const name = parts.pop();
  let dir = folder;
  for (const p of parts) dir = await dir.getDirectoryHandle(p, { create });
  return [dir, name];
};
const files = {
  async pick() {
    folder = await window.showDirectoryPicker({ mode: "readwrite" });
    return folder.name;
  },
  async list() {
    const out = [];
    const walk = async (dir, at, depth) => {
      for await (const [name, h] of dir.entries()) {
        if (out.length >= 400) return;
        if (name.startsWith(".") || name === "node_modules") continue;
        if (h.kind === "directory") {
          if (depth < 5) await walk(h, `${at}${name}/`, depth + 1);
        } else out.push(`${at}${name} (${(await h.getFile()).size} bytes)`);
      }
    };
    await walk(folder, "", 0);
    return out.join("\n") || "The working folder is empty.";
  },
  async read(path) {
    const [dir, name] = await place(path);
    const file = await (await dir.getFileHandle(name)).getFile();
    if (file.size > 512 * 1024) throw new Error(`${path} is larger than 512 KB.`);
    const text = await file.text();
    if (text.includes("\0")) throw new Error(`${path} is not a text file.`);
    return text;
  },
  async write(path, text) {
    const [dir, name] = await place(path, true);
    const w = await (await dir.getFileHandle(name, { create: true })).createWritable();
    await w.write(text);
    await w.close();
    return "";
  },
  async delete(path) {
    const [dir, name] = await place(path);
    await dir.removeEntry(name);
    return "";
  },
};
let artifact = null;

const request = (what, more) =>
  new Promise((done, fail) => {
    const id = `r${next++}`;
    waiting.set(id, { done, fail });
    tell(what, { id, ...more });
  });

window.caiusHost = {
  phone: () => Boolean(phone),
  /** `local`: answered by the phone itself. Otherwise by the paired computer. */
  ask: (raw, local) => request("ask", { raw, local }),
  listen(f) {
    listener = f;
    early.splice(0).forEach(f);
  },
  ready: () => tell("ready"),
  /** Browsers only open a tab during a click, so one is opened before the address is known. */
  prepare() {
    if (phone || desk || onAndroid) return;
    const [w, h] = [Math.min(560, screen.availWidth), Math.min(760, screen.availHeight)];
    const [x, y] = [screenX + Math.max(0, (outerWidth - w) / 2), screenY + Math.max(0, (outerHeight - h) / 2)];
    popup = window.open("about:blank", "caius-sign-in", `popup,width=${w},height=${h},left=${x},top=${y}`);
    // Shown until the address is known.
    if (popup) {
      popup.document.title = "Caius";
      popup.document.body.style.cssText = "margin:0;display:grid;place-items:center;height:100vh;background:#131314;color:#a4a4ab;font:15px system-ui";
      popup.document.body.textContent = "One moment\u2026";
    }
  },
  closePage() {
    popup?.close();
    popup = null;
  },
  pageOpen: () => onAndroid || Boolean(popup && !popup.closed),
  framed: () => window.self !== window.top,
  signIn(url) {
    if (phone || desk || onAndroid) return this.open(url);
    if (popup && !popup.closed) popup.location.replace(url);
    else popup = window.open(url, "_blank");
  },
  onArtifact: (f) => (artifact = f),
  folderCan: () => onAndroid || ("showDirectoryPicker" in window && window.self === window.top),
  folderName: () => (onAndroid ? androidFolder ?? "" : folder?.name ?? ""),
  folderDrop: () => {
    folder = null;
    androidFolder = null;
    if (onAndroid) { try { localStorage.removeItem("caius-android-folder"); } catch {} }
  },
  folder: async (what, path, text) => {
    if (onAndroid) {
      const r = await fetch("/android/folder", { method: "POST", headers: { "content-type": "application/json", "x-caius": "1" }, body: JSON.stringify({ what, path, text }) });
      const t = await r.text();
      if (!r.ok) { let why = t; try { why = JSON.parse(t).error || t; } catch {} throw new Error(why); }
      if (what === "pick" || what === "info") {
        androidFolder = t;
        try { localStorage.setItem("caius-android-folder", t); } catch {}
      }
      return t;
    }
    return files[what](path, text);
  },
  abandon() {
    popup?.close();
    popup = null;
  },
  open(url) {
    if (onAndroid) {
      fetch("/android/open", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ url }) }).catch(() => {});
      return;
    }
    if (phone) tell("open", { url });
    else if (desk) desk.invoke("open_url", { url });
    else if (popup && !popup.closed) {
      // The window keeps its link to this page, because only then may this page close it afterwards.
      popup.location.replace(url);
    } else window.open(url, "_blank", "noopener");
  },
  /** Bring the window back after a sign-in elsewhere. */
  focus() {
    if (desk) desk.invoke("focus");
  },
  unpair: () => tell("unpair"),
  computer: () => (phone && decodeURIComponent(location.hash.slice(1))) || "your computer",
  /** `f` answers Android's Back button: true if there was something to go back from. */
  onBack: (f) => (window.caiusBack = f),
  /**
   * A picture as a data address, at most 1568 pixels a side, which is as much as models look at.
   * Drawing it again also drops what cameras hide in a photo, such as the place it was taken.
   */
  async picture(file) {
    const bitmap = await createImageBitmap(file);
    const scale = Math.min(1, 1568 / Math.max(bitmap.width, bitmap.height));
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(bitmap.width * scale));
    canvas.height = Math.max(1, Math.round(bitmap.height * scale));
    const c = canvas.getContext("2d");
    c.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    if (file.type === "image/png") {
      const png = canvas.toDataURL("image/png");
      if (png.length < 1.5e6) return png;
    }
    // JPEG has no transparency, so put white behind it.
    c.globalCompositeOperation = "destination-over";
    c.fillStyle = "#fff";
    c.fillRect(0, 0, canvas.width, canvas.height);
    return canvas.toDataURL("image/jpeg", 0.85);
  },
  /** "granted", "denied", "default" or "unsupported". */
  async allowNotices() {
    if (phone) return JSON.parse(await request("notices"));
    if (!("Notification" in window)) return "unsupported";
    return Notification.requestPermission();
  },
  notify(title, body) {
    if (!document.hidden) return;
    if (phone) tell("notify", { title, body });
    else if ("Notification" in window && Notification.permission === "granted") new Notification(title, { body, icon: "icon.svg" });
  },
  voiceStart: async () => (await import("./voice.js")).start(),
  voiceStop: async (size, progress) => (await import("./voice.js")).finish(size, progress),
  voiceCancel: async () => (await import("./voice.js")).cancel(),
};
