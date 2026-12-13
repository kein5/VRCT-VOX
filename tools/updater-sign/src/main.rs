//! Sign a release asset with the existing base64-wrapped Minisign key.
use base64::{engine::general_purpose::STANDARD, Engine};
use minisign::{sign, SecretKeyBox};
use std::{env, fs, path::Path, time::SystemTime};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let [version, file]: [String; 2] = env::args()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "expected version and file")?;
    let name = Path::new(&file)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("bad name")?;
    if version.is_empty()
        || [name, &version]
            .iter()
            .any(|s| s.chars().any(char::is_control))
    {
        return Err("invalid trusted comment field".into());
    }
    let encoded = env::var("TAURI_SIGNING_PRIVATE_KEY")?;
    let password = env::var("TAURI_SIGNING_PRIVATE_KEY_PASSWORD").unwrap_or_default();
    let decoded = String::from_utf8(
        STANDARD
            .decode(encoded.trim())
            .map_err(|_| "bad key encoding")?,
    )
    .map_err(|_| "bad key text")?;
    let key = SecretKeyBox::from_string(&decoded)?.into_secret_key(Some(password))?;
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_secs();
    let comment = format!("timestamp:{now}\tfile:{name}\tversion:{version}");
    let signature = sign(None, &key, fs::File::open(&file)?, Some(&comment), None)?;
    fs::write(
        format!("{file}.sig"),
        STANDARD.encode(signature.to_string()),
    )?;
    Ok(())
}
