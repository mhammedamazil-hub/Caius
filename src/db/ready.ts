import { sql } from "drizzle-orm";
import { db } from "@/db";

let done: Promise<void> | undefined;

/** Make the tables on a new database, so the app also works before `drizzle-kit push` ran. */
export function ready(): Promise<void> {
  done ??= (async () => {
    await db.execute(sql`create table if not exists caius_workspaces (id uuid primary key, state jsonb not null, updated_at timestamptz not null default now())`);
    await db.execute(sql`create table if not exists caius_vault (owner text not null, kind text not null, id text not null, sealed text not null, updated_at timestamptz not null default now(), constraint caius_vault_owner_kind_id_pk primary key (owner, kind, id))`);
    await db.execute(sql`create table if not exists caius_published (id uuid primary key, source text not null, name text not null, kind text not null, body text not null, updated_at timestamptz not null default now())`);
    await db.execute(sql`create index if not exists caius_published_source on caius_published using btree (source)`);
  })().catch((e: unknown) => {
    // Try again with the next request.
    done = undefined;
    throw e;
  });
  return done;
}
