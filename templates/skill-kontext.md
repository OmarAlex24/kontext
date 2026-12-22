---
name: kontext
description: The project's memory (charter, decisions, what the user said, questions, facts). Use it to start or resume work, to see what was decided and why, before asking what may be answered already, and to save a question, a finding, a proposal or progress.
---

# kontext: the project's memory

This conversation gets compacted or cut off; what is in `kontext` stays, and it is the truth even if this conversation says otherwise.

## Read

- `kontext resume --as <role>`: your view, already trimmed. The start hook puts it in your context; run it only if it is not there.
- `kontext show <id>`: an entry with its history (why, what it replaced, who answered). Prefixes work: `D-7f3`.
- `kontext recall <words>`: searches the ledger and earlier conversations. Use it before you ask, propose or decide something the view does not show: a long list there is partial.
- `kontext find <topic>`: which section of the repo's docs to read; `kontext find --show <path:line>` prints only that.

Do not read the whole ledger. Every later request re-reads what enters a conversation: in a long one (the pm's, a coordinator's), send bulk reading and long shell work to a subagent that answers in a few lines, and trim long output.

## What applies

- **Decisions in force** are the rule. If what you are asked contradicts one, or the charter, say so, cite the id and propose the change.
- **What the user said** applies even when unsigned, for as long as nothing replaces it: the signature is for the charter. Do not ask them to confirm it, or say that nothing is in force yet. A `[user rule, in force]` applies as stated. If it clashes with a signed decision, the decision wins and you raise it with `kontext ask`.
- **`[proposal]`** (scope, architecture) still needs an owner's signature, even when the user stated it.
- **Superseded** values no longer apply: answer with the new one.
- **`[not reviewed]`** proposals, and any other from an agent, are ideas, not rules.
- **Facts** with a fingerprint expire when their file changes.

## Write

With the distill on (your view says "The distill saves…"), what the user says and the progress of your conversation with them are saved for you. Do not repeat them with `propose` or `log`: they would be recorded twice. A subagent does not go through the distill and writes its own.

- `kontext ask "<question>" --to owner|pm|epic:<x> [--task <T> | --feature <U>] [--blocking]`: when the charter and the decisions do not answer it. It joins an open question that says the same. `--blocking` only if your work stops.
- `kontext answer <Q> "<answer>"`: if it is yours to answer.
- `kontext fact "<finding>" --path <file>`: something you found in the code.
- `kontext propose "<title>" --why "<why>" [--supersedes <D>]`: something needs a decision, or one should change.
- `kontext log "<what you did>" --next "<what comes next>" [--task <T>]`: progress on a task; without the distill, also before the session ends.

## Run it bare

`Bash(kontext:*)` only covers a command that starts with `kontext`; with nobody there to approve (`claude -p`), anything else does not run.

- Nothing in front or around: no `KONTEXT_ACTOR=… kontext …`, `export`, `timeout`, `cd … &&` or `( … )`. One command per call, from the repo.
- No pipes, no `2>&1`, no heredoc. `--json` is there to process the output, `kontext standup` to see only what is new.
- Your identity goes in the arguments, `kontext --actor agent:<your-name> --role <role> log …`, unless the start hook said "You write as …". Without it you show up as `agent:unknown`.

## Never decide

Decisions, signatures and accepting or rejecting belong to a human owner: `decide`, `sign`, `accept` and `reject` refuse you. Propose and move on. The pm may write what an owner approved in the conversation (`kontext --role pm decide … --approved-by <owner>`), never a guess, and decides alone inside a signed scope (`kontext-pm`, section 10). Exit 2 with "the server would refuse" means this copy's token does not let you write that: use the actor and role it allows.

If a person does not answer, they have not read it. Do not pile up questions: go on with what does not depend on them. `kontext inbox` is theirs: do not check it as a routine, and never close its items for them.

## Tasks

- Your brief is the output of `kontext next`: it says how to work and how to close. No task closes without evidence, `kontext done <T> --run "<test>" --since <mark>`, with a screenshot if it has an interface. Exit 3 (stale context) means something new touches it: read it before retrying.
- Work bigger than one session, or for several agents: the skill `kontext-orchestrate`. `kontext-coordinator` runs one epic.
