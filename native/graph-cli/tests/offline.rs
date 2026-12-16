use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn command(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_astarot-graph"));
    cmd.env("ASTAROT_CONFIG_DIR", dir.join("unused")).arg("--config-dir").arg(dir);
    cmd
}

fn run(dir: &Path, args: &[&str], code: i32) -> Value {
    let out = command(dir).arg("--json").args(args).output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?} {out:?}");
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["ok"], code == 0);
    assert!(!dir.join("unused").exists());
    if code == 0 {
        assert_eq!(result["schema"], "graph-cli-exp-1");
        result["data"].clone()
    } else {
        result["error"].clone()
    }
}

fn validate(dir: &Path, bytes: &[u8], code: i32) {
    let mut child = command(dir)
        .args(["graph", "validate", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{out:?}");
}

#[test]
fn round_trip_preserves_disconnected_routes_and_portable_fields() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let config = br#"{"SELECTED_TAB_NO":"3","AUTH_KEYS":{"key":"never-copy"}}"#;
    fs::write(d.join("config.json"), config).unwrap();
    let p = run(d, &["plan", "save", "default", "--name", "会話"], 0);
    assert_eq!(p["tab"], "3");
    assert!(!p.to_string().contains("never-copy"));
    assert_eq!(p["schema"], 1);
    run(
        d,
        &[
            "graph",
            "set",
            "会話",
            "translate.tab=2",
            "translate.tab2.engine=DeepL",
            "route.chat_chatbox.translate=false",
        ],
        0,
    );
    run(d, &["graph", "disconnect", "1", "chat:text", "chatbox:text"], 0);
    run(
        d,
        &[
            "graph",
            "add",
            "1",
            "file.wav",
            "--id",
            "out.file.chat.wav",
            "--set",
            "source=chat",
        ],
        0,
    );
    let raw = run(d, &["graph", "connect", "1", "mic:text", "file.txt:text"], 0);
    assert_eq!(raw["files"], json!([1, 4, 0, 0]));
    assert_eq!(raw["engines"]["2"], "DeepL_API");
    assert_eq!(raw["schema"], 2);
    assert_eq!(raw, run(d, &["graph", "json", "1", "--raw"], 0));
    let graph = command(d).args(["graph", "json", "1"]).output().unwrap().stdout;
    validate(d, &graph, 0);
    let mut bad: Value = serde_json::from_slice(&graph).unwrap();
    bad["edges"][0]["to"] = json!("in.mic:text");
    validate(d, bad.to_string().as_bytes(), 3);
    let preset = d.join("preset.json");
    let path = preset.to_str().unwrap();
    let shared = run(d, &["plan", "save", "1", "--preset", path], 0);
    assert_eq!(shared["format"], "astarot-routes-1");
    assert!(shared.get("name").is_none());
    run(d, &["plan", "save", "1", "--preset", path], 4);
    run(d, &["plan", "validate", path], 0);
    let copy = run(d, &["plan", "apply", "--preset", path, "--name", "copy"], 0);
    assert_eq!(copy["projectId"], 2);
    assert_eq!(copy["routes"]["chat_chatbox"], json!({"on":false,"translate":false}));
    assert_eq!(copy["files"], raw["files"]);
    run(d, &["graph", "rm", "2", "out.file.chat.wav"], 0);
    let plain = run(d, &["graph", "disconnect", "2", "in.mic:text", "out.file.mic.txt:text"], 0);
    assert_eq!(plain["schema"], 1);
    assert_eq!(fs::read(d.join("config.json")).unwrap(), config);
    assert!(!d.join("secrets.json").exists());
}

#[test]
fn rejected_edits_and_previews_do_not_write() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "draft", "--dry-run"], 0);
    run(d, &["graph", "set", "default", "plan.name=x"], 3);
    assert_eq!(fs::read_dir(d).unwrap().count(), 0);
    run(d, &["plan", "save", "default", "--name", "draft"], 0);
    let path = d.join("1.astarot-graph.json");
    let original = fs::read(&path).unwrap();
    let preview = run(d, &["graph", "set", "1", "plan.name=next", "--dry-run"], 0);
    assert_eq!(preview["after"]["revision"], 2);
    run(d, &["graph", "connect", "1", "speaker:text", "file.wav:text"], 3);
    run(d, &["graph", "connect", "1", "ocr:speech_audio", "file.wav:speech_audio"], 3);
    run(d, &["graph", "add", "1", "plugin"], 3);
    run(
        d,
        &["graph", "set", "1", "plan.name=next", "translate.tab1.engine=unknown"],
        3,
    );
    run(d, &["graph", "set", "1", "translate.tab1.own.1.language=unknown"], 3);
    run(d, &["graph", "set", "1", "plan.name=next", "--expected-rev", "2"], 4);
    run(d, &["plan", "apply", "1"], 5);
    run(d, &["plan", "apply", "--preset", "missing.json"], 6);
    run(d, &["plan", "save", "1"], 2);
    assert_eq!(fs::read(&path).unwrap(), original);
    run(d, &["graph", "set", "1", "plan.name=next", "--expected-rev", "1"], 0);
    run(d, &["graph", "set", "1", "plan.name=stale", "--expected-rev", "1"], 4);
    assert_eq!(run(d, &["plan", "show", "1"], 0)["name"], "next");
}

#[test]
fn broken_and_future_files_are_read_only() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let path = d.join("1.astarot-graph.json");
    for bytes in [b"{".to_vec(), vec![b' '; 65537], br#"{"schema":1,"schema":2}"#.to_vec()] {
        fs::write(&path, &bytes).unwrap();
        run(d, &["plan", "validate", path.to_str().unwrap()], 3);
        run(d, &["plan", "apply", "--preset", path.to_str().unwrap()], 3);
        assert_eq!(run(d, &["plan", "list"], 0)[1]["broken"], true);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let future =
        br#"{"schema":3,"projectId":1,"revision":4,"name":"future","nodes":[{"kind":"external","secret":"never-print"}]}"#;
    fs::write(&path, future).unwrap();
    assert_eq!(run(d, &["plan", "show", "1"], 0)["unresolved"], true);
    run(d, &["graph", "json", "1", "--raw"], 3);
    run(d, &["graph", "validate", "1"], 3);
    run(d, &["graph", "set", "1", "plan.name=new"], 3);
    assert_eq!(fs::read(path).unwrap(), future);
}

#[cfg(unix)]
#[test]
fn only_confirms_a_running_instance_while_the_lock_is_held() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let lock = fs::File::create(d.join(".io.github.kein5.astarot.instance.lock")).unwrap();
    lock.lock().unwrap();
    let save = || {
        command(d)
            .args(["plan", "save", "default", "--name", "copy"])
            .output()
            .unwrap()
    };
    assert!(String::from_utf8(save().stderr).unwrap().contains("reapply"));
    drop(lock);
    assert!(String::from_utf8(save().stderr).unwrap().contains("If ASTAROT"));
}

#[test]
fn rejects_duplicate_and_extra_fields_even_on_otherwise_valid_documents() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "one"], 0);
    let saved = d.join("1.astarot-graph.json");
    let raw = fs::read_to_string(&saved).unwrap();
    run(d, &["plan", "validate", saved.to_str().unwrap()], 0);
    fs::write(&saved, raw.replacen('{', r#"{"revision":1,"#, 1)).unwrap();
    run(d, &["plan", "validate", "1"], 3);
    let path = d.join("preset.json");
    let preset = path.to_str().unwrap();
    let mut portable = run(d, &["plan", "save", "default", "--preset", preset], 0);
    portable["api_key"] = json!("never-echo");
    fs::write(&path, portable.to_string()).unwrap();
    let error = run(d, &["plan", "apply", "--preset", preset], 3);
    assert!(!error.to_string().contains("never-echo"));
    for name in ["config.json", "secrets.json", "2.astarot-graph.json"] {
        let target = d.join(name);
        run(d, &["plan", "save", "default", "--preset", target.to_str().unwrap()], 3);
        assert!(!target.exists());
    }
}

#[test]
fn concurrent_writers_cannot_both_commit_the_same_revision() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "one"], 0);
    let start = |edit: &str| {
        command(d)
            .args(["--json", "graph", "set", "1", edit, "--expected-rev", "1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = start("plan.name=first");
    let second = start("plan.name=second");
    let mut writers = [
        ("first", first.wait_with_output().unwrap()),
        ("second", second.wait_with_output().unwrap()),
    ];
    writers.sort_by_key(|(_, out)| out.status.code());
    let [(winner, success), (_, rejected)] = writers;
    assert!(success.status.success(), "{success:?}");
    let response: Value = serde_json::from_slice(&rejected.stdout).unwrap();
    assert!(
        matches!(
            (rejected.status.code(), response["error"]["code"].as_str()),
            (Some(4), Some("RevisionConflict")) | (Some(6), Some("LockTimeout"))
        ),
        "{rejected:?}"
    );
    let plan = run(d, &["plan", "show", "1"], 0);
    assert_eq!(plan["revision"], 2);
    assert_eq!(plan["name"], winner);
    let stale = run(d, &["graph", "set", "1", "plan.name=retry", "--expected-rev", "1"], 4);
    assert_eq!(stale["code"], "RevisionConflict");
}

#[test]
fn conflicting_selectors_require_an_explicit_id_or_name() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "2"], 0);
    run(d, &["plan", "save", "default", "--name", "Other"], 0);
    run(d, &["plan", "save", "default", "--name", "default"], 0);
    for selector in ["2", "default"] {
        let e = run(d, &["graph", "set", selector, "plan.name=wrong"], 3);
        assert_eq!(e["code"], "ValidationFailed");
    }
    for id in ["id:1", "id:2", "id:3"] {
        assert_eq!(run(d, &["plan", "show", id], 0)["revision"], 1);
    }
    assert_eq!(run(d, &["plan", "show", "id:0"], 0)["projectId"], 0);
    for (selector, id) in [("name:default", 3), ("id:2", 2), ("name:2", 1)] {
        assert_eq!(run(d, &["graph", "set", selector, "translate.tab=2"], 0)["projectId"], id);
    }
}

#[test]
fn validate_prefers_a_saved_name_and_allows_an_explicit_file() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "demo.json"], 0);
    let validate = |s: &str| {
        command(d)
            .current_dir(d)
            .args(["plan", "validate", s])
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(validate("demo.json"), Some(0));
    fs::write(d.join("demo.json"), b"{").unwrap();
    assert_eq!(validate("demo.json"), Some(0));
    assert_eq!(validate("file:demo.json"), Some(3));
    assert_eq!(validate("./demo.json"), Some(3));
    assert_eq!(validate("1.astarot-graph.json"), Some(0));
}

#[test]
fn broken_default_does_not_hide_a_saved_plan_or_block_an_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "copy"], 0);
    fs::write(d.join("config.json"), b"{").unwrap();
    let saved = run(d, &["plan", "show", "1"], 0);
    assert_eq!(saved["name"], "copy");
    assert_eq!(saved.get("providerMatches"), Some(&Value::Null));
    run(d, &["plan", "show", "default"], 3);
    run(d, &["graph", "set", "1", "plan.name=edited"], 0);
}

#[test]
fn option_values_do_not_trigger_help_and_an_engine_mismatch_warns() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    assert_eq!(run(d, &["plan", "save", "default", "--name", "-h"], 0)["name"], "-h");
    let help = command(d).arg("-h").output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8(help.stdout).unwrap().contains("translation engine"));
    let out = command(d)
        .args(["graph", "set", "name:-h", "translate.tab1.engine=DeepL"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8(out.stderr).unwrap().contains("translation engine"));
    assert_eq!(run(d, &["plan", "show", "1"], 0)["providerMatches"], false);
}

#[test]
fn a_case_alias_cannot_block_all_future_saves() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let alias = d.join("1.ASTAROT-GRAPH.JSON");
    fs::write(&alias, b"keep").unwrap();
    let expected = if d.join("1.astarot-graph.json").exists() { 2 } else { 1 };
    assert_eq!(
        run(d, &["plan", "save", "default", "--name", "new"], 0)["projectId"],
        expected
    );
    assert_eq!(fs::read(alias).unwrap(), b"keep");
}

#[test]
fn a_number_can_select_a_name_only_when_the_id_path_is_absent() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "one"], 0);
    run(d, &["plan", "save", "default", "--name", "1"], 0);
    let path = d.join("1.astarot-graph.json");
    let alias = d.join("1.ASTAROT-GRAPH.JSON");
    fs::rename(&path, &alias).unwrap();
    if path.exists() {
        run(d, &["graph", "set", "1", "plan.name=wrong"], 3);
        assert_eq!(run(d, &["plan", "show", "id:1"], 0)["name"], "one");
        assert_eq!(run(d, &["plan", "show", "name:1"], 0)["revision"], 1);
    } else {
        assert_eq!(run(d, &["plan", "show", "1"], 0)["projectId"], 2);
    }
}

#[test]
fn default_tab_falls_back_without_discarding_other_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let path = d.join("config.json");
    for (tab, expected) in [(json!(2), "1"), (json!("99"), "1"), (json!("2"), "2")] {
        let config = json!({"SELECTED_TAB_NO":tab,"ROUTE_SWITCHES":{"mic_chatbox":{"on":false}}}).to_string();
        fs::write(&path, &config).unwrap();
        for args in [
            &["plan", "show", "default"][..],
            &["plan", "save", "default", "--name", "copy"],
        ] {
            let result = run(d, args, 0);
            assert_eq!(result["tab"], expected);
            assert_eq!(result["routes"]["mic_chatbox"]["on"], false);
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), config);
    }
    fs::write(path, b"{").unwrap();
    run(d, &["plan", "save", "default", "--name", "broken"], 3);
}

#[test]
fn broken_high_ids_do_not_block_copies_or_imports() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let preset = d.join("share.json");
    let path = preset.to_str().unwrap();
    run(d, &["plan", "save", "default", "--preset", path], 0);
    for id in [1, 3, u64::MAX] {
        fs::write(d.join(format!("{id}.astarot-graph.json")), b"{").unwrap();
    }
    assert_eq!(run(d, &["plan", "save", "default", "--name", "copy"], 0)["projectId"], 2);
    assert_eq!(run(d, &["plan", "apply", "--preset", path], 0)["projectId"], 4);
    let plans = run(d, &["plan", "list"], 0);
    for id in [1, 3, u64::MAX] {
        assert!(plans.as_array().unwrap().iter().any(|p| p["id"] == id && p["broken"] == true));
        assert_eq!(fs::read(d.join(format!("{id}.astarot-graph.json"))).unwrap(), b"{");
    }
}

#[test]
fn case_aliases_participate_in_name_resolution_only_if_openable() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    for _ in 0..2 {
        run(d, &["plan", "save", "default", "--name", "Demo"], 0);
    }
    let canonical = d.join("1.astarot-graph.json");
    fs::rename(&canonical, d.join("1.ASTAROT-GRAPH.JSON")).unwrap();
    let edit = ["graph", "set", "name:Demo", "plan.name=changed"];
    if canonical.exists() {
        run(d, &edit, 3);
        assert_eq!(run(d, &["plan", "show", "id:1"], 0)["revision"], 1);
        assert_eq!(run(d, &["plan", "show", "id:2"], 0)["revision"], 1);
    } else {
        assert_eq!(run(d, &edit, 0)["projectId"], 2);
    }
}

#[test]
fn a_held_lock_is_distinct_from_a_stale_revision_and_other_io_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    run(d, &["plan", "save", "default", "--name", "one"], 0);
    let path = d.join("config.json.lock");
    let lock = fs::File::options().read(true).write(true).open(&path).unwrap();
    lock.lock().unwrap();
    let edit = ["graph", "set", "1", "plan.name=two", "--expected-rev", "1"];
    assert_eq!(run(d, &edit, 6)["code"], "LockTimeout");
    drop(lock);
    assert_eq!(run(d, &edit, 0)["revision"], 2);
    assert_eq!(run(d, &edit, 4)["code"], "RevisionConflict");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(run(d, &["graph", "set", "1", "plan.name=three"], 6)["code"], "Io");
}

#[test]
fn unknown_engine_only_resets_its_own_tab() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let config = br#"{"SELECTED_TRANSLATION_ENGINES":{"1":"gone","2":"DeepL_API","3":false}}"#;
    fs::write(d.join("config.json"), config).unwrap();
    for args in [&["plan", "show", "default"][..], &["plan", "save", "default", "--name", "copy"]] {
        let plan = run(d, args, 0);
        assert_eq!(plan["engines"]["1"], "CTranslate2");
        assert_eq!(plan["engines"]["2"], "DeepL_API");
        assert_eq!(plan["engines"]["3"], "CTranslate2");
    }
    assert_eq!(fs::read(d.join("config.json")).unwrap(), config);
}

#[test]
fn saves_without_an_instance_lock_give_conditional_advice() {
    let tmp = tempfile::tempdir().unwrap();
    let save =
        |extra: &[&str]| command(tmp.path()).args(["--json", "plan", "save", "default", "--name", "copy"]).args(extra).output().unwrap();
    assert!(save(&["--dry-run"]).stderr.is_empty());
    let out = save(&[]);
    assert!(serde_json::from_slice::<Value>(&out.stdout).unwrap()["ok"] == true);
    let advice = String::from_utf8(out.stderr).unwrap();
    assert!(advice.contains("If ASTAROT") && advice.contains("reapply"), "{advice}");
}

#[test]
fn repeated_modes_are_usage_errors() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(run(tmp.path(), &["--mode", "file", "--mode", "file", "plan", "list"], 2)["code"], "Usage");
}
