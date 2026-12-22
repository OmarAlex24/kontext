//! `kontext install --global`: once for the machine, and every repo of a
//! registered project works without files of its own.

mod common;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::Project;

const EVENTS: [&str; 5] = [
    "SessionStart",
    "PreCompact",
    "SessionEnd",
    "UserPromptSubmit",
    "Stop",
];

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git").args(args).current_dir(dir).status();
    assert!(ok.unwrap().success(), "git {args:?}");
}

/// A git checkout named `name` whose `origin` is `remote`.
fn checkout(p: &Project, name: &str, remote: &str) -> PathBuf {
    let r = p.dir.path().join(name);
    fs::create_dir_all(&r).unwrap();
    git(&r, &["init", "-q"]);
    git(&r, &["remote", "add", "origin", remote]);
    r
}

fn user(p: &Project) -> PathBuf {
    p.dir.path().join("claude-user")
}

/// `kontext <args>` in `dir`, as Claude Code or a person runs it: the project
/// comes from the folder, not from `$KONTEXT_PROJECT`.
fn at(p: &Project, dir: &Path, args: &[&str]) -> Command {
    let mut c = p.cmd(args);
    c.current_dir(dir).env_remove("KONTEXT_PROJECT");
    c
}

fn ok(c: &mut Command) -> String {
    let out = c.output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}\n{err}");
    text
}

/// What the start hook says in `dir`.
fn start(p: &Project, dir: &Path, envs: &[(&str, &str)]) -> String {
    let mut c = at(p, dir, &["hook", "session-start"]);
    c.envs(envs.iter().copied());
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = r#"{"session_id":"s-1","source":"startup"}"#;
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}

fn events(settings: &Path) -> Vec<&'static str> {
    let text = fs::read_to_string(settings).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let has = |e: &&str| {
        v["hooks"][*e]
            .as_array()
            .is_some_and(|g| g.iter().any(|g| g.to_string().contains("kontext hook")))
    };
    EVENTS.into_iter().filter(|e| has(e)).collect()
}

fn add_repo(p: &Project, home: &Path, remote: &str) {
    let toml = home.join("project.toml");
    let mut t = fs::read_to_string(&toml).unwrap();
    t.push_str(&format!(
        "\n[[repos]]\nname = \"billing\"\nremote = \"{remote}\"\n"
    ));
    fs::write(&toml, t).unwrap();
    let _ = p;
}

/// A second project, `other`, on the same machine.
fn other_project(p: &Project) -> PathBuf {
    let home = p.dir.path().join("other-home");
    p.kontext_ok(&["init", "other", "--home", home.to_str().unwrap()]);
    home
}

#[test]
fn installs_for_the_user_and_leaves_their_settings_alone() {
    let p = Project::new();
    let settings = user(&p).join("settings.json");
    fs::create_dir_all(user(&p)).unwrap();
    let before = "{\n  \"env\": {\"SOME_KEY\": \"s3cret-value\"},\n  \"model\": \"opus\"\n}\n";
    fs::write(&settings, before).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&settings, fs::Permissions::from_mode(0o600)).unwrap();
    }

    let dry = ok(&mut at(
        &p,
        p.dir.path(),
        &["install", "--global", "--dry-run"],
    ));
    assert!(dry.contains("settings.json (changed)"), "{dry}");
    assert_eq!(fs::read_to_string(&settings).unwrap(), before);

    let out = ok(&mut at(&p, p.dir.path(), &["install", "--global"]));
    // The settings can hold secrets: only the names of the files are printed.
    assert!(!dry.contains("s3cret") && !out.contains("s3cret"), "{out}");
    let text = fs::read_to_string(&settings).unwrap();
    assert!(text.contains("s3cret-value") && text.contains("\"model\": \"opus\""));
    assert!(text.contains("Bash(kontext:*)"));
    // The capture's hooks run on every message: only if a project has it on.
    assert_eq!(
        events(&settings),
        ["SessionStart", "PreCompact", "SessionEnd"]
    );
    assert!(user(&p).join("skills/kontext/SKILL.md").is_file());
    assert!(user(&p).join("agents/kontext-coordinator.md").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&settings).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "a private file stays private");
    }

    let again = ok(&mut at(&p, p.dir.path(), &["install", "--global"]));
    assert!(again.contains("Everything is up to date"), "{again}");
    assert_eq!(fs::read_to_string(&settings).unwrap(), text);

    let toml = p.home.join("project.toml");
    let t = fs::read_to_string(&toml).unwrap() + "\n[capture]\nenabled = true\n";
    fs::write(&toml, t).unwrap();
    ok(&mut at(&p, p.dir.path(), &["install", "--global"]));
    assert_eq!(events(&settings).len(), 5);
}

#[test]
fn a_clone_is_known_by_its_remote_and_other_folders_stay_quiet() {
    let p = Project::new();
    p.kontext_ok(&["decide", "Prices are in cents", "--why", "no rounding"]);
    let clone = checkout(&p, "clone", "https://github.com/Omar/Billing-App.git");
    let stranger = checkout(&p, "stranger", "https://github.com/someone/else.git");
    let plain = p.dir.path().join("plain");
    fs::create_dir_all(&plain).unwrap();

    // The only project registered, and no repo of it here: nothing.
    for d in [&clone, &stranger, &plain] {
        assert_eq!(start(&p, d, &[]), "", "{}", d.display());
    }

    add_repo(&p, &p.home, "github.com/omar/billing-app");
    let text = start(&p, &clone, &[]);
    assert!(text.contains("Prices are in cents"), "{text}");
    for d in [&stranger, &plain] {
        assert_eq!(start(&p, d, &[]), "", "{}", d.display());
    }

    // With several projects the commands find it as well.
    let other = other_project(&p);
    let status = ok(&mut at(&p, &clone, &["status"]));
    assert!(status.contains("Project demo"), "{status}");
    assert!(start(&p, &clone, &[]).contains("Prices are in cents"));
    // In two projects: refused by name, and the hook stays quiet.
    add_repo(&p, &other, "git@github.com:omar/billing-app.git");
    let out = at(&p, &clone, &["status"]).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && err.contains("demo, other"),
        "{err}"
    );
    assert_eq!(start(&p, &clone, &[]), "");
    // $KONTEXT_PROJECT decides.
    let text = start(&p, &clone, &[("KONTEXT_PROJECT", "demo")]);
    assert!(text.contains("Prices are in cents"));
}

/// A sandbox may send git through a local proxy with `insteadOf`: the repo is
/// still the one written in its config, and the proxy never reaches `[[repos]]`.
#[test]
fn a_remote_rewritten_by_the_machine_is_still_the_same_repo() {
    let p = Project::new();
    p.kontext_ok(&["decide", "Prices are in cents", "--why", "no rounding"]);
    add_repo(&p, &p.home, "github.com/omar/billing-app");
    let gitconfig = p.dir.path().join("rewrites");
    fs::write(
        &gitconfig,
        "[url \"http://127.0.0.1:8790/github/omar/\"]\n\tinsteadOf = https://github.com/omar/\n\
         [url \"https://github.com/\"]\n\tinsteadOf = gh:\n",
    )
    .unwrap();
    let envs = [("GIT_CONFIG_GLOBAL", gitconfig.to_str().unwrap())];
    for (name, remote) in [
        ("proxied", "https://github.com/omar/billing-app.git"),
        ("short", "gh:omar/billing-app"),
    ] {
        let text = start(&p, &checkout(&p, name, remote), &envs);
        assert!(text.contains("Prices are in cents"), "{name}: {text}");
    }

    let web = checkout(&p, "web", "https://github.com/omar/web.git");
    ok(p.cmd(&["install"]).current_dir(&web).envs(envs));
    let toml = fs::read_to_string(p.home.join("project.toml")).unwrap();
    assert!(
        toml.contains("\"github.com/omar/web\"") && !toml.contains("127.0.0.1"),
        "{toml}"
    );
}

#[test]
fn a_repo_only_gets_its_link_and_loses_its_old_copies() {
    let p = Project::new();
    let r = checkout(&p, "billing-app", "git@github.com:omar/billing-app.git");
    // As before: everything in the repo, in the personal settings.
    p.cmd(&["install", "--local"])
        .current_dir(&r)
        .output()
        .unwrap();
    let local = r.join(".claude/settings.local.json");
    assert_eq!(events(&local).len(), 3);
    let edited = r.join(".claude/agents/kontext-coordinator.md");
    fs::write(&edited, "mine\n").unwrap();
    let tracked = r.join(".claude/skills/kontext-show/SKILL.md");
    git(&r, &["add", "-f", ".claude/skills/kontext-show/SKILL.md"]);

    ok(&mut at(&p, p.dir.path(), &["install", "--global"]));
    let out = ok(&mut at(&p, &r, &["install"]));
    assert!(out.contains("installed for your user"), "{out}");
    assert_eq!(events(&local), [""; 0]);
    assert!(!r.join(".claude/skills/kontext/SKILL.md").exists());
    assert!(!r.join(".claude/agents/kontext-pm-reader.md").exists());
    assert_eq!(fs::read_to_string(&edited).unwrap(), "mine\n");
    assert!(tracked.is_file(), "what git tracks belongs to the repo");
    assert!(r.join(".kontext.toml").is_file());

    // A new repo: the link and [[repos]], nothing under .claude/.
    let new = checkout(&p, "web", "git@github.com:omar/web.git");
    ok(p.cmd(&["install"]).current_dir(&new));
    assert!(new.join(".kontext.toml").is_file());
    assert!(!new.join(".claude").exists());
    let toml = fs::read_to_string(p.home.join("project.toml")).unwrap();
    assert!(toml.contains("github.com/omar/web"), "{toml}");
    let again = ok(p.cmd(&["install"]).current_dir(&new));
    assert!(again.contains("nothing to change"), "{again}");
}

/// The command of each hook of `event` in Codex's `hooks.json`, by position.
fn codex_commands(file: &Path, event: &str) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    let groups = v["hooks"][event].as_array().cloned().unwrap_or_default();
    groups
        .iter()
        .flat_map(|g| g["hooks"].as_array().unwrap())
        .map(|h| h["command"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn codex_gets_the_hooks_after_the_ones_it_already_has() {
    let p = Project::new();
    let install = |more: &[&str]| {
        let args = [&["install", "--global"], more].concat();
        ok(&mut at(&p, p.dir.path(), &args))
    };
    // No Codex on this machine: nothing about it.
    let out = install(&[]);
    assert!(!out.contains("Codex"), "{out}");
    let codex = p.dir.path().join("codex-user");
    assert!(!codex.exists());

    fs::create_dir_all(&codex).unwrap();
    let file = codex.join("hooks.json");
    let theirs = r#"{"description": "mine", "hooks": {
        "Stop": [{"hooks": [{"type": "command", "command": "/opt/bell ring"}]}],
        "SessionStart": [
            {"matcher": "startup", "hooks": [{"type": "command", "command": "/opt/notes start"}]},
            {"hooks": [{"type": "command", "command": "/opt/clock in"}]}
        ]}}"#;
    fs::write(&file, theirs).unwrap();
    let out = install(&["--dry-run"]);
    assert!(out.contains("hooks.json (changed)"), "{out}");
    assert_eq!(fs::read_to_string(&file).unwrap(), theirs);

    let out = install(&[]);
    assert_eq!(out.matches("/hooks in Codex").count(), 1, "{out}");
    let text = fs::read_to_string(&file).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let before: serde_json::Value = serde_json::from_str(theirs).unwrap();
    assert_eq!(v["hooks"]["Stop"], before["hooks"]["Stop"]);
    for i in [0, 1] {
        let at = |v: &serde_json::Value| v["hooks"]["SessionStart"][i].clone();
        assert_eq!(at(&v), at(&before));
    }
    let start = &v["hooks"]["SessionStart"][2]["hooks"][0];
    assert_eq!(start["additionalContextLimit"], 4000);
    assert_eq!(v["hooks"]["SessionEnd"][0]["hooks"][0]["timeout"], 3);
    assert_eq!(codex_commands(&file, "PreCompact").len(), 1);
    assert!(!text.contains("Bash(kontext"), "{text}");

    let out = install(&[]);
    assert!(
        out.contains("up to date") && !out.contains("/hooks in Codex"),
        "{out}"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), text);

    // Another binary, with a hook of someone else's added after ours: the path
    // changes where it is.
    let ours = codex_commands(&file, "SessionStart")[2].clone();
    let mut moved = v.clone();
    let groups = moved["hooks"]["SessionStart"].as_array_mut().unwrap();
    groups[2]["hooks"][0]["command"] = "/old/kontext hook session-start".into();
    groups.push(serde_json::json!({"hooks": [{"type": "command", "command": "/opt/last"}]}));
    fs::write(&file, moved.to_string()).unwrap();
    install(&[]);
    assert_eq!(
        codex_commands(&file, "SessionStart"),
        ["/opt/notes start", "/opt/clock in", &ours, "/opt/last"]
    );
}

#[test]
fn codex_hooks_that_cannot_be_read_or_are_the_machines_stay_as_they_are() {
    let p = Project::new();
    let codex = p.dir.path().join("codex-user");
    fs::create_dir_all(&codex).unwrap();
    let file = codex.join("hooks.json");
    for broken in ["{ not json", "[]", r#"{"hooks": {"SessionEnd": 3}}"#] {
        fs::write(&file, broken).unwrap();
        let out = ok(&mut at(&p, p.dir.path(), &["install", "--global"]));
        assert!(out.contains("Codex gets no kontext hooks"), "{out}");
        assert_eq!(fs::read_to_string(&file).unwrap(), broken);
        assert_eq!(events(&user(&p).join("settings.json")).len(), 3);
    }

    fs::remove_file(&file).unwrap();
    let machine = p.dir.path().join("codex-machine.json");
    let hook = |cmd: &str| {
        serde_json::json!({"hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": cmd}]}]}})
            .to_string()
    };
    fs::write(&machine, hook("/usr/bin/kontext hook session-start")).unwrap();
    ok(&mut at(&p, p.dir.path(), &["install", "--global"]));
    assert!(!file.exists());
    // Someone else's machine hook does not count.
    fs::write(&machine, hook("/usr/bin/other hook session-start")).unwrap();
    ok(&mut at(&p, p.dir.path(), &["install", "--global"]));
    assert_eq!(codex_commands(&file, "SessionStart").len(), 1);
}
