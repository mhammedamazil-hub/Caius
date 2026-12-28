// Writes public/caius/apps.json, the list the Plugins page searches, from Composio's public list of apps.
//   node scripts/composio-apps.mjs
// Each entry: [slug, name, description, group, number of tools, sign-in (1 by Composio, 2 none, 0 own key), some tools]
import { writeFile } from "node:fs/promises";

const SOURCE = "https://docs.composio.dev/data/toolkits.json";
const GROUPS = {
  Productivity: ["email", "documents", "project management", "productivity", "scheduling & booking", "calendar", "notes", "spreadsheets", "task management", "forms & surveys", "file management & storage", "signatures", "notifications"],
  Communication: ["communication", "phone & sms", "team chat", "email newsletters", "customer support", "social media marketing", "video conferencing", "ai chatbots"],
  Creativity: ["images & design", "video & audio", "ai content generation", "audio & speech"],
  Business: ["crm", "sales & crm", "marketing", "marketing automation", "human resources", "hr talent & recruitment", "ai sales tools", "business intelligence", "analytics", "ecommerce", "commerce", "people & contact data"],
  Development: ["developer tools", "databases", "server monitoring", "ai agents", "security & identity tools", "model context protocol", "url shortener", "artificial intelligence", "ai web scraping", "ai document extraction"],
  Finance: ["accounting", "payment processing", "taxes", "banking"],
  Research: ["web search & research", "web scraping & browser", "education"],
  Travel: ["travel", "maps", "fitness", "gaming", "entertainment"],
};
const WORDS = [
  ["Finance", ["invoice", "payment", "bank", "accounting", "crypto", "stock"]],
  ["Travel", ["travel", "flight", "hotel", "map", "weather"]],
  ["Creativity", ["design", "image", "video", "music"]],
  ["Development", ["api", "code", "developer", "database", "deploy"]],
  ["Communication", ["message", "chat", "sms", "call"]],
  ["Business", ["sales", "customer", "marketing", "crm"]],
];

const short = (text) => {
  const t = text.replace(/\s+/g, " ").trim();
  if (t.length <= 118) return t;
  const cut = t.slice(0, 118), dot = cut.lastIndexOf(". ");
  return dot > 45 ? cut.slice(0, dot + 1) : `${cut.slice(0, cut.lastIndexOf(" ")).replace(/[,;:]$/, "")}\u2026`;
};
const group = (category, about) => {
  const c = (category ?? "").toLowerCase();
  const known = Object.entries(GROUPS).find(([, list]) => list.includes(c));
  if (known) return known[0];
  const text = `${c} ${about.toLowerCase()}`;
  return WORDS.find(([, words]) => words.some((w) => text.includes(w)))?.[0] ?? "Productivity";
};

const all = await (await fetch(SOURCE)).json();
const list = all
  .filter((a) => a.name && !["composio", "composio_search"].includes(a.slug))
  .map((a, i) => {
    const about = short(a.description ?? "");
    const auth = a.composioManagedAuthSchemes?.length ? 1 : a.authSchemes?.includes("NO_AUTH") ? 2 : 0;
    return [a.slug, a.name, about, group(a.category, about), a.toolCount ?? 0, auth, i < 220 ? (a.tools ?? []).slice(0, 14).map((t) => t.name) : []];
  });
await writeFile("public/caius/apps.json", JSON.stringify(list));
console.log(`${list.length} apps`);
