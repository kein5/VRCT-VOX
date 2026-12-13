use segal_cpui::FontStrategy;
use std::path::Path;

#[test]
fn discover_bundled_in_finds_repository_noto_sans_jp_variable_font() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repository root");
    let strategy = FontStrategy::discover_bundled_in(&[repo_root]);
    let expected = repo_root.join("fonts").join("NotoSansJP[wght].ttf");
    assert_eq!(
        strategy,
        FontStrategy::FontFile {
            path: expected.clone(),
            fallback_os: true,
        }
    );
    assert_eq!(strategy.font_file_path(), Some(expected.as_path()));
}
