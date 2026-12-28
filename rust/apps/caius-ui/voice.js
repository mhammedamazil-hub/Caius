// Speech to text on this device. Whisper runs inside the page; no audio is ever sent anywhere.
// The model itself is downloaded from Hugging Face the first time and then kept by the browser.
const MODELS = { tiny: "onnx-community/whisper-tiny", base: "onnx-community/whisper-base" };
let loaded = null; // { size, run }
let session = null; // { recorder, stream, chunks }

async function engine(size, progress) {
  if (loaded?.size === size) return loaded.run;
  const { pipeline, env } = await import("./voice/transformers.js");
  env.allowLocalModels = false;
  env.backends.onnx.wasm.wasmPaths = new URL("./voice/", import.meta.url).href;
  env.backends.onnx.wasm.numThreads = globalThis.crossOriginIsolated ? Math.min(4, navigator.hardwareConcurrency || 1) : 1;
  const files = new Map();
  const run = await pipeline("automatic-speech-recognition", MODELS[size] ?? MODELS.tiny, {
    dtype: "q8",
    device: "wasm",
    progress_callback: (p) => {
      if (p.status !== "progress" || !p.total) return;
      files.set(p.file, [p.loaded, p.total]);
      let [have, all] = [0, 0];
      for (const [l, t] of files.values()) [have, all] = [have + l, all + t];
      progress(`Downloading the voice model, once: ${Math.round((have / all) * 100)}%`);
    },
  });
  loaded = { size, run };
  return run;
}

function release() {
  session?.stream.getTracks().forEach((t) => t.stop());
  session = null;
}

/** Ask for the microphone and start recording. */
export async function start() {
  if (session) return;
  if (!navigator.mediaDevices?.getUserMedia || !globalThis.MediaRecorder) {
    throw new Error("This window cannot use the microphone. On Linux the system web view may lack it; use the web version in a browser instead.");
  }
  let stream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, noiseSuppression: true, echoCancellation: true } });
  } catch (e) {
    const none = e?.name === "NotFoundError";
    throw new Error(none ? "No microphone was found." : "The microphone is not allowed. Allow it in your browser or system settings and try again.");
  }
  const recorder = new MediaRecorder(stream);
  const chunks = [];
  recorder.ondataavailable = (e) => e.data.size && chunks.push(e.data);
  recorder.start(1000);
  session = { recorder, stream, chunks };
}

/** Throw the recording away. */
export function cancel() {
  if (session && session.recorder.state !== "inactive") session.recorder.stop();
  release();
}

/** Stop recording and return what was said. */
export async function finish(size, progress) {
  if (!session) return "";
  const { recorder, chunks } = session;
  if (recorder.state !== "inactive") {
    await new Promise((done) => {
      recorder.onstop = done;
      recorder.stop();
    });
  }
  release();
  return transcribe(new Blob(chunks, { type: recorder.mimeType }), size, progress);
}

export async function transcribe(blob, size, progress) {
  progress("Getting the voice model ready…");
  // Whisper expects 16 kHz mono. The context resamples while decoding.
  const context = new AudioContext({ sampleRate: 16000 });
  let audio;
  try {
    audio = (await context.decodeAudioData(await blob.arrayBuffer())).getChannelData(0);
  } catch {
    throw new Error("The recording was empty. Hold on a little longer and try again.");
  } finally {
    context.close();
  }
  if (audio.reduce((m, x) => Math.max(m, Math.abs(x)), 0) < 0.005) throw new Error("Nothing was heard. Check that the right microphone is on.");
  let run;
  try {
    run = await engine(size, progress);
  } catch (e) {
    loaded = null;
    throw new Error(`The voice model could not be loaded. It needs the internet once. (${e?.message ?? e})`);
  }
  progress("Writing down what you said…");
  const out = await run(audio, { chunk_length_s: 30, stride_length_s: 5 });
  return (out.text ?? "").trim();
}
