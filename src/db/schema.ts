import { index, jsonb, pgTable, primaryKey, text, timestamp, uuid } from "drizzle-orm/pg-core";

/** Chats and settings of one browser, as the Rust engine saves them. */
export const workspaces = pgTable("caius_workspaces", {
  id: uuid("id").primaryKey(),
  state: jsonb("state").notNull(),
  updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
});

/**
 * Secrets, one row each: Composio grants, provider keys, connected apps.
 * `owner` is a hash and `sealed` is AES-256-GCM. The key is made from the visitor's cookie and is never stored.
 */
export const vault = pgTable(
  "caius_vault",
  {
    owner: text("owner").notNull(),
    kind: text("kind").notNull(),
    id: text("id").notNull(),
    sealed: text("sealed").notNull(),
    updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [primaryKey({ columns: [t.owner, t.kind, t.id] })],
);

/** Artifacts that someone shared by link. */
export const published = pgTable(
  "caius_published",
  {
    id: uuid("id").primaryKey(),
    /** The workspace and artifact it came from, so sharing again updates the same link. */
    source: text("source").notNull(),
    name: text("name").notNull(),
    kind: text("kind").notNull(),
    body: text("body").notNull(),
    updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [index("caius_published_source").on(t.source)],
);
