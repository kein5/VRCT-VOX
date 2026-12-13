//! Exercise the executable with no access to Node or Git.
#[test]
fn file_exit_status_and_annotations() {
    let dir = tempfile::tempdir().unwrap();
    let check = |name: &str, text: &str, code: i32| {
        let file = dir.path().join(name);
        std::fs::write(&file, text).unwrap();
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_text-gates"))
            .env("GITHUB_ACTIONS", "true")
            .env("PATH", "")
            .args(["writing", "--file"])
            .arg(file)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code));
        String::from_utf8(result.stdout).unwrap()
    };
    let warned = check("warned.md", "サーバの設定です。\n", 0);
    let annotation = |output: &str, level: &str, file: &str| {
        let prefix = format!(
            "::{level} file={},line=1,col=1::",
            dir.path().join(file).display()
        );
        assert!(
            output.lines().any(|line| line.starts_with(&prefix)),
            "{output}"
        );
    };
    annotation(&warned, "warning", "warned.md");
    for marker in ["warned.md:1:1: warning: ", "passed with 1 warning(s)"] {
        assert!(warned.contains(marker))
    }
    let failed = check(
        "failed.md",
        "<!-- writing-exempt-start -->\n本文です。\n",
        1,
    );
    annotation(&failed, "error", "failed.md");
    for marker in [
        "failed.md:1:1: error: Invalid writing-exempt marker",
        "why",
        "<!-- writing-exempt-start: bad examples -->",
        "docs/development.md",
    ] {
        assert!(failed.contains(marker))
    }
    check("clean.md", "本文です。\n", 0);
}
