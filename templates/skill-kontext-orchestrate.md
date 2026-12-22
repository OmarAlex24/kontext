---
name: kontext-orchestrate
description: Plans big work on kontext and runs it with several agents. Use it for a project from scratch, work that spans several epics, when the user says "this is a lot of work", or when they ask to set up, orchestrate or coordinate several agents.
---

# Running big work with kontext

**Goal:** what the user asked for, working and checked, from a plan they signed. kontext keeps the plan and the contract between agents; how you get there, and with which tools, is yours to choose.

## A team needs a reason

A task that is understood, low risk and has nothing to run in parallel is done by one agent, however many files it touches. A team or a sandbox needs a reason you name: independent work that really runs in parallel, bulk reading that would fill the caller's context, or an independent check of a risky change.

**Before several agents start, the user approves the plan and its cost:** the waves, what runs at once, which models, about how many agents. Nothing starts until they say yes.

## The plan, in this order, before any code

1. **Map it with the user:** the charter (`kontext charter`), the goals (`kontext goal add`), the architecture decisions (`kontext decide`, `--approved-by <owner>` once they said yes), the epics, and each epic's features, which are what the human will see working.

   ```sh
   kontext epic add "Payments" --goal <G> --name payments --after foundations
   kontext feature add "Refunds" --epic payments --why "<what the user needs it for>" \
     --acceptance "the owner refunds an order and the customer gets the money back"
   kontext task add "<title>" --feature <U> --acceptance "<how it is checked>"
   kontext plan    # the waves; exits with 1 on a cycle or a missing epic: fix it first
   kontext tree    # the map as the user sees it
   ```

   `--after` accepts an epic not written yet. With an interface, agree on a mockup first and register it: `kontext decide "The screens follow the approved mockup" --epic <epic> --attach mockup.html --attach mockup.png --screen <screen> --approved-by <owner>`.
2. **Check it.** Launch `kontext-plan-checker` with "Check the plan of <project> before the signature." Settle what it hands back: ideas not placed, and features without a why (before one has tasks, `kontext feature add` again with `--why`, then `kontext supersede <old> <new> --why "adds the why"`). Run the coverage audit (`kontext-pm`, section 5). `kontext plan` must show no ⚠.
3. **Get it signed.** Paste `kontext scope summary`, run from the repo that has `.pm/`, to the user verbatim. On their yes, from the same folder: `kontext scope sign --hash <hash> --approved-by <owner> --said "<their words>"`, with the hash it ends with. It refuses while an idea is not placed or if the scope changed since. Inside the signed scope you decide alone (`kontext-pm`, section 10); a change of features, epics, goals or charter is signed the same way, and its work is not handed out before. Never work around a signature.
4. **Hand off, if another chat runs the plan.** `kontext handoff` refuses until the plan is signed, every idea is placed and every message of the user's is audited; then it prints the new chat's first message. Give it as printed, with no summary of this chat: the new one starts from the ledger.

## Running it

- **Waves.** `kontext plan` says which epics are ready at once. At each boundary show the user where things stand (`kontext-show`), with the questions you bundled, and wait for their go.
- **Questions.** Coordinators ask the pm (`kontext ask --to pm`), never the user. Answer what the charter or a decision settles (`kontext answer`); interrupt the user only if the whole wave is blocked.
- **An epic** is run by you or by a `kontext-coordinator` that starts from `kontext brief <epic>`, where it can run for long and launch workers. It comes out as its own PR stack, on its own branch or worktree.
- **A worker** is any agent whose brief is the output of `kontext --actor agent:<x>-impl-1 --role implementer next --epic <x> --claim`. With no coordinator, run `kontext assign <T> --to agent:<x>-impl-1` first and `next` without `--claim`: its questions then come to you, not to `epic:<x>`.
- **A look-up** goes to a small model: `kontext recall` first, then each finding saved with `kontext fact "…" --path <path>`.
- **Another machine** needs the project on a kontext server and a token (`kontext token create --role coordinator --epic <name> --ttl 8h`), passed as a secret, never in the repo.
- **Your conversation** is re-read by every later request: keep bulk reading and long output out of it, and ask for hand-backs of about five lines. The detail goes in kontext.

## `kontext dispatch <epic>`: an epic in its own sandbox

It refuses (exit 2, one line why) unless the project syncs through a kontext server, the plan is signed, the epic is open with everything it comes after closed, no sandbox of its own is left, fewer than `[dispatch] max_sandboxes` run, and the owner set the agent credential on their machine (`claude setup-token`, then `kontext dispatch credential set`; you never handle it). It can take 20 minutes: run it in the background (if it is killed, the watcher finishes the start) and follow it with `kontext dispatch status`. A stuck one reaches you as a question. A clone that fails with 403 needs the owner to give Boat's GitHub app access to the repo. A one-task epic needs no sandbox.

## What kontext enforces

- **Claims:** one holder per task. A claim with no journal entry for 2 h expires; `kontext release <T> --why "…"` frees it before. Relaunch an agent that was cut off under the same identity.
- **Marks:** `kontext done … --since <mark>` exits with 3 (stale context) when something that touches the task came in later: whoever does the task reads it, then retries with the new mark.
- **Evidence:** nothing closes without it, and a feature only once someone checked what the human sees.

**Done when** `kontext plan` has every epic closed, nothing the user said is unplaced, and they have seen it working.
