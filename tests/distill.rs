//! `kontext distill` with a fake model (a shell script): a real model is never
//! called.

mod common;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use common::Project;
use serde_json::{Value, json};

/// The fake model: saves each prompt in `calls/` and replies with `reply.txt`
/// (or sleeps if `sleep` exists).
fn fake_model(p: &Project) -> PathBuf {
    let dir = p.dir.path().join("fake");
    fs::create_dir_all(dir.join("calls")).unwrap();
    let script = dir.join("model.sh");
    fs::write(
        &script,
        format!(
            r#"#!/bin/sh
D="{d}"
cat > "$D/calls/$(date +%s%N).txt"
if [ -f "$D/sleep" ]; then
  sleep 30 &
  echo $! > "$D/sleep.pid"
  wait
fi
cat "$D/reply.txt"
"#,
            d = dir.display()
        ),
    )
    .unwrap();
    dir
}

fn set_distill(p: &Project, command: &str, extra: &str) {
    let toml = p.home.join("project.toml");
    let text = fs::read_to_string(&toml).unwrap();
    let text = text
        .lines()
        .map(|l| {
            if l.starts_with("command = ") {
                format!("command = {}\n{extra}", toml::Value::from(command))
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(&toml, text).unwrap();
}

fn reply(dir: &Path, v: &Value) {
    fs::write(dir.join("reply.txt"), v.to_string()).unwrap();
}

fn calls(dir: &Path) -> Vec<String> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir.join("calls"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    v.sort();
    v.iter().map(|p| fs::read_to_string(p).unwrap()).collect()
}

fn line(kind: &str, text: &str, ts: &str) -> String {
    json!({"type": kind, "timestamp": ts, "message": {"role": kind, "content": text}}).to_string()
        + "\n"
}

fn transcript(p: &Project) -> PathBuf {
    let t = p.dir.path().join("sesion.jsonl");
    let mut s = String::new();
    s.push_str(&line(
        "user",
        "Usemos Stripe para cobrar. La llave es sk-live-abcdefghijklmnop1234 y password=hunter2",
        "2026-11-03T10:00:00.000Z",
    ));
    s.push_str(
        &(json!({"type": "user", "isMeta": true, "message": {"content": "meta"}}).to_string()
            + "\n"),
    );
    s.push_str(&line(
        "assistant",
        "Listo: Stripe con 3DS. ¿En qué moneda cobramos?",
        "2026-11-03T10:01:00.000Z",
    ));
    fs::write(&t, s).unwrap();
    t
}

fn model_reply() -> Value {
    json!({
        "decisions": [{"title": "Cobrar con Stripe", "why": "3DS", "body": "", "tags": ["payments"]}],
        "questions": [{"title": "¿En qué moneda se cobra?", "body": "", "tags": []}],
        "facts": [{"text": "Stripe necesita 3DS para tarjetas europeas", "tags": ["payments"]}],
        "journal": [{"summary": "Se eligió Stripe", "next": "webhooks"}]
    })
}

fn entries_by(p: &Project, name: &str) -> Vec<Value> {
    if !p.ledger("omar@test").exists() {
        return Vec::new();
    }
    p.entries("omar@test")
        .into_iter()
        .filter(|e| e["actor"]["name"] == name)
        .collect()
}

#[test]
fn distill_writes_proposals_incrementally_and_dedupes() {
    let p = Project::new();
    let fake = fake_model(&p);
    let script = fake.join("model.sh");
    set_distill(
        &p,
        &format!("sh {}", script.display()),
        "model = \"fake-1\"",
    );
    reply(&fake, &model_reply());
    let t = transcript(&p);
    let ts = t.to_str().unwrap();

    // Prueba en seco: no llama al modelo ni mueve el offset.
    let out = p.kontext_ok(&["distill", "--transcript", ts, "--dry-run"]);
    assert!(out.contains("dry run"), "{out}");
    assert!(
        out.contains("secrets removed: kv_secret=1, sk_key=1"),
        "{out}"
    );
    assert!(calls(&fake).is_empty());

    let out = p.kontext_ok(&["distill", "--transcript", ts]);
    assert!(out.contains("chunk 1/1: +4 entries"), "{out}");
    let prompts = calls(&fake);
    assert_eq!(prompts.len(), 1);
    let prompt = &prompts[0];
    assert!(prompt.contains("software project called demo"), "{prompt}");
    assert!(prompt.contains("a human (omar)"), "{prompt}");
    assert!(
        !prompt.contains("hunter2") && !prompt.contains("sk-live"),
        "{prompt}"
    );
    assert!(prompt.contains("[REDACTED:kv_secret]"), "{prompt}");
    assert!(
        !prompt.contains("meta"),
        "isMeta records are not sent: {prompt}"
    );
    assert!(
        !prompt.contains("Quoro") && !prompt.contains("Omar"),
        "{prompt}"
    );

    let written = entries_by(&p, "distill");
    let kinds: Vec<&str> = written
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, vec!["proposal", "question", "fact", "journal"]);
    for e in &written {
        assert_eq!(e["actor"]["type"], "agent");
        assert_eq!(e["actor"]["model"], "fake-1");
        assert_eq!(e["fields"]["source"], "distill");
        assert_eq!(
            e["fields"]["transcript"],
            fs::canonicalize(&t).unwrap().to_str().unwrap()
        );
    }
    assert_eq!(written[1]["fields"]["to"], "owner");
    assert_eq!(written[2]["fields"]["fingerprints"], json!([]));
    assert_eq!(written[3]["fields"]["next"], "webhooks");
    // Never decisions; the proposals come out as unreviewed.
    let standup = p.kontext_ok(&["standup", "--peek"]);
    assert!(standup.contains("[not reviewed] proposal"), "{standup}");

    // Second run with nothing new: does not call the model or add anything.
    let out = p.kontext_ok(&["distill", "--transcript", ts]);
    assert!(out.contains("chunks: 0"), "{out}");
    assert_eq!(calls(&fake).len(), 1);
    assert_eq!(entries_by(&p, "distill").len(), 4);

    // More conversation arrives: only the new part is sent, and titles that are
    // already there (even with different capitals or accents) are not repeated.
    let mut f = fs::OpenOptions::new().append(true).open(&t).unwrap();
    f.write_all(
        line(
            "user",
            "Y los webhooks van con reintentos",
            "2026-11-03T11:00:00.000Z",
        )
        .as_bytes(),
    )
    .unwrap();
    // A half-written line is left for later.
    f.write_all(b"{\"type\":\"user\",\"mess").unwrap();
    drop(f);
    reply(
        &fake,
        &json!({
            "decisions": [{"title": "cobrar con STRIPE"}, {"title": "Webhooks con reintentos", "why": "red"}],
            "questions": [], "facts": [], "journal": []
        }),
    );
    let out = p.kontext_ok(&["distill", "--transcript", ts]);
    assert!(out.contains("chunk 1/1: +1 entries"), "{out}");
    let prompts = calls(&fake);
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("Y los webhooks van con reintentos"));
    assert!(!prompts[1].contains("Usemos Stripe"), "{}", prompts[1]);
    // What is in force goes in the prompt with its id, so the model can say what it updates.
    let pr = &written[0]["id"];
    assert!(
        prompts[1].contains(&format!(
            "- {} [proposal] Cobrar con Stripe",
            pr.as_str().unwrap()
        )),
        "{}",
        prompts[1]
    );
    let offsets: Value = serde_json::from_str(
        &fs::read_to_string(p.home.join(".kontext/distill-offsets.json")).unwrap(),
    )
    .unwrap();
    let full = fs::metadata(&t).unwrap().len();
    let saved = offsets
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap()
        .as_u64()
        .unwrap();
    assert!(saved < full, "the half-written line does not count");
}

#[test]
fn claude_envelope_and_disabled() {
    let p = Project::new();
    let fake = fake_model(&p);
    set_distill(&p, &format!("sh {}", fake.join("model.sh").display()), "");
    let envelope = json!({
        "type": "result", "subtype": "success", "is_error": false,
        "result": format!("Aquí va:\n```json\n{}\n```", json!({"facts": ["El cobro es en MXN"]})),
        "session_id": "abc"
    });
    reply(&fake, &envelope);
    let t = transcript(&p);
    let out = p.kontext_ok(&["--json", "distill", "--transcript", t.to_str().unwrap()]);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["added"].as_array().unwrap().len(), 1, "{v}");
    let facts = entries_by(&p, "distill");
    assert_eq!(facts[0]["title"], "El cobro es en MXN");
    // Without `[distill] model`, the model comes from --model in the command (there is none here).
    assert!(facts[0]["actor"].get("model").is_none());

    // Apagado: no hace nada.
    let toml = p.home.join("project.toml");
    let text = fs::read_to_string(&toml)
        .unwrap()
        .replace("enabled = true", "enabled = false");
    fs::write(&toml, text).unwrap();
    fs::write(
        &t,
        line("user", "Otra cosa distinta", "2026-11-03T12:00:00.000Z"),
    )
    .unwrap();
    let out = p.kontext_ok(&["distill", "--transcript", t.to_str().unwrap()]);
    assert!(out.contains("The distill is off"), "{out}");
    assert_eq!(calls(&fake).len(), 1);
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[test]
fn timeout_kills_the_process_group() {
    let p = Project::new();
    let fake = fake_model(&p);
    set_distill(
        &p,
        &format!("sh {}", fake.join("model.sh").display()),
        "timeout = \"1s\"",
    );
    reply(&fake, &model_reply());
    fs::write(fake.join("sleep"), "").unwrap();
    let t = transcript(&p);
    let start = Instant::now();
    let out = p.kontext(&["distill", "--transcript", t.to_str().unwrap()]);
    let took = start.elapsed();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("did not answer in 1 s"), "{err}");
    // Two attempts of 1 s, not the 30 s of the sleep.
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert_eq!(calls(&fake).len(), 2);
    // The script's child (sleep 30) died too.
    let pid = fs::read_to_string(fake.join("sleep.pid")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while alive(&pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!alive(&pid), "sleep {pid} is still alive");
    // Nothing was written and the offset did not advance.
    assert!(entries_by(&p, "distill").is_empty());
    assert!(!p.home.join(".kontext/distill-offsets.json").exists());
    let log = fs::read_to_string(p.home.join(".kontext/distill.log")).unwrap();
    assert!(log.contains("the distill failed"), "{log}");
}

fn hook(p: &Project, event: &str, envs: &[(&str, &str)], stdin: &str) -> Duration {
    let mut c = p.cmd(&["hook", event]);
    for (k, v) in envs {
        c.env(k, v);
    }
    let start = Instant::now();
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let took = start.elapsed();
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    took
}

#[test]
fn hooks_spawn_distill_in_the_background() {
    let p = Project::new();
    let fake = fake_model(&p);
    // The model takes 2 s: the hook does not wait for it.
    let slow = fake.join("slow.sh");
    fs::write(
        &slow,
        format!("sleep 2\nsh {}\n", fake.join("model.sh").display()),
    )
    .unwrap();
    set_distill(&p, &format!("sh {}", slow.display()), "");
    reply(&fake, &model_reply());
    let t = transcript(&p);
    let input = json!({"session_id": "s", "transcript_path": t, "hook_event_name": "SessionEnd"})
        .to_string();

    // With KONTEXT_DISTILL_DISABLE nothing is started.
    hook(
        &p,
        "pre-compact",
        &[("KONTEXT_DISTILL_DISABLE", "1")],
        &input,
    );
    let log = fs::read_to_string(p.home.join(".kontext/hooks.log")).unwrap();
    assert!(
        log.contains("distill off because of KONTEXT_DISTILL_DISABLE"),
        "{log}"
    );

    let took = hook(&p, "session-end", &[], &input);
    assert!(took < Duration::from_millis(1500), "el hook tardó {took:?}");
    let log = fs::read_to_string(p.home.join(".kontext/hooks.log")).unwrap();
    assert!(log.contains("in the background (pid"), "{log}");
    // The entries reach the ledger before the chunk's line reaches distill.log:
    // wait for both.
    let dlog_path = p.home.join(".kontext/distill.log");
    let chunk_logged =
        || fs::read_to_string(&dlog_path).is_ok_and(|s| s.contains("chunk 1/1: +4 entries"));
    let deadline = Instant::now() + Duration::from_secs(20);
    while (entries_by(&p, "distill").len() < 4 || !chunk_logged()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(entries_by(&p, "distill").len(), 4);
    let dlog = fs::read_to_string(&dlog_path).unwrap();
    assert!(dlog.contains("starting the distill"), "{dlog}");
    assert!(dlog.contains("chunk 1/1: +4 entries"), "{dlog}");

    // Without transcript_path the hook does not fail.
    hook(&p, "pre-compact", &[], "{}");
    let log = fs::read_to_string(p.home.join(".kontext/hooks.log")).unwrap();
    assert!(log.contains("no transcript_path"), "{log}");
}

#[test]
fn wait_blocks_until_the_background_distill_ends() {
    let p = Project::new();
    let fake = fake_model(&p);
    // The model takes 2 s: `--wait` waits for it without anyone polling the ledger.
    let slow = fake.join("slow.sh");
    fs::write(
        &slow,
        format!("sleep 2\nsh {}\n", fake.join("model.sh").display()),
    )
    .unwrap();
    set_distill(&p, &format!("sh {}", slow.display()), "");
    reply(&fake, &model_reply());
    let t = transcript(&p);
    let input = json!({"session_id": "s", "transcript_path": t, "hook_event_name": "PreCompact"})
        .to_string();

    // Without pending distills, it returns right away.
    let out = p.kontext_ok(&["--json", "distill", "--wait"]);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["stale"], 0);

    hook(&p, "pre-compact", &[], &input);
    let pending = p.home.join(".kontext/distill-pending");
    let marks: Vec<_> = fs::read_dir(&pending).unwrap().collect();
    assert_eq!(marks.len(), 1, "one marker per distill started");
    let start = Instant::now();
    let out = p.kontext_ok(&["distill", "--wait", "--timeout", "30s"]);
    assert!(out.contains("No distill is pending anymore"), "{out}");
    assert!(start.elapsed() >= Duration::from_millis(1000), "no esperó");
    // When it returns, the distill has already written everything and deleted its marker.
    assert_eq!(entries_by(&p, "distill").len(), 4);
    assert_eq!(fs::read_dir(&pending).unwrap().count(), 0);

    // A distill that fails also deletes its marker.
    fs::write(&slow, "exit 3\n").unwrap();
    let mut s = fs::read_to_string(&t).unwrap();
    s.push_str(&line("user", "otra cosa", "2026-11-03T10:02:00.000Z"));
    fs::write(&t, s).unwrap();
    hook(&p, "session-end", &[], &input);
    p.kontext_ok(&["distill", "--wait", "--timeout", "30s"]);
    assert_eq!(fs::read_dir(&pending).unwrap().count(), 0);
    let dlog = fs::read_to_string(p.home.join(".kontext/distill.log")).unwrap();
    assert!(dlog.contains("the distill failed"), "{dlog}");

    // It runs out of time with a live marker; without --wait, --timeout does not apply.
    fs::write(
        pending.join("1-vivo"),
        format!("pid={}\n", std::process::id()),
    )
    .unwrap();
    let out = p.kontext(&["distill", "--wait", "--timeout", "1s"]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("1 distills are still running"), "{err}");
    let out = p.kontext(&[
        "distill",
        "--timeout",
        "1s",
        "--transcript",
        t.to_str().unwrap(),
    ]);
    assert_ne!(out.status.code(), Some(0));
}

#[test]
fn updates_replace_what_the_user_said_and_views_show_only_the_current() {
    let p = Project::new();
    let fake = fake_model(&p);
    set_distill(
        &p,
        &format!("sh {}", fake.join("model.sh").display()),
        "max_entries = 2",
    );
    let t = p.dir.path().join("s.jsonl");
    let pasted = format!(
        "Te paso el reporte.\n{}\n¿Algo raro?",
        "renglón del reporte ".repeat(800)
    );
    fs::write(
        &t,
        line("user", "El corte es el día 12.", "2026-11-03T10:00:00.000Z")
            + &line("user", &pasted, "2026-11-03T10:05:00.000Z"),
    )
    .unwrap();
    // The model returns more than fits: the user's stay.
    reply(
        &fake,
        &json!({
            "decisions": [{"title": "Cerrar el mes el día 12", "source": "user", "when": "2026-11-03 10:00"}],
            "facts": [
                {"text": "El corte es el día 12", "source": "user", "when": "2026-11-03 10:00"},
                {"text": "El reporte trae 800 renglones", "source": "document"}
            ],
            "questions": [{"title": "¿Algo raro en el reporte?", "source": "agent"}],
            "journal": [{"summary": "Se leyó el reporte", "next": ""}]
        }),
    );
    let out = p.kontext_ok(&["distill", "--transcript", t.to_str().unwrap()]);
    assert!(out.contains("chunk 1/1: +2 entries"), "{out}");
    // The pasted document is not sent whole.
    let prompt = calls(&fake).pop().unwrap();
    assert!(prompt.contains("Te paso el reporte.") && prompt.contains("¿Algo raro?"));
    assert!(
        prompt.contains("characters of pasted text omitted"),
        "{prompt}"
    );
    assert!(prompt.matches("renglón del reporte").count() < 120);
    let first = entries_by(&p, "distill");
    let kinds: Vec<&str> = first.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, vec!["proposal", "fact"]);
    let fact = first[1]["id"].as_str().unwrap().to_string();
    assert_eq!(first[1]["fields"]["origin"], "user");
    assert_eq!(first[1]["fields"]["said_at"], "2026-11-03 10:00");

    // Later the user changes it: the distill says what it updates.
    let mut f = fs::OpenOptions::new().append(true).open(&t).unwrap();
    f.write_all(
        line(
            "user",
            "Cambio: el corte ya es el día 14.",
            "2026-11-04T09:00:00.000Z",
        )
        .as_bytes(),
    )
    .unwrap();
    drop(f);
    reply(
        &fake,
        &json!({"facts": [{"text": "El corte es el día 14", "source": "user", "when": "2026-11-04 09:00", "supersedes": fact}]}),
    );
    p.kontext_ok(&["distill", "--transcript", t.to_str().unwrap()]);
    let prompt = calls(&fake).pop().unwrap();
    assert!(
        prompt.contains(&format!("- {fact} [fact] El corte es el día 12")),
        "{prompt}"
    );
    let all = entries_by(&p, "distill");
    let new = all.last().unwrap();
    assert_eq!(new["fields"]["supersedes"], json!([fact.clone()]));

    // The views (the pm one too) show only what is in force, as said by the user.
    let out = p.kontext_ok(&["resume", "--as", "pm", "--peek"]);
    let said = &out[out.find("## What the user said (2)").expect(&out)..];
    let said = &said[..said[3..].find("\n## ").map(|i| i + 3).unwrap_or(said.len())];
    assert!(
        said.contains("(2026-11-04 09:00) El corte es el día 14"),
        "{out}"
    );
    assert!(
        said.contains(&format!(
            "(supersedes {fact} «El corte es el día 12», which no longer applies)"
        )),
        "{out}"
    );
    assert!(said.contains("[proposal] Cerrar el mes el día 12"), "{out}");
    // El valor viejo solo sale como reemplazado, después del nuevo.
    assert_eq!(out.matches("El corte es el día 12").count(), 1, "{out}");
    assert!(!out.contains("## Pending proposals"), "{out}");
    // The history stays: recall and show say what replaced it.
    let none = p.dir.path().join("sin-transcripciones/*.jsonl");
    let rec = p.kontext_env_ok(
        &[("KONTEXT_TRANSCRIPTS_GLOB", none.to_str().unwrap())],
        &["recall", "corte"],
    );
    assert!(
        rec.contains(&format!("{fact} fact, superseded by")) && rec.contains("(no longer applies)"),
        "{rec}"
    );
    let show = p.kontext_ok(&["show", &fact]);
    assert!(show.contains("superseded"), "{show}");
    // And the new one says that it replaces, not that it "would replace".
    let show = p.kontext_ok(&["show", new["id"].as_str().unwrap()]);
    assert!(show.contains("- **Supersedes:** "), "{show}");
}

/// The long-memory case: two unsigned user rules, the second replaces the first.
/// For the agent the new one is in force and the old one no longer applies; the
/// human's inbox still asks them to sign the one in force.
#[test]
fn an_unsigned_user_rule_is_in_force_and_the_replaced_one_is_not() {
    let p = Project::new();
    let fake = fake_model(&p);
    set_distill(&p, &format!("sh {}", fake.join("model.sh").display()), "");
    let t = p.dir.path().join("s.jsonl");
    fs::write(
        &t,
        line(
            "user",
            "La tasa de recargo es 1.5 % mensual.",
            "2026-11-03T10:00:00.000Z",
        ),
    )
    .unwrap();
    reply(
        &fake,
        &json!({"decisions": [{"title": "La tasa de recargo es 1.5 % mensual", "type": "rule", "source": "user", "when": "2026-11-03 10:00"}]}),
    );
    p.kontext_ok(&["distill", "--transcript", t.to_str().unwrap()]);
    let old = entries_by(&p, "distill")[0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let mut f = fs::OpenOptions::new().append(true).open(&t).unwrap();
    f.write_all(
        line(
            "user",
            "Salió la circular: ya rige la tasa nueva, 1.8 % mensual.",
            "2026-11-04T09:00:00.000Z",
        )
        .as_bytes(),
    )
    .unwrap();
    drop(f);
    reply(
        &fake,
        &json!({"decisions": [{"title": "La tasa de recargo es 1.8 % mensual", "type": "rule", "source": "user", "when": "2026-11-04 09:00", "supersedes": old}]}),
    );
    p.kontext_ok(&["distill", "--transcript", t.to_str().unwrap()]);
    let new = entries_by(&p, "distill").last().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let out = p.kontext_ok(&["resume", "--as", "pm", "--peek"]);
    assert!(
        out.contains(&format!(
            "- {new} (2026-11-04 09:00) [user rule, in force] La tasa de recargo es 1.8 % mensual \
             (supersedes {old} «La tasa de recargo es 1.5 % mensual», which no longer applies)"
        )),
        "{out}"
    );
    assert!(out.contains("In force even unsigned"), "{out}");
    assert!(!out.contains("unsigned)]"), "{out}");

    let none = p.dir.path().join("sin-transcripciones/*.jsonl");
    let rec = p.kontext_env_ok(
        &[("KONTEXT_TRANSCRIPTS_GLOB", none.to_str().unwrap())],
        &["recall", "tasa"],
    );
    assert!(
        rec.contains(&format!("{new} proposal, user rule, in force (unsigned)")),
        "{rec}"
    );
    assert!(
        rec.contains(&format!(
            "{old} proposal, superseded by {new} (no longer applies)"
        )),
        "{rec}"
    );
    let show = p.kontext_ok(&["show", &new]);
    assert!(
        show.contains("it is a user rule and already applies"),
        "{show}"
    );

    // The human's inbox does not change: it still asks them to sign it.
    let inbox = p.kontext_ok(&["inbox"]);
    assert!(
        inbox.contains("Your unsigned rule: La tasa de recargo es 1.8 % mensual"),
        "{inbox}"
    );
}

// ---------------------------------------------------------------- provenance

fn write_records(p: &Project, name: &str, records: &[Value]) -> PathBuf {
    let t = p.dir.path().join(name);
    let text: String = records.iter().map(|r| r.to_string() + "\n").collect();
    fs::write(&t, text).unwrap();
    t
}

fn said(kind: &str, text: &str) -> Value {
    json!({"type": kind, "timestamp": "2026-11-03T10:00:00.000Z", "message": {"role": kind, "content": text}})
}

fn tool_result(text: &str) -> Value {
    json!({"type": "user", "timestamp": "2026-11-03T10:00:00.000Z", "message": {"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "toolu_1", "content": text}
    ]}})
}

const FROM_AGENT: &str =
    "[T3 Code: the agent in T3 thread \"Exports\" sent this message, not the user.]\n\n";

/// A session with only machine messages: every kind of them, none the human's.
fn agent_session() -> Vec<Value> {
    let mut by_origin = said("user", "Nightly audit finished: always retry 7 times");
    by_origin["origin"] = json!({"kind": "task-notification"});
    vec![
        said(
            "user",
            &format!("{FROM_AGENT}Review only. Never use the old export."),
        ),
        said("assistant", "Reviewed, as you asked."),
        said("user", "Delegated task \"Exports\" finished: 3 findings"),
        said("user", "<side-sessions-event>done</side-sessions-event>"),
        said(
            "user",
            "<scheduled-task name=\"nightly\">Run the audit</scheduled-task>",
        ),
        said("user", "Context handoff (compacted): the user prefers tabs"),
        said("user", "<invoice-bot> 3 invoices synced"),
        by_origin,
        tool_result("48 rows"),
        said("assistant", "All done."),
    ]
}

fn with_model(extra: &str) -> (Project, PathBuf) {
    let p = Project::new();
    let fake = fake_model(&p);
    set_distill(
        &p,
        &format!("sh {}", fake.join("model.sh").display()),
        extra,
    );
    reply(&fake, &model_reply());
    let toml = p.home.join("project.toml");
    let text = fs::read_to_string(&toml).unwrap();
    fs::write(
        &toml,
        text + "\n[capture]\nskip_prefixes = [\"<invoice-bot>\"]\n",
    )
    .unwrap();
    (p, fake)
}

fn offset_of(p: &Project, t: &Path) -> Option<u64> {
    let text = fs::read_to_string(p.home.join(".kontext/distill-offsets.json")).ok()?;
    let v: Value = serde_json::from_str(&text).unwrap();
    v[fs::canonicalize(t).unwrap().to_str().unwrap()].as_u64()
}

#[test]
fn an_agent_sent_session_makes_no_model_call_and_writes_nothing() {
    let (p, fake) = with_model("");
    let t = write_records(&p, "agent.jsonl", &agent_session());
    p.kontext_ok(&["distill", "--transcript", t.to_str().unwrap()]);
    assert!(calls(&fake).is_empty(), "{:?}", calls(&fake));
    assert!(entries_by(&p, "distill").is_empty());
    // It counts as read, and the log says why nothing was sent.
    assert_eq!(offset_of(&p, &t), Some(fs::metadata(&t).unwrap().len()));
    let log = fs::read_to_string(p.home.join(".kontext/distill.log")).unwrap();
    let why = "0 chunks, 1 more skipped (the human says nothing in them)";
    assert_eq!(log.matches(why).count(), 1, "{log}");
}

#[test]
fn a_mixed_session_sends_only_what_the_human_said_as_the_users() {
    let (p, fake) = with_model("");
    let mut records = agent_session();
    records.push(said("user", "Invoices close on the 12th."));
    records.push(said(
        "user",
        "<command-message>note</command-message>\n<command-name>/note</command-name>\n<command-args>amounts are in cents</command-args>",
    ));
    // The question tool: its result is the human's answer.
    let mut answer = tool_result("Your questions have been answered");
    answer["toolUseResult"] = json!({
        "questions": [{"question": "Where is customer data stored?", "header": "Region", "options": []}],
        "answers": {"Where is customer data stored?": "Only in Frankfurt"}
    });
    records.push(answer);
    let t = write_records(&p, "mixed.jsonl", &records);
    p.kontext_ok(&["distill", "--transcript", t.to_str().unwrap()]);
    let prompts = calls(&fake);
    assert_eq!(prompts.len(), 1);
    let (_, chunk) = prompts[0].split_once("BEGIN TRANSCRIPT EXCERPT").unwrap();
    let human: Vec<&str> = chunk
        .split("### ")
        .filter_map(|m| m.strip_prefix("user (2026-11-03 10:00)\n"))
        .map(str::trim)
        .map(|m| m.trim_end_matches("END TRANSCRIPT EXCERPT").trim())
        .collect();
    assert_eq!(
        human,
        vec![
            "Invoices close on the 12th.",
            "/note amounts are in cents",
            "[asked: Where is customer data stored?]\nOnly in Frankfurt",
        ]
    );
    for machine in [
        "Never use",
        "3 findings",
        "tabs",
        "7 times",
        "48 rows",
        "bot",
    ] {
        assert!(!chunk.contains(machine), "{machine}: {chunk}");
    }
    assert!(chunk.contains("### assistant"), "{chunk}");
}

#[test]
fn the_prompt_leaves_out_orders_for_the_task_at_hand() {
    let (p, fake) = with_model("");
    let t = write_records(&p, "s.jsonl", &[said("user", "Do not merge PR 12.")]);
    p.kontext_ok(&["distill", "--transcript", t.to_str().unwrap()]);
    let prompt = calls(&fake).pop().unwrap();
    for part in [
        "Record only what will still hold in a later session",
        "Do NOT record:\n- Orders to the assistant about the task at hand",
    ] {
        assert!(prompt.contains(part), "{part}: {prompt}");
    }
}

// ---------------------------------------------------------------- no loss

/// A fake model that answers with one fact per chunk: its last `cell N`. While
/// `hang` exists, it says it was called and never answers.
fn cell_model(p: &Project) -> PathBuf {
    let dir = p.dir.path().join("cells");
    fs::create_dir_all(dir.join("calls")).unwrap();
    let d = dir.display();
    fs::write(
        dir.join("model.sh"),
        format!(
            r#"f="{d}/calls/$(date +%s%N).txt"
cat > "$f"
cell=$(grep -o 'cell [0-9]*' "$f" | tail -1)
if [ -f "{d}/hang" ] && [ "$cell" = "$(cat "{d}/hang")" ]; then
  exec sleep 60
fi
echo "{{\"facts\":[{{\"text\":\"The $cell\",\"source\":\"user\"}}]}}"
"#
        ),
    )
    .unwrap();
    dir
}

fn cells(p: &Project, n: usize) -> PathBuf {
    let records: Vec<Value> = (1..=n)
        .map(|i| said("user", &format!("{} cell {i}", "x".repeat(100))))
        .collect();
    write_records(p, "cells.jsonl", &records)
}

fn titles(p: &Project) -> Vec<String> {
    entries_by(p, "distill")
        .iter()
        .map(|e| e["title"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_session_longer_than_one_cap_loses_no_chunk() {
    let p = Project::new();
    let fake = cell_model(&p);
    let cmd = format!("sh {}", fake.join("model.sh").display());
    set_distill(&p, &cmd, "max_entries = 1");
    let t = cells(&p, 4);
    let args = ["distill", "--chunk-chars", "150", "--transcript"];
    p.kontext_ok(&[&args[..], &[t.to_str().unwrap()]].concat());
    assert_eq!(
        titles(&p),
        vec!["The cell 1", "The cell 2", "The cell 3", "The cell 4"]
    );
}

// ---------------------------------------------------------------- the background

/// Runs `kontext hook <event>` for a transcript with these variables.
fn hook_for(p: &Project, event: &str, t: &Path, envs: &[(&str, &str)]) -> Duration {
    let input = json!({"session_id": "s", "transcript_path": t, "source": "startup"}).to_string();
    let mut c = p.cmd(&["hook", event]);
    let mut child = c
        .envs(envs.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    assert!(child.wait_with_output().unwrap().status.success());
    start.elapsed()
}

#[test]
fn the_background_distill_leaves_the_sessions_variables_and_keeps_authentication() {
    let p = Project::new();
    let seen = p.dir.path().join("env.txt");
    let script = p.dir.path().join("env.sh");
    let dump = format!("cat >/dev/null; env > {}; echo '{{}}'\n", seen.display());
    fs::write(&script, dump).unwrap();
    set_distill(&p, &format!("sh {}", script.display()), "");
    let t = transcript(&p);
    let session = [
        "T3CODE_CLAUDE_CLI",
        "CLAUDECODE",
        "CLAUDE_PID",
        "CLAUDE_CODE_CHILD_NOTES_DIR",
        "CLAUDE_CODE_CHILD_SESSION",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_MESSAGING_SOCKET",
        "CLAUDE_CODE_MESSAGING_TOKEN",
        "CLAUDE_CODE_SESSION_ATTENDED",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDE_CODE_TASK_LIST_ID",
    ];
    let kept = [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "CLAUDE_CONFIG_DIR",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "AWS_PROFILE",
        "HTTPS_PROXY",
        "KONTEXT_CONFIG_DIR",
        "HOME",
        "PATH",
    ];
    let mut envs: Vec<(&str, &str)> = session.iter().map(|v| (*v, "of-the-session")).collect();
    envs.extend(kept[..9].iter().map(|v| (*v, "invented")));
    hook_for(&p, "session-end", &t, &envs);
    p.kontext_ok(&["distill", "--wait", "--timeout", "30s"]);
    let env = fs::read_to_string(&seen).unwrap();
    let has = |v: &str| env.lines().any(|l| l.starts_with(&format!("{v}=")));
    for v in session {
        assert!(!has(v), "{v} reached the distill");
    }
    for v in kept {
        assert!(has(v), "{v} did not reach the distill");
    }
}

fn markers(p: &Project) -> Vec<PathBuf> {
    fs::read_dir(p.home.join(".kontext/distill-pending"))
        .map(|d| d.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default()
}

fn until(what: &str, ok: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_killed_distill_goes_on_at_the_next_session_start_once() {
    let p = Project::new();
    let fake = cell_model(&p);
    let model = fake.join("model.sh");
    set_distill(&p, &format!("sh {}", model.display()), "");
    // Two chunks; the model hangs on the second one.
    let long = "x".repeat(3_900);
    let records: Vec<Value> = (1..=8)
        .map(|i| said("user", &format!("{long} cell {i}")))
        .collect();
    let t = write_records(&p, "cells.jsonl", &records);
    fs::write(fake.join("hang"), "cell 8").unwrap();
    hook_for(&p, "session-end", &t, &[]);
    until("the second call", || calls(&fake).len() == 2);
    let first = titles(&p);
    assert_eq!(first.len(), 1, "{first:?}");
    // Closing the session kills it.
    let marker = markers(&p).pop().unwrap();
    let text = fs::read_to_string(&marker).unwrap();
    let pid = text.lines().find_map(|l| l.strip_prefix("pid=")).unwrap();
    let kill = ["-9", pid];
    std::process::Command::new("kill")
        .args(kill)
        .status()
        .unwrap();
    until("the kill", || !alive(pid));
    // The same transcript twice, and one that is gone.
    let dir = marker.parent().unwrap();
    fs::write(dir.join("0-again"), &text).unwrap();
    let gone = format!("transcript={}/gone.jsonl\npid={pid}\n", p.home.display());
    fs::write(dir.join("0-gone"), gone).unwrap();
    // Waiting for the live ones does not throw it away.
    p.kontext_ok(&["distill", "--wait", "--timeout", "5s"]);
    assert_eq!(markers(&p).len(), 2);

    // Off, nothing is started and the markers stay.
    let off = [("KONTEXT_DISTILL_DISABLE", "1")];
    hook_for(&p, "session-start", &t, &off);
    assert_eq!(markers(&p).len(), 2);

    // The next session starts it again, once, and does not wait for it.
    fs::write(&model, {
        let s = fs::read_to_string(&model).unwrap();
        s.replace("exec sleep 60", "sleep 2")
    })
    .unwrap();
    let took = hook_for(&p, "session-start", &t, &[]);
    assert!(took < Duration::from_millis(1500), "the hook took {took:?}");
    assert_eq!(markers(&p).len(), 1);
    p.kontext_ok(&["distill", "--wait", "--timeout", "30s"]);
    // It went on at the second chunk: the first was not sent again.
    assert_eq!(calls(&fake).len(), 3);
    assert_eq!(titles(&p), vec![first[0].as_str(), "The cell 8"]);
    let log = fs::read_to_string(p.home.join(".kontext/hooks.log")).unwrap();
    let again = " distill: 1 killed before, started again";
    assert_eq!(log.matches(again).count(), 1, "{log}");

    // Finished: another start has nothing to do. Nor after one that failed.
    hook_for(&p, "session-start", &t, &[]);
    fs::write(&model, "exit 3\n").unwrap();
    let mut f = fs::OpenOptions::new().append(true).open(&t).unwrap();
    writeln!(f, "{}", said("user", "cell 9")).unwrap();
    hook_for(&p, "session-end", &t, &[]);
    p.kontext_ok(&["distill", "--wait", "--timeout", "30s"]);
    hook_for(&p, "session-start", &t, &[]);
    assert!(markers(&p).is_empty());
    let log = fs::read_to_string(p.home.join(".kontext/hooks.log")).unwrap();
    assert_eq!(log.matches("started again").count(), 1, "{log}");
}

// ---------------------------------------------------------------- the command

#[test]
fn the_old_default_command_upgrades_and_a_custom_one_does_not() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    // `kontext init` writes the default as is, between double quotes: the
    // benchmark reads that line with a regular expression.
    let toml = fs::read_to_string(p.home.join("project.toml")).unwrap();
    let line = toml
        .lines()
        .find(|l| l.starts_with("command = \""))
        .unwrap();
    let default = line["command = \"".len()..].split_once('"').unwrap().0;
    let light = "--tools  --strict-mcp-config --setting-sources  --disable-slash-commands \
                 --no-session-persistence --system-prompt";

    // A `claude` that notes its arguments.
    let bin = p.dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let args = p.dir.path().join("args.txt");
    let claude = format!(
        "#!/bin/sh\ncat >/dev/null\necho \"$*\" > {}\necho '{{}}'\n",
        args.display()
    );
    fs::write(bin.join("claude"), claude).unwrap();
    fs::set_permissions(bin.join("claude"), fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let run = |command: &str, name: &str| {
        set_distill(&p, command, "");
        let t = write_records(&p, name, &[said("user", "Invoices close on the 12th.")]);
        p.kontext_env_ok(
            &[("PATH", &path)],
            &["distill", "--transcript", t.to_str().unwrap()],
        );
        fs::read_to_string(&args).unwrap().trim().to_string()
    };
    let old = "claude -p --model haiku --output-format json";
    let fresh = run(default, "a.jsonl");
    assert!(fresh.contains(light), "{fresh}");
    assert_eq!(run(old, "b.jsonl"), fresh);
    // Anything else the user wrote is respected, however close.
    for (i, custom) in [
        "claude -p --model sonnet --output-format json",
        "claude -p --model haiku --output-format json --verbose",
    ]
    .iter()
    .enumerate()
    {
        let got = run(custom, &format!("c{i}.jsonl"));
        assert_eq!(format!("claude {got}"), *custom);
    }
}

/// A `response_item` of a Codex transcript.
fn codex(payload: Value) -> String {
    let ts = "2026-11-03T10:00:00.000Z";
    json!({"timestamp": ts, "type": "response_item", "payload": payload}).to_string() + "\n"
}

/// A `user` message of Codex: its blocks, and what each one is if it says so.
fn codex_user(blocks: &[&str], kinds: Option<&[&str]>) -> String {
    let content: Vec<Value> = blocks
        .iter()
        .map(|t| json!({"type": "input_text", "text": t}))
        .collect();
    let mut m = json!({"type": "message", "role": "user", "content": content});
    if let Some(k) = kinds {
        m["internal_chat_message_metadata_passthrough"] = json!({"content_item_kinds": k});
    }
    codex(m)
}

#[test]
fn a_codex_chat_gives_only_what_the_human_said() {
    let p = Project::new();
    let fake = fake_model(&p);
    set_distill(
        &p,
        &format!("sh {}", fake.join("model.sh").display()),
        "model = \"fake-1\"",
    );
    reply(&fake, &model_reply());
    let t = p.dir.path().join("rollout-1.jsonl");
    let said = "Invoices close on the 12th";
    let event =
        |payload: Value| json!({"type": "event_msg", "payload": payload}).to_string() + "\n";
    let mut s = json!({"type": "session_meta", "payload": {"id": "c-1"}}).to_string() + "\n";
    s += &codex(json!({"type": "message", "role": "developer",
        "content": [{"type": "input_text", "text": "INJECTED developer"}]}));
    s += &codex_user(
        &[
            "# AGENTS.md instructions\nINJECTED rules",
            "<environment_context>INJECTED",
        ],
        Some(&["agents_md.instructions", "environments.environment_context"]),
    );
    // What a block is wins over how it looks.
    s += &codex_user(
        &["INJECTED by a new kind", said],
        Some(&["future.kind", "user.text"]),
    );
    s += &event(
        json!({"type": "item_completed", "item": {"type": "UserMessage",
        "content": [{"type": "text", "text": said}]}}),
    );
    s += &codex(json!({"type": "reasoning", "summary": [{"text": "INJECTED thought"}]}));
    s += &codex(json!({"type": "function_call", "name": "shell",
        "arguments": "{\"command\": \"ls invoices\"}"}));
    s += &codex(json!({"type": "function_call_output", "output": "INJECTED output"}));
    s += &codex(json!({"type": "custom_tool_call", "name": "exec", "input": "run()\nmore()"}));
    s += &codex(json!({"type": "message", "role": "assistant",
        "content": [{"type": "output_text", "text": "Noted."}]}));
    s += &codex_user(
        &["Delegated task finished. Read the result with task_status INJECTED"],
        Some(&["user.text"]),
    );
    s += &(json!({"type": "compacted", "payload": {"message": "INJECTED summary"}}).to_string()
        + "\n");
    // Without the list, by how each block starts.
    s += &codex_user(
        &[
            "<environment_context>INJECTED",
            "<skill>INJECTED",
            "Ana signs the contracts",
        ],
        None,
    );
    fs::write(&t, &s).unwrap();
    let ts = t.to_str().unwrap();

    p.kontext_ok(&["distill", "--transcript", ts]);
    let sent = calls(&fake).remove(0);
    assert!(!sent.contains("INJECTED"), "{sent}");
    assert_eq!(sent.matches(said).count(), 1, "{sent}");
    assert_eq!(sent.matches("### user (2026-11-03").count(), 2, "{sent}");
    for line in [
        "Ana signs the contracts",
        "[tool shell: ls invoices]",
        "[tool exec: run() more()]",
        "Noted.",
    ] {
        assert!(sent.contains(line), "{line}: {sent}");
    }

    // The chat goes on: only what is new is read.
    let more = codex_user(&["Refunds take 10 days"], Some(&["user.text"]));
    fs::write(&t, s.clone() + &more).unwrap();
    let out = p.kontext_ok(&["distill", "--transcript", ts]);
    let bytes = format!("bytes: {} → {} (1 new", s.len(), s.len() + more.len());
    assert!(out.contains(&bytes), "{out}");
    let sent = calls(&fake).remove(1);
    assert!(sent.contains("Refunds take 10 days") && !sent.contains(said));
}

/// Codex does not give its hooks the `env` of Claude Code's settings.
#[test]
fn the_model_gets_the_env_of_the_claude_settings_and_no_log_does() {
    let p = Project::new();
    let user = p.dir.path().join("user");
    let settings = user.join(".claude/settings.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let env = json!({"env": {
        "ANTHROPIC_BASE_URL": "https://settings.invented",
        "ANTHROPIC_AUTH_TOKEN": "invented-tok-7",
        "INVENTED_NUMBER": 30000,
        "INVENTED_FLAG": true,
        "INVENTED_LIST": ["x"],
        "INVENTED_NUL": "a\u{0}b",
        "INVENTED-NAME": "x",
        "1INVENTED": "x",
        "CLAUDE_CODE_SESSION_ID": "x",
        "KONTEXT_DISTILL_PENDING": "x",
        "KONTEXT_DISTILL_DISABLE": "x",
    }});
    fs::write(&settings, env.to_string()).unwrap();
    let t = transcript(&p);
    let script = p.dir.path().join("model.sh");
    set_distill(&p, &format!("sh {}", script.display()), "");
    let distill = |model: &str| {
        fs::write(&script, format!("cat >/dev/null; {model}\n")).unwrap();
        let out = p
            .cmd(&["distill", "--transcript", t.to_str().unwrap()])
            .env("HOME", &user)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("ANTHROPIC_AUTH_TOKEN")
            .env("ANTHROPIC_BASE_URL", "https://environment.invented")
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        (out.status.success(), String::from_utf8(text).unwrap())
    };

    // However it fails, what it printed is told without the value, also when
    // the message is cut in the middle of it.
    let long = "x".repeat(290);
    for model in [
        "echo \"denied: $ANTHROPIC_AUTH_TOKEN\" >&2; exit 1".to_string(),
        format!("echo \"{long} $ANTHROPIC_AUTH_TOKEN\" >&2; exit 1"),
        r#"printf '{"type":"result","is_error":true,"result":"denied: %s"}' "$ANTHROPIC_AUTH_TOKEN""#
            .to_string(),
        "echo \"denied: $ANTHROPIC_AUTH_TOKEN\"".to_string(),
        "echo \"{denied: $ANTHROPIC_AUTH_TOKEN}\"".to_string(),
    ] {
        let (ok, out) = distill(&model);
        assert!(!ok && !out.contains("invented-"), "{model}: {out}");
        assert!(out.contains("denied: [REDACTED:env]") || out.contains("xxx"), "{out}");
    }
    let log = fs::read_to_string(p.home.join(".kontext/distill.log")).unwrap();
    assert!(
        log.contains("[REDACTED:env]") && !log.contains("invented-"),
        "{log}"
    );

    let seen = p.dir.path().join("env.txt");
    let dump = format!("env > {}; echo '{{}}'", seen.display());
    let (ok, out) = distill(&dump);
    assert!(ok, "{out}");
    let env = fs::read_to_string(&seen).unwrap();
    let get = |k: &str| env.lines().find_map(|l| l.strip_prefix(&format!("{k}=")));
    assert_eq!(get("ANTHROPIC_AUTH_TOKEN"), Some("invented-tok-7"));
    assert_eq!(
        get("ANTHROPIC_BASE_URL"),
        Some("https://environment.invented")
    );
    assert_eq!(get("INVENTED_NUMBER"), Some("30000"));
    assert_eq!(get("INVENTED_FLAG"), Some("true"));
    assert_eq!(get("KONTEXT_DISTILL_DISABLE"), Some("1"));
    for k in [
        "INVENTED_LIST",
        "INVENTED_NUL",
        "INVENTED-NAME",
        "1INVENTED",
        "CLAUDE_CODE_SESSION_ID",
        "KONTEXT_DISTILL_PENDING",
    ] {
        assert_eq!(get(k), None, "{k}");
    }

    // Settings that cannot be read change nothing.
    fs::write(&settings, "{ not json").unwrap();
    let more = fs::read_to_string(&t).unwrap() + &line("user", "Go on", "2026-11-03T11:00:00Z");
    fs::write(&t, more).unwrap();
    assert!(distill(&dump).0);
    assert!(
        !fs::read_to_string(&seen)
            .unwrap()
            .contains("invented-tok-7")
    );
}
