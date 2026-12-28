import type { NextConfig } from "next";

// The Rust server is read from a file while the app runs, so it has to be packed as well.
const outputFileTracingIncludes = {
  "/api/cloud/[...path]": ["./src/server/caius_server_bg.wasm"],
  "/setup/[os]": ["./src/server/caius_server_bg.wasm"],
};

// The release workflow packs a version that runs without node_modules.
const nextConfig: NextConfig = {
  outputFileTracingIncludes,
  ...(process.env.NEXT_OUTPUT === "standalone" ? { output: "standalone" } : {}),
};

export default nextConfig;
