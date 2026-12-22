//! `kontext install`: idempotent, leaves what is not ours alone, and `--dry-run` writes nothing.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::Project;

fn repo(p: &Project) -> PathBuf {
    let r = p.dir.path().join("billing-app");
    fs::create_dir_all(r.join(".claude")).unwrap();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&r)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q"]);
    git(&[
        "remote",
        "add",
        "origin",
        "git@github.com:omar/billing-app.git",
    ]);
    fs::write(
        r.join(".claude/settings.json"),
        "{\n  \"permissions\": {\"allow\": [\"Bash(ls:*)\"]},\n  \"zeta\": 1,\n  \"alpha\": true,\n  \"hooks\": {\"PreToolUse\": [{\"matcher\": \"Bash\", \"hooks\": [{\"type\": \"command\", \"command\": \"echo hola\"}]}]}\n}\n",
    )
    .unwrap();
    r
}

fn install(p: &Project, dir: &Path, args: &[&str]) -> Output {
    let mut a = vec!["install"];
    a.extend_from_slice(args);
    p.cmd(&a).current_dir(dir).output().unwrap()
}

fn snapshot(p: &Project, r: &Path) -> Vec<(String, Option<String>)> {
    [
        r.join(".kontext.toml"),
        r.join(".claude/settings.json"),
        r.join(".claude/skills/kontext/SKILL.md"),
        r.join(".claude/skills/kontext-orchestrate/SKILL.md"),
        p.home.join("project.toml"),
    ]
    .iter()
    .map(|f| (f.display().to_string(), fs::read_to_string(f).ok()))
    .collect()
}

#[test]
fn dry_run_writes_nothing_then_install_is_idempotent() {
    let p = Project::new();
    let r = repo(&p);
    let before = snapshot(&p, &r);
    let out = install(&p, &r, &["--dry-run"]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("+  \"hooks\"") || stdout.contains("\"SessionStart\""),
        "{stdout}"
    );
    assert!(stdout.contains("+project = \"demo\""), "{stdout}");
    assert!(stdout.contains("+name = \"billing-app\""), "{stdout}");
    assert!(stdout.contains("nothing was written"), "{stdout}");
    assert_eq!(snapshot(&p, &r), before);
    assert!(!r.join(".claude/skills").exists());

    let out = install(&p, &r, &["--role", "pm"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let settings = fs::read_to_string(r.join(".claude/settings.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&settings).unwrap();
    // What was already there stays the same, in the same order.
    assert_eq!(v["permissions"]["allow"][0], "Bash(ls:*)");
    assert_eq!(v["zeta"], 1);
    assert_eq!(
        v["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
        "echo hola"
    );
    let (pz, pa, ph) = (
        settings.find("\"zeta\"").unwrap(),
        settings.find("\"alpha\"").unwrap(),
        settings.find("\"hooks\"").unwrap(),
    );
    assert!(pz < pa && pa < ph, "{settings}");
    let ss = &v["hooks"]["SessionStart"][0];
    assert_eq!(ss["matcher"], "startup|resume|clear|compact");
    assert_eq!(ss["hooks"][0]["timeout"], 15);
    let cmd = ss["hooks"][0]["command"].as_str().unwrap();
    assert!(
        cmd.ends_with("kontext hook session-start") && cmd.starts_with('/'),
        "{cmd}"
    );

    // With the distill on (what `kontext init` leaves): PreCompact and SessionEnd.
    for (event, sub) in [("PreCompact", "pre-compact"), ("SessionEnd", "session-end")] {
        let h = &v["hooks"][event][0];
        assert!(h.get("matcher").is_none(), "{h}");
        let c = h["hooks"][0]["command"].as_str().unwrap();
        assert!(
            c.ends_with(&format!("kontext hook {sub}")) && c.starts_with('/'),
            "{c}"
        );
    }

    let skill = fs::read_to_string(r.join(".claude/skills/kontext/SKILL.md")).unwrap();
    assert!(
        skill.starts_with("---\nname: kontext\ndescription: "),
        "{skill}"
    );
    assert!(skill.lines().count() <= 80);
    // What a benchmark or the code backs (DESIGN §9.6, §12).
    for rule in [
        "Every later request re-reads",
        "send bulk reading and long shell work",
        "applies even when unsigned",
        "the decision wins and you raise it with `kontext ask`",
        "still needs an owner's signature",
        "values no longer apply",
        "Do not repeat them with `propose` or `log`",
        "only covers a command that starts with `kontext`",
        "No pipes",
        "Your identity goes in the arguments",
        "Exit 3 (stale context)",
        "never close its items for them",
    ] {
        assert!(skill.contains(rule), "kontext skill: missing {rule:?}");
    }
    // The orchestrate skill, next to it and in the same way.
    let orq = fs::read_to_string(r.join(".claude/skills/kontext-orchestrate/SKILL.md")).unwrap();
    assert!(
        orq.starts_with("---\nname: kontext-orchestrate\ndescription: "),
        "{orq}"
    );
    let front = orq.split("---").nth(1).unwrap();
    for trigger in [
        "from scratch",
        "several agents",
        "this is a lot of work",
        "orchestrate",
    ] {
        assert!(front.contains(trigger), "{trigger}: {front}");
    }
    for needed in [
        "the user approves the plan and its cost",
        "kontext plan",
        "--after",
        "`kontext-plan-checker`",
        "`kontext feature add` again with `--why`",
        "kontext scope summary",
        "kontext scope sign --hash <hash> --approved-by <owner>",
        "Never work around a signature",
        "`kontext handoff`",
        "with no summary of this chat",
        "next --epic <x> --claim",
        "kontext assign <T> --to agent:<x>-impl-1",
        "kontext ask --to pm",
        "never the user",
        "`[dispatch] max_sandboxes`",
        "It can take 20 minutes",
        "--since <mark>",
        "stale context",
        "re-read by every later request",
        "hand-backs of about five lines",
    ] {
        assert!(orq.contains(needed), "missing {needed:?}");
    }
    assert!(orq.lines().count() <= 150, "{} lines", orq.lines().count());
    // The PM's memory of the user's ideas, next to them.
    let pm = fs::read_to_string(r.join(".claude/skills/kontext-pm/SKILL.md")).unwrap();
    assert!(
        pm.starts_with("---\nname: kontext-pm\ndescription: "),
        "{pm}"
    );
    let front = pm.split("---").nth(1).unwrap();
    for trigger in [
        "brain-dumps ideas",
        "answers the coordinator's questions",
        "comes back after time away",
        "where things stand",
        "value in force",
    ] {
        assert!(front.contains(trigger), "{trigger}: {front}");
    }
    for needed in [
        ".pm/",
        "dumps/<YYYY-MM-DD>.md",
        "<date>-2.md",
        "**Coordinator asked:**",
        "**User:**",
        "[secret removed]",
        "| id | idea | source | state | where | evidence |",
        "kontext-pm-reader",
        "word for word",
        "kontext-show",
        "kontext-orchestrate",
        ".gitignore",
        "\n## Audit task\n",
        "\n## Value task\n",
        "{questions}",
        "the sentence or sentences it replies to",
        "## 9. Keep this conversation small",
        "every later request re-reads",
        "Bulk reading and long shell work go to a subagent",
        "good moment to compact",
        "Once per closed phase",
        "## 11. Starting after a handoff",
        "kontext capture here --replace",
        "never from a summary of that chat",
    ] {
        assert!(pm.contains(needed), "missing {needed:?}");
    }
    // Those rules stay out of the task sections the reader benchmark measures.
    let tasks = &pm[pm.find("\n## Audit task\n").unwrap()..];
    assert!(!tasks.contains("compact"), "{tasks}");
    assert!(pm.lines().count() <= 150, "{} lines", pm.lines().count());
    assert_eq!(
        fs::read_to_string(r.join(".kontext.toml")).unwrap(),
        "project = \"demo\"\ndefault_role = \"pm\"\n"
    );
    let toml = fs::read_to_string(p.home.join("project.toml")).unwrap();
    assert!(
        toml.contains(
            "[[repos]]\nname = \"billing-app\"\nremote = \"github.com/omar/billing-app\"\n"
        ),
        "{toml}"
    );
    // The rest of project.toml keeps its comments.
    assert!(
        toml.contains("require_signatures = false        # phase 5"),
        "{toml}"
    );

    // Second time: nothing to change.
    let after = snapshot(&p, &r);
    let out = install(&p, &r, &[]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("nothing to change"));
    assert_eq!(snapshot(&p, &r), after);

    // From a subfolder of the repo, the same.
    let sub = r.join("src/deep");
    fs::create_dir_all(&sub).unwrap();
    let out = install(&p, &sub, &[]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("nothing to change"));
}

#[test]
fn refuses_invalid_settings_json() {
    let p = Project::new();
    let r = repo(&p);
    fs::write(r.join(".claude/settings.json"), "{ this is not json").unwrap();
    let before = snapshot(&p, &r);
    let out = install(&p, &r, &[]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("is not valid JSON"), "{err}");
    assert_eq!(snapshot(&p, &r), before);
}

/// The kontext commands in `hooks.<event>` of the repo's settings.json.
fn hook_commands(r: &Path, event: &str) -> Vec<String> {
    let s = fs::read_to_string(r.join(".claude/settings.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    v["hooks"][event]
        .as_array()
        .map(|groups| {
            groups
                .iter()
                .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
                .filter_map(|h| h["command"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn set_section(p: &Project, from: &str, to: &str) {
    let toml = p.home.join("project.toml");
    let t = fs::read_to_string(&toml).unwrap();
    assert!(t.contains(from), "{t}");
    fs::write(&toml, t.replacen(from, to, 1)).unwrap();
}

#[test]
fn capture_hooks_only_when_enabled_and_one_session_end() {
    // Off by default: no UserPromptSubmit or Stop.
    let p = Project::new();
    let r = repo(&p);
    assert!(install(&p, &r, &[]).status.success());
    assert!(hook_commands(&r, "UserPromptSubmit").is_empty());
    assert!(hook_commands(&r, "Stop").is_empty());
    assert_eq!(hook_commands(&r, "SessionEnd").len(), 1, "the distill's");

    // On, with the distill on: the two new ones, and SessionEnd still once.
    set_section(&p, "\n[claims]", "\n[capture]\nenabled = true\n\n[claims]");
    let out = install(&p, &r, &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (event, sub) in [
        ("UserPromptSubmit", "user-prompt-submit"),
        ("Stop", "stop"),
        ("SessionEnd", "session-end"),
        ("PreCompact", "pre-compact"),
    ] {
        let cmds = hook_commands(&r, event);
        assert_eq!(cmds.len(), 1, "{event}: {cmds:?}");
        assert!(
            cmds[0].ends_with(&format!("kontext hook {sub}")) && cmds[0].starts_with('/'),
            "{cmds:?}"
        );
    }
    let out = install(&p, &r, &[]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("nothing to change"));

    // Capture on, distill off, in a new repo: SessionEnd for the capture alone.
    let p = Project::new();
    let r = repo(&p);
    set_section(&p, "enabled = true", "enabled = false");
    set_section(&p, "\n[claims]", "\n[capture]\nenabled = true\n\n[claims]");
    assert!(install(&p, &r, &[]).status.success());
    assert!(hook_commands(&r, "PreCompact").is_empty());
    for event in ["UserPromptSubmit", "Stop", "SessionEnd"] {
        assert_eq!(hook_commands(&r, event).len(), 1, "{event}");
    }
    // Turning it off again does not remove them (as with the distill): the
    // hooks check the setting each time.
    set_section(
        &p,
        "[capture]\nenabled = true",
        "[capture]\nenabled = false",
    );
    let out = install(&p, &r, &[]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("nothing to change"));
}

#[test]
fn keeps_existing_kontext_toml() {
    let p = Project::new();
    let r = repo(&p);
    fs::write(
        r.join(".kontext.toml"),
        "project = \"demo\"\ndefault_role = \"coordinator\"\n",
    )
    .unwrap();
    assert!(install(&p, &r, &[]).status.success());
    assert_eq!(
        fs::read_to_string(r.join(".kontext.toml")).unwrap(),
        "project = \"demo\"\ndefault_role = \"coordinator\"\n"
    );
}

#[test]
fn installs_agent_files_and_keeps_edited_ones() {
    let p = Project::new();
    let r = repo(&p);
    let out = install(&p, &r, &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let agents = r.join(".claude/agents");
    // The coordinator takes the model of whoever launches it.
    let coord = fs::read_to_string(agents.join("kontext-coordinator.md")).unwrap();
    assert!(
        coord.starts_with("---\nname: kontext-coordinator\ndescription: "),
        "{coord}"
    );
    assert!(!coord.split("---").nth(1).unwrap().contains("model:"));
    assert!(coord.contains("<!-- No `model` key"), "{coord}");
    // The reader of `.pm/` has a fixed model (the reader benchmark chose it),
    // and it only reads.
    let reader = fs::read_to_string(agents.join("kontext-pm-reader.md")).unwrap();
    assert!(
        reader.starts_with("---\nname: kontext-pm-reader\ndescription: "),
        "{reader}"
    );
    let front = reader.split("---").nth(1).unwrap();
    assert!(front.contains("\ntools: Read, Grep, Glob\n"), "{front}");
    assert!(front.contains("\nmodel: haiku\n"), "{front}");
    assert!(!front.contains("effort"), "{front}");
    assert!(reader.contains("**Coordinator asked:**"), "{reader}");
    assert!(reader.lines().count() <= 60);
    // The plan's check before the signature (DESIGN §12.4): its own model,
    // it writes as the pm and only the records a plan can be checked with.
    let checker = fs::read_to_string(agents.join("kontext-plan-checker.md")).unwrap();
    assert!(
        checker.starts_with("---\nname: kontext-plan-checker\ndescription: "),
        "{checker}"
    );
    let front = checker.split("---").nth(1).unwrap();
    assert!(front.contains("\nmodel: opus\n"), "{front}");
    assert!(
        front.contains("\ntools: Read, Grep, Glob, Bash\n"),
        "{front}"
    );
    assert!(!front.contains("effort"), "{front}");
    for needed in [
        "kontext --actor agent:plan-checker --role pm",
        "kontext epic touches",
        "kontext epic after",
        "kontext epic parallel",
        "Leave no ⚠",
        "write it after both epics' `touches`",
        "do not invent one",
        "Never read `.pm/dumps/`",
        "no `scope sign`",
    ] {
        assert!(checker.contains(needed), "checker: missing {needed:?}");
    }
    assert!(checker.lines().count() <= 60);
    for needed in [
        "--role implementer next --epic <name> --claim",
        "kontext ask \"…\" --to pm",
        "the user never asked",
        "Do not work around it",
        "kontext done <T> --run \"<test>\" --since <mark>",
        "Every later request re-reads",
        "ask workers for about five lines",
    ] {
        assert!(coord.contains(needed), "coordinator: missing {needed:?}");
    }
    // A small task is not fanned out (DESIGN §12.1): the same three reasons
    // for more agents in the coordinator and the orchestrate skill.
    let skills = r.join(".claude/skills");
    let pm = fs::read_to_string(skills.join("kontext-pm/SKILL.md")).unwrap();
    let orq = fs::read_to_string(skills.join("kontext-orchestrate/SKILL.md")).unwrap();
    for (who, text) in [("coordinator", &coord), ("kontext-orchestrate", &orq)] {
        for rule in [
            "really run",
            "bulk reading that would fill",
            "independent check of a risky change",
        ] {
            assert!(text.contains(rule), "{who}: missing {rule:?}");
        }
    }
    // The small task is assigned by the pm, so its questions reach the pm.
    for needed in [
        "goes to one worker, with no coordinator",
        "however many files it touches",
        "kontext assign <T> --to agent:<x>-impl-1",
        "comes to you (`kontext inbox --as pm`)",
    ] {
        assert!(pm.contains(needed), "kontext-pm: missing {needed:?}");
    }

    // Idempotente.
    let out = install(&p, &r, &[]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("nothing to change"));

    // An edited file is kept and a warning is shown; --force replaces it.
    let edited = agents.join("kontext-plan-checker.md");
    fs::write(&edited, "my version\n").unwrap();
    fs::remove_file(agents.join("kontext-coordinator.md")).unwrap();
    let out = install(&p, &r, &[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("Kept") && stdout.contains("kontext-plan-checker.md"),
        "{stdout}"
    );
    assert!(stdout.contains("changed by hand"), "{stdout}");
    assert_eq!(fs::read_to_string(&edited).unwrap(), "my version\n");
    assert!(agents.join("kontext-coordinator.md").exists());
    let out = install(&p, &r, &["--force"]);
    assert!(out.status.success());
    assert!(
        fs::read_to_string(&edited)
            .unwrap()
            .starts_with("---\nname: kontext-plan-checker")
    );
    let out = install(&p, &r, &[]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("nothing to change"));
}

/// The `coordinator` template as `kontext install` wrote it at 716e888: a
/// file nobody touched, from an older version.
const OLD_COORDINATOR: &str = include_str!("fixtures/agents/kontext-coordinator-716e888.md");

/// `kontext doctor --json` from `dir`, with nothing of the real machine's
/// Claude Code folders read. Returns its findings as `[level] message | fix`.
fn doctor(p: &Project, dir: &Path) -> Vec<String> {
    let claude = p.dir.path().join("claude-config");
    fs::create_dir_all(&claude).unwrap();
    let out = p
        .cmd(&["doctor", "--json"])
        .current_dir(dir)
        .env("CLAUDE_CONFIG_DIR", &claude)
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| format!("[{}] {} | {}", c["level"], c["message"], c["fix"]))
        .collect()
}

/// An agent file equal to an earlier released version is replaced without
/// `--force`; one changed by hand is kept until `--force`. `doctor` says
/// which is which. The skills the same (below).
#[test]
fn replaces_agent_files_from_older_versions_and_keeps_hand_edits() {
    let p = Project::new();
    let r = repo(&p);
    let agents = r.join(".claude/agents");
    let coordinator = agents.join("kontext-coordinator.md");
    let checker = agents.join("kontext-plan-checker.md");
    let current = |name: &str| {
        kontext::install::AGENTS
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap()
            .1
    };
    assert_ne!(OLD_COORDINATOR, current("kontext-coordinator.md"));
    assert!(install(&p, &r, &[]).status.success());
    fs::write(&coordinator, OLD_COORDINATOR).unwrap();
    fs::write(&checker, "my version\n").unwrap();
    let skill = r.join(".claude/skills/kontext/SKILL.md");
    fs::write(&skill, "my skill\n").unwrap();

    let found = doctor(&p, &r);
    let has = |needle: &str| found.iter().any(|f| f.contains(needle));
    assert!(
        has("from an older kontext version: .claude/agents/kontext-coordinator.md")
            && has("`kontext install` updates them"),
        "{found:#?}"
    );
    assert!(
        has("agent files changed by hand: .claude/agents/kontext-plan-checker.md")
            && has("`kontext install --force` replaces them"),
        "{found:#?}"
    );
    assert!(
        !found
            .iter()
            .any(|f| f.contains("kontext-coordinator.md") && f.contains("--force")),
        "{found:#?}"
    );

    let out = install(&p, &r, &["--dry-run"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    let kept: Vec<&str> = stdout.lines().filter(|l| l.starts_with("Kept ")).collect();
    assert_eq!(kept.len(), 2, "{stdout}");
    assert!(
        kept.iter()
            .any(|k| k.contains("kontext-plan-checker.md: it was changed by hand")),
        "{stdout}"
    );
    assert!(
        kept.iter()
            .any(|k| k.contains("skills/kontext/SKILL.md: it was changed by hand")),
        "{stdout}"
    );
    assert!(stdout.contains("kontext-coordinator.md"), "{stdout}");
    assert_eq!(fs::read_to_string(&coordinator).unwrap(), OLD_COORDINATOR);

    let out = install(&p, &r, &[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert_eq!(
        fs::read_to_string(&coordinator).unwrap(),
        current("kontext-coordinator.md")
    );
    assert_eq!(fs::read_to_string(&checker).unwrap(), "my version\n");
    assert_eq!(
        fs::read_to_string(&skill).unwrap(),
        "my skill\n",
        "a skill changed by hand is kept"
    );

    let found = doctor(&p, &r);
    let has = |needle: &str| found.iter().any(|f| f.contains(needle));
    assert!(!has("from an older kontext version"), "{found:#?}");
    assert!(has("agent files changed by hand"), "{found:#?}");

    assert!(install(&p, &r, &["--force"]).status.success());
    assert_eq!(
        fs::read_to_string(&checker).unwrap(),
        current("kontext-plan-checker.md")
    );
    let found = doctor(&p, &r);
    assert!(
        found.iter().any(|f| f.contains("agent files current")),
        "{found:#?}"
    );
}

/// `kontext-scout` as 0.4.0 installed it: one of the retired agents.
const OLD_SCOUT: &str = include_str!("fixtures/agents/kontext-scout-0.4.0.md");

/// A copy of a retired agent is removed when it is a released version, and
/// kept with a note, also with `--force`, when it was changed by hand.
/// `--dry-run` and `doctor` say the same, and a second run changes nothing.
#[test]
fn removes_retired_agents_and_keeps_the_ones_changed_by_hand() {
    let p = Project::new();
    let r = repo(&p);
    assert!(install(&p, &r, &[]).status.success());
    let agents = r.join(".claude/agents");
    for name in kontext::install::RETIRED_AGENTS {
        assert!(!agents.join(name).exists(), "{name}");
    }
    let released = agents.join("kontext-scout.md");
    let edited = agents.join("kontext-tester.md");
    fs::write(&released, OLD_SCOUT).unwrap();
    fs::write(&edited, "my tester\n").unwrap();
    let run = |args: &[&str]| {
        let out = install(&p, &r, args);
        assert!(out.status.success(), "{args:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let kept = "kontext-tester.md: kontext no longer installs this agent, and this copy was \
                changed by hand";
    let by_hand = "agent files kontext no longer installs, changed by hand: \
                   .claude/agents/kontext-tester.md";

    let found = doctor(&p, &r);
    assert!(
        found.iter().any(|f| f
            .contains("from an older kontext version: .claude/agents/kontext-scout.md")
            && f.contains("`kontext install` updates them")),
        "{found:#?}"
    );
    assert!(found.iter().any(|f| f.contains(by_hand)), "{found:#?}");

    let out = run(&["--dry-run"]);
    assert!(out.contains("kontext-scout.md: removed"), "{out}");
    assert!(out.contains(kept), "{out}");
    assert!(released.exists() && edited.exists());

    let out = run(&[]);
    assert!(
        out.lines()
            .any(|l| l.starts_with("Removed ") && l.ends_with("/.claude/agents/kontext-scout.md")),
        "{out}"
    );
    assert!(out.contains(kept), "{out}");
    assert!(!released.exists());

    for args in [&[][..], &["--force"]] {
        let out = run(args);
        assert!(out.contains("nothing to change"), "{out}");
        assert!(out.contains(kept), "{out}");
        assert_eq!(fs::read_to_string(&edited).unwrap(), "my tester\n");
    }
    let found = doctor(&p, &r);
    assert!(
        found.iter().any(|f| f.contains("agent files current")),
        "{found:#?}"
    );
    assert!(found.iter().any(|f| f.contains(by_hand)), "{found:#?}");
}

/// Every session lists the descriptions: they stay short. And nothing sends
/// an agent to a retired one: DESIGN and the README only say they are.
#[test]
fn descriptions_are_short_and_name_no_retired_agent() {
    use kontext::install::{AGENTS, RETIRED_AGENTS, SKILLS};
    let retired: Vec<&str> = RETIRED_AGENTS
        .iter()
        .map(|n| n.trim_end_matches(".md"))
        .collect();
    for (name, text) in SKILLS.iter().chain(AGENTS) {
        let line = text.lines().nth(2).unwrap();
        let description = line.strip_prefix("description: ").expect(name);
        let n = description.chars().count();
        assert!((80..=260).contains(&n), "{name}: {n} characters");
        // A plain YAML value: `: ` or ` #` inside would break the file.
        assert!(!description.contains(": ") && !description.contains(" #"));
        for old in &retired {
            assert!(!text.contains(old), "{name} names {old}");
        }
    }
    for (doc, text) in [
        ("README.md", include_str!("../README.md")),
        ("DESIGN.md", include_str!("../DESIGN.md")),
    ] {
        for l in text.lines().filter(|l| !l.contains("retired")) {
            assert!(!retired.iter().any(|old| l.contains(old)), "{doc}: {l}");
        }
    }
}

const OLD_SKILL: &str = include_str!("fixtures/skills/kontext-53cb2c1.md");

/// A skill equal to an earlier released version is replaced without
/// `--force`; one changed by hand is kept (with a note in `install`, `setup`
/// and `doctor`) until `--force`, also with `--skills-only`.
#[test]
fn replaces_skills_from_older_versions_and_keeps_hand_edits() {
    let p = Project::new();
    let r = repo(&p);
    assert!(install(&p, &r, &[]).status.success());
    let main = r.join(".claude/skills/kontext/SKILL.md");
    let pm = r.join(".claude/skills/kontext-pm/SKILL.md");
    assert_ne!(OLD_SKILL, kontext::install::SKILL);
    fs::write(&main, OLD_SKILL).unwrap();
    let edited = format!("{}\nMy own rule.\n", fs::read_to_string(&pm).unwrap());
    fs::write(&pm, &edited).unwrap();

    let out = install(&p, &r, &[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(
        stdout.contains("Kept ")
            && stdout.contains("kontext-pm/SKILL.md: it was changed by hand")
            && stdout.contains("`kontext install --force` replaces it"),
        "{stdout}"
    );
    assert_eq!(fs::read_to_string(&main).unwrap(), kontext::install::SKILL);
    assert_eq!(fs::read_to_string(&pm).unwrap(), edited);
    let found = doctor(&p, &r);
    assert!(
        found.iter().any(|f| f
            .contains("skills changed by hand, kept: .claude/skills/kontext-pm/SKILL.md")
            && f.contains("--force")),
        "{found:#?}"
    );

    // --skills-only keeps it too, and --force replaces it.
    let out = install(&p, &r, &["--skills-only"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("--skills-only --force` replaces it"),
        "{stdout}"
    );
    assert_eq!(fs::read_to_string(&pm).unwrap(), edited);
    assert!(
        install(&p, &r, &["--skills-only", "--force"])
            .status
            .success()
    );
    assert_ne!(fs::read_to_string(&pm).unwrap(), edited);
    assert!(
        !doctor(&p, &r).iter().any(|f| f.contains("changed by hand")),
        "{:#?}",
        doctor(&p, &r)
    );
}

/// The same for the skills: every current skill is in
/// templates/skill-versions.txt, every line names a skill folder, and the
/// first released kontext skill is one of the older versions.
#[test]
fn skill_versions_list_has_every_template() {
    use kontext::install::{SKILLS, is_released_skill, skill_versions};
    for (dir, text) in SKILLS {
        assert!(
            is_released_skill(dir, text),
            "templates/skill-{dir}.md changed: append its sha256 to templates/skill-versions.txt \
             (`shasum -a 256 templates/skill-{dir}.md`, then the folder name {dir}); never remove a line"
        );
    }
    let mut lines = 0;
    for (dir, hash) in skill_versions() {
        lines += 1;
        assert!(SKILLS.iter().any(|(d, _)| *d == dir), "{dir}");
        assert!(
            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "{hash}"
        );
    }
    assert!(lines >= 50, "{lines}");
    assert!(is_released_skill("kontext", OLD_SKILL));
    assert!(!is_released_skill("kontext-pm", OLD_SKILL));
}

/// The list of released agent versions cannot go stale: every current
/// template is in it (a changed template fails here until its hash is
/// appended to templates/agent-versions.txt), every line names an agent
/// file, and the 716e888 coordinator is one of the older versions.
#[test]
fn agent_versions_list_has_every_template() {
    use kontext::install::{AGENTS, RETIRED_AGENTS, agent_versions, is_released_agent};
    for (name, text) in AGENTS {
        assert!(
            is_released_agent(name, text),
            "templates/agents/{name} changed: append its sha256 to \
             templates/agent-versions.txt (`shasum -a 256 templates/agents/{name}`); \
             never remove a line"
        );
    }
    let mut lines = 0;
    for (file, hash) in agent_versions() {
        lines += 1;
        assert!(
            AGENTS.iter().any(|(n, _)| *n == file) || RETIRED_AGENTS.contains(&file),
            "{file}"
        );
        assert!(
            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "{hash}"
        );
    }
    assert!(lines >= 13, "{lines}");
    assert!(is_released_agent("kontext-coordinator.md", OLD_COORDINATOR));
    assert!(is_released_agent("kontext-scout.md", OLD_SCOUT));
    assert!(!is_released_agent(
        "kontext-plan-checker.md",
        OLD_COORDINATOR
    ));
    assert!(!is_released_agent(
        "kontext-coordinator.md",
        &OLD_COORDINATOR.replace('\n', "\r\n")
    ));
}

/// Installed from a cargo build directory, `install` still works and exits
/// with 0 (dry run, real run and nothing to change), with a note that the
/// hooks point at a file `cargo clean` deletes. From anywhere else, no note.
#[test]
fn notes_a_binary_in_a_cargo_build_directory() {
    let p = Project::new();
    let r = repo(&p);
    let root = fs::canonicalize(p.dir.path()).unwrap();
    let copy = |rel: &str| {
        let b = root.join(rel);
        fs::create_dir_all(b.parent().unwrap()).unwrap();
        fs::copy(common::BIN, &b).unwrap();
        b
    };
    let dev = copy("checkout/target/debug/kontext");
    let installed = copy("cargo-bin/kontext");
    let run = |exe: &Path, args: &[&str]| {
        let mut a = vec!["install"];
        a.extend_from_slice(args);
        let out = Command::new(exe)
            .args(&a)
            .current_dir(&r)
            .env("KONTEXT_CONFIG_DIR", &p.config)
            .env("CLAUDE_CONFIG_DIR", p.dir.path().join("claude-user"))
            .env("KONTEXT_PROJECT", "demo")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let note = "in a cargo build directory: the hooks point at a file that `cargo clean` deletes";
    let fix = format!(
        "cargo install --path {} --locked",
        root.join("checkout").display()
    );
    for args in [&["--dry-run"][..], &[], &[]] {
        let out = run(&dev, args);
        assert!(out.contains(note) && out.contains(&fix), "{args:?}: {out}");
    }
    // The last run had nothing to change, and said so before the note.
    let out = run(&dev, &[]);
    assert!(out.contains("nothing to change"), "{out}");
    // From the installed binary: the hooks move to it, and no note.
    let out = run(&installed, &[]);
    assert!(!out.contains("cargo build directory"), "{out}");
    let cmds = hook_commands(&r, "SessionStart");
    assert_eq!(
        cmds,
        vec![format!("{} hook session-start", installed.display())]
    );
}

/// `install --skills-only --global`: only the skills, in your user's folder,
/// without a project. `--dry-run` writes nothing, and the second time there is nothing to do.
#[test]
fn skills_only_global_needs_no_project() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("h");
    fs::create_dir_all(&home).unwrap();
    let run = |args: &[&str]| {
        Command::new(common::BIN)
            .args(args)
            .current_dir(dir.path())
            .env("HOME", &home)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env("KONTEXT_CONFIG_DIR", dir.path().join("no-config"))
            .output()
            .unwrap()
    };
    let skills = home.join(".claude/skills");
    let out = run(&["install", "--skills-only", "--global", "--dry-run"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("kontext-migrate/SKILL.md (new)"), "{text}");
    assert!(!skills.exists());

    let out = run(&["install", "--skills-only", "--global"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for s in [
        "kontext",
        "kontext-orchestrate",
        "kontext-show",
        "kontext-migrate",
        "kontext-pm",
    ] {
        let t = fs::read_to_string(skills.join(s).join("SKILL.md")).unwrap();
        assert!(t.starts_with(&format!("---\nname: {s}\n")), "{s}: {t}");
    }
    // Only the skills: not the agent files, the reader included.
    assert!(!home.join(".claude/agents").exists());
    let out = run(&["install", "--skills-only", "--global"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("already up to date"));
}
