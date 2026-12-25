# Scorcho docs

| File | What it is | Read when |
| --- | --- | --- |
| `status.md` | Current state, next up, loose ends and a dated decision log | First, in every new session |
| `design.md` | What Scorcho is and why: goals, data model, streaming, storage, codec, security, timeline, risks | Understanding intent or a trade-off |
| `implementation.md` | How it's built: decisions, repo layout, routes, job queue SQL, DB, storage, frontend, codec crate, CI/deploy, scaling, first week | Before touching any part of the system |
| `frontend.md` | Look and feel: tokens, main-screen layout, components, keyboard and interaction rules, open design decisions | Before any work in `web/` |
| `issues.md` | Every issue with milestone, dependencies ("Needs"), "Done when", owner, estimate, status | Picking up or finishing work |
| `specs/` | One short spec per milestone: scope, interfaces, acceptance tests | Starting a milestone |
| `adr/` | Architecture decision records, one per decision, never rewritten (superseded instead) | Making or questioning a decision |

These files are the source of truth. Change them in the same PR as the code they describe.
