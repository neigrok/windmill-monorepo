# The demo seeder

`windmill_roadmap_seed_demo` (`platform/infra/roadmap_seed_demo.cpp`) seeds the public demo into the engine on a
database that does not hold it. `db/schema.sql` seeds the demo (`t_9e407a96b5330ebe`) into roadmap's own tables
(`trees`, `tree_nodes`, `tree_edges`, `tree_kinds`); the seeder adopts it from there into the engine's (`sync_scopes`
and the `roadmap_*` tables) under the house account, where the engine holds no record of it. A record it holds, alive
or deleted, is never written again. A local stack runs it once before its server starts, as `test:roadmap:server` does
(`web/scripts/e2e-roadmap-replica.mjs`).

- `Adoption` is the adoption's domain: roadmap's rows as it reads them, the rules that turn them into the engine's
  records ([Roadmap on the sync engine](../../../../docs/foundation/roadmap-on-the-engine.md) §8.1), the `Survey` that
  decides each roadmap's owner, place, standing and reach and what stops the adoption, and the `Plan` of every scope it
  writes.
- `PgAdoption` reads roadmap's tables whole and writes one owner's plan in one transaction through the binding's stores.

It prints one JSON line on stdout, `{"verdict", "counts"}`, and logs one write line on stderr (`roadmap.seed-demo`, door
`tool`, the verdict as its outcome). Neither names a roadmap, a step, an account or a text.

| Verdict | Exit | What it means |
|---|---|---|
| `seeded` | 0 | The demo was adopted; `adopted.roadmaps` counts it. |
| `present` | 0 | The engine holds the demo already; nothing was written. |
| `noSource` | 3 | The database holds no demo rows to adopt. |
| `stops` | 3 | A rule stops the adoption, its counts named `stop.*`; nothing was written. |

It exits 2 without `DATABASE_URL` or with an argument, and 1 on a failure, which it reports to Sentry by the failure's
type alone (`SENTRY_DSN`, `SENTRY_ENVIRONMENT`).
