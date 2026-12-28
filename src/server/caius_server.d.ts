/** Made by `cargo xtask server` from rust/apps/caius-server. */
export function initSync(from: { module: BufferSource | WebAssembly.Module }): unknown;
export function handle(request: Request, path: string, origin: string, host: unknown): Promise<Response>;
export function setup(os: string, origin: string, code: string): string | undefined;
