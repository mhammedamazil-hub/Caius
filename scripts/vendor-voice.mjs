// Copies the local speech engine into public/caius/voice. Run it only to update the engine:
//   npm i --no-save @huggingface/transformers@4.3.2 && node scripts/vendor-voice.mjs
// Transformers.js (Apache-2.0) runs Whisper on ONNX Runtime Web (MIT), all inside the page.
import { cp, mkdir, readFile, writeFile } from "node:fs/promises";

const to = "public/caius/voice";
const hf = "node_modules/@huggingface/transformers";
const ort = "node_modules/onnxruntime-web";
await mkdir(to, { recursive: true });

// Bare imports do not resolve in a page, and an import map would need an inline script.
let js = await readFile(`${hf}/dist/transformers.web.min.js`, "utf8");
js = js.replace(/from"onnxruntime-(web\/webgpu|web|common)"/g, 'from"./ort.wasm.min.mjs"');
if (/from"[^.]/.test(js)) throw new Error("an import is not bundled");
await writeFile(`${to}/transformers.js`, js);
for (const f of ["ort.wasm.min.mjs", "ort-wasm-simd-threaded.mjs", "ort-wasm-simd-threaded.wasm"]) {
  await cp(`${ort}/dist/${f}`, `${to}/${f}`);
}
await cp(`${hf}/LICENSE`, `${to}/LICENSE-transformers.txt`);
