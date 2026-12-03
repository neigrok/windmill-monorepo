# Windmill product strategy

Windmill helps people develop themselves through three products: roadmap for a plan, journal for
daily reflection, and gym for training. One account connects the products. The
[repository map](../STRUCTURE.md) defines their surfaces and dependency boundaries.

The bet ledger lives in the dogfood tree, `t_9362d9bc883e0a1e`. Each bet's node carries its
scope, progress, outcome and follow-ups. Implementation plans and delivery history belong there.
The go-to-market plan, its funnels, benchmarks and per-action reports live in
[marketing/](marketing/README.md). The [iOS release tree](https://windmill.works/app/roadmap#/app/t_4549f1f8cc783f1b)
is the launch source of truth; [marketing’s launch contract](marketing/strategy.md#launch-contract) translates
its readiness gates into public claims and acquisition work.

## Shared principles

- Product copy describes available behavior. No manufactured urgency or promises based on an
  unbuilt feature.
- People control their data and an assistant's access to it. Connected tools are granted access
  per product and permission level.
- Ordinary use of the editor, journal and training log remains free. Products share one paid
  entitlement, Windmill One, rather than defining independent subscriptions.
- All AI provider cost, including automatic Journal processing, counts against the applicable
  USD allowance. Anonymous access has a $0.25 lifetime installation allowance; verified free
  accounts have $0.50 per calendar month; funded Windmill One periods have $7. Free access also
  shares $5 daily and $100 monthly budgets, separate from paid funding.

Windmill One cannot be bought yet. It goes on sale first as a monthly App Store subscription inside the
iOS app ([subscription service](foundation/subscriptions.md)); a web checkout and Google Play come later,
with no date. The web holds no checkout.
[AI usage and billing](AI_USAGE_REVIEW.md) records the implemented limits and the gaps a shared usage
screen must resolve.

## Roadmap

Turn a plan into a skill tree with meaningful prerequisites and visible completion. The editor,
paste import, sharing and MCP tools serve the same graph. An owner explicitly publishes a tree
before sharing a public link; visitors can fork it.

The product measures activation as a tree with at least three nodes and a first completion within
48 hours. Retention focuses on return visits and further completions. Share-link visits, forks and
claimed forks form the distribution loop. Numeric targets require real funnel data.

Current system contracts are in [roadmap backend](../backend/SPEC.md),
[roadmap on the engine](foundation/roadmap-on-the-engine.md) and
[roadmap architecture](../web/src/products/roadmap/ARCHITECTURE.md).

## Journal

Give daily writing a quiet home. Search helps the writer find their own words; Echoes connects
related passages. Talk transcribes audio where the account and configured service allow it.

Current behavior and privacy boundaries are in
[journal architecture](../backend/products/journal/ARCHITECTURE.md) and Journal's principles in
[brand foundations](design/brand-foundations.md).

## Gym

Serve a lifter following a repeatable program. Reliable records and a useful prefilled weight make
logging fast. Every surface logs a workout — the phones and the web alike, on each device's own copy — and the web
also provides planning, history and Coach.

Connected assistants can record supplied workout facts and create a requested routine. Changes to
an existing routine remain proposals until the lifter applies them. Coach keeps its conversation,
read receipts and action results together; it can save a new user-supplied insight to Notes.

Coach runs on the phone. On iOS and in Android's source its abilities run on the phone's own log, signed out or signed in
and during a workout, and the server keeps the model, the prompt and the spending gate. A routine Coach makes lands at once
with its card; a change to an existing routine or to the open workout stays a proposal the lifter decides. The web keeps the
server's Coach. Android's phone Coach stands on its branch and is not released: the published Android 0.14.0 still asks the
server's Coach, and the release is the owner's step.

Gym activation means returning: at least two sessions of five sets within seven days of the first
set. Useful measures are prefill acceptance, week-one and week-four return, and correction rate.
A weight increased by one program step can be a successful prefill.

Current data rules are in [gym architecture](../backend/products/gym/ARCHITECTURE.md),
[the phone Coach](foundation/mobile/gym_coach.md), [the web's Coach contract](gym-coach-contract.md) and Gym's principles in
[brand foundations](design/brand-foundations.md).
