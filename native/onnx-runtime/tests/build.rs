//! A build's folder, given at start, names the library the process loads and those it loads first.
//! Its own test binary, because the library is chosen once per process. With `ORT_DYLIB_PATH` set
//! the variable wins over the build.
//!
//!     cargo test --manifest-path native/onnx-runtime/Cargo.toml --test build

use astarot_onnx_runtime::{library_path, use_build, Build, LIBRARY_VARIABLE};

#[test]
fn the_build_given_is_the_library_loaded() {
    let override_path = std::env::var_os(LIBRARY_VARIABLE).filter(|value| !value.is_empty());
    let folder = std::env::temp_dir().join("astarot-onnx-runtime-test").join("onnxruntime-cuda").join("lib");
    use_build(&folder, Build::Cuda);
    let expected = override_path.map(std::path::PathBuf::from).unwrap_or_else(|| Build::Cuda.library_in(&folder));
    assert_eq!(library_path(), expected);
    // The first call decides for the process.
    use_build(&folder.join("other"), Build::DirectMl);
    assert_eq!(library_path(), expected);
}
