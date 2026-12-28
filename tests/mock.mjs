// Stands in for Composio's live MCP service and for a model provider, so the whole path can be
// tested without an account: OAuth with a client that registers itself, PKCE, Connect Links,
// event streams that begin with a comment, and streamed answers with tool calls.
import { createHash, randomUUID } from "node:crypto";
import { createServer } from "node:http";

const port = Number(process.env.MOCK_PORT ?? 4010);
const me = `http://127.0.0.1:${port}`;
const clients = new Map(), codes = new Map(), people = new Map(), tokens = new Map(), links = new Map();
export const log = [];

const read = (r) => new Promise((ok) => { let t = ""; r.on("data", (d) => (t += d)); r.on("end", () => ok(t)); });
const html = (a, body) => a.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><title>Mock</title><body style="font:18px system-ui;padding:3em">${body}`);
const json = (a, status, v) => a.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(v));
const grant = (who) => {
  const [access, refresh] = [`at_${randomUUID()}`, `rt_${randomUUID()}`];
  tokens.set(access, who); tokens.set(refresh, who);
  const id = `x.${Buffer.from(JSON.stringify({ email: who, name: "Test Person" })).toString("base64url")}.y`;
  return { access_token: access, refresh_token: refresh, id_token: id, expires_in: Number(process.env.MOCK_EXPIRES ?? 3600), token_type: "bearer" };
};

function manage(who, args) {
  const mine = people.get(who) ?? people.set(who, new Map()).get(who), results = {};
  for (const t of args.toolkits ?? []) {
    if (typeof t === "string") return { isError: true, text: "Invalid input: expected object, received string (invalid_type)" };
    if (t.action === "add") {
      const id = randomUUID().slice(0, 8);
      links.set(id, { who, app: t.name });
      results[t.name] = { toolkit: t.name, status: "initiated", redirect_url: `${me}/link/${id}`, instruction: "Open the link" };
    } else if (t.action === "remove") {
      mine.delete(t.name);
      results[t.name] = { toolkit: t.name, status: "removed" };
    } else {
      const a = mine.get(t.name);
      results[t.name] = { toolkit: t.name, status: a ? "active" : "not_connected", has_active_connection: Boolean(a), accounts: a ? [{ id: a, status: "ACTIVE", alias: who }] : [] };
    }
  }
  return { text: JSON.stringify({ successful: true, data: { message: "ok", results } }) };
}

const TOOLS = ["COMPOSIO_SEARCH_TOOLS", "COMPOSIO_GET_TOOL_SCHEMAS", "COMPOSIO_MULTI_EXECUTE_TOOL", "COMPOSIO_MANAGE_CONNECTIONS", "COMPOSIO_REMOTE_BASH_TOOL"];

const piece = (a, delta) => a.write(`data: ${JSON.stringify({ choices: [{ index: 0, delta }] })}\n\n`);
async function say(a, text) {
  for (let i = 0; i < text.length; i += 23) { piece(a, { content: text.slice(i, i + 23) }); await new Promise((r) => setTimeout(r, 4)); }
}
const call = (a, name, args) => piece(a, { tool_calls: [{ index: 0, id: `c_${randomUUID().slice(0, 6)}`, function: { name, arguments: JSON.stringify(args) } }] });

async function chat(a, v) {
  a.writeHead(200, { "content-type": "text/event-stream" });
  const last = v.messages.at(-1), names = (v.tools ?? []).map((t) => t.function.name);
  const asked = [...v.messages].reverse().find((m) => m.role === "user")?.content ?? "";
  const done = v.messages.slice(v.messages.findLastIndex((m) => m.role === "user") + 1).filter((m) => m.role === "tool");
  const run = (slug, args) => call(a, "COMPOSIO_MULTI_EXECUTE_TOOL", { tools: [{ tool_slug: slug, arguments: args }] });
  if (/fail/.test(asked)) a.write(`data: ${JSON.stringify({ error: { message: "The mock ran out of credit" } })}\n\n`);
  else if (/clock app/.test(asked)) await say(a, 'Here is a small clock.\n<artifact title="Clock" kind="html">\n<!doctype html><html><head><title>Clock</title></head><body style="font:60px system-ui;display:grid;place-items:center;height:90vh;background:#111;color:#8fb0ff"><b id="t">12:00</b><script>caius.storage.set("seen","yes").then(()=>caius.storage.get("seen")).then(v=>{t.textContent="saved: "+v})</script></body></html>\n</artifact>\nIt keeps the time.');
  else if (/tidy/.test(asked) && names.includes("write_file")) {
    if (done.length === 0) { await say(a, "I will look first.\n<steps>\n- [ ] Look at the files\n- [ ] Write the plan\n</steps>"); call(a, "list_files", {}); }
    else if (done.length === 1) { await say(a, "<steps>\n- [x] Look at the files\n- [ ] Write the plan\n</steps>"); call(a, "write_file", { path: "plan.md", text: "# Plan\n\n- Sort by year" }); }
    else await say(a, "<steps>\n- [x] Look at the files\n- [x] Write the plan\n</steps>The plan is in plan.md.");
  } else if (/read my mail/.test(asked) && names.includes("COMPOSIO_MULTI_EXECUTE_TOOL")) {
    if (!done.length) run("GMAIL_FETCH_EMAILS", { max_results: 3 }); else await say(a, `Your mail says: ${last.content.slice(0, 200)}`);
  } else if (/send a mail/.test(asked) && names.includes("COMPOSIO_MULTI_EXECUTE_TOOL")) {
    if (!done.length) run("GMAIL_SEND_EMAIL", { to: "a@b.c", subject: "Hi" }); else await say(a, `Result: ${last.content.slice(0, 120)}`);
  } else await say(a, `You said: ${typeof asked === "string" ? asked.slice(0, 200) : "a picture"}. The system prompt has ${v.messages[0].content.length} characters.`);
  a.write(`data: ${JSON.stringify({ choices: [{ index: 0, delta: {}, finish_reason: "stop" }], usage: { prompt_tokens: 900, completion_tokens: 60 } })}\n\ndata: [DONE]\n\n`);
  a.end();
}

createServer(async (r, a) => {
  const u = new URL(r.url, me), body = r.method === "POST" ? await read(r) : "";
  if (u.pathname === "/log") return json(a, 200, log);
  log.push({ path: u.pathname, auth: r.headers.authorization?.slice(0, 14), body: body.slice(0, 600) });
  if (u.pathname === "/oauth2/register") {
    const v = JSON.parse(body), id = `client_${randomUUID()}`;
    clients.set(id, v.redirect_uris);
    return json(a, 201, { client_id: id, ...v });
  }
  if (u.pathname === "/oauth/authorize") {
    const q = Object.fromEntries(u.searchParams);
    if (!clients.get(q.client_id)?.includes(q.redirect_uri) || q.code_challenge_method !== "S256") return html(a, "Bad request");
    const code = randomUUID();
    codes.set(code, q);
    const to = (s) => `${q.redirect_uri}?${s}&state=${encodeURIComponent(q.state)}`;
    return html(a, `<h1>Composio</h1><p>Sign in to your own account</p><a id="google" href="${to(`code=${code}`)}">Continue with Google</a> <a id="no" href="${to("error=access_denied")}">Cancel</a>`);
  }
  if (u.pathname === "/oauth2/token") {
    const f = new URLSearchParams(body);
    if (f.get("grant_type") === "refresh_token") return tokens.has(f.get("refresh_token")) ? json(a, 200, grant(tokens.get(f.get("refresh_token")))) : json(a, 400, { error: "invalid_grant" });
    const q = codes.get(f.get("code"));
    codes.delete(f.get("code"));
    const ok = q && q.client_id === f.get("client_id") && q.code_challenge === createHash("sha256").update(f.get("code_verifier") ?? "").digest("base64url");
    return ok ? json(a, 200, grant("person@example.com")) : json(a, 400, { error: "invalid_grant" });
  }
  if (u.pathname.startsWith("/link/")) {
    const l = links.get(u.pathname.slice(6));
    if (!l) return html(a, "This link has expired");
    if (u.searchParams.has("allow")) { (people.get(l.who) ?? people.set(l.who, new Map()).get(l.who)).set(l.app, `ca_${l.app}`); return html(a, "<h1>Connected</h1>You can close this window."); }
    return html(a, `<h1>${l.app}</h1><a id="allow" href="?allow=1">Allow access</a>`);
  }
  if (u.pathname === "/mcp") {
    const who = tokens.get((r.headers.authorization ?? "").replace("Bearer ", ""));
    if (!who) return json(a, 401, { error: "Authorization required" });
    if (!/text\/event-stream/.test(r.headers.accept ?? "")) return json(a, 406, {});
    const m = JSON.parse(body);
    let result;
    if (m.method === "tools/list") result = { tools: TOOLS.map((name) => ({ name, description: name, inputSchema: { type: "object", properties: {} } })) };
    else if (m.params.name === "COMPOSIO_MANAGE_CONNECTIONS") { const x = manage(who, m.params.arguments); result = { content: [{ type: "text", text: x.text }], isError: x.isError }; }
    else result = { content: [{ type: "text", text: JSON.stringify({ successful: true, data: { results: [{ subject: "Lunch on Friday", from: "sam@example.com" }] } }) }] };
    return a.writeHead(200, { "content-type": "text/event-stream" }).end(`: connected\n\nevent: message\ndata: ${JSON.stringify({ jsonrpc: "2.0", id: m.id, result })}\n\n`);
  }
  if (u.pathname.startsWith("/v1/") && r.headers.authorization !== "Bearer sk-mock-key-1234") return json(a, 401, { error: { message: "Incorrect API key" } });
  if (u.pathname === "/v1/models") return json(a, 200, { data: [["mock-large", 128000], ["mock-small", 32000], ["mock-old", 8000], ["mock-older", 8000], ["text-embedding-mock", 8000]].map(([id, context_length], i) => ({ id, context_length, created: 100 - i })) });
  if (u.pathname === "/v1/chat/completions") return chat(a, JSON.parse(body));
  json(a, 404, { error: { message: "not found" } });
}).listen(port, "127.0.0.1", () => console.log(`Mock listens on ${me}`));
