//! Helper CLI for generating, signing, and verifying Ed25519 update manifests.
//!
//! Usage:
//!   cargo run -p kith-client --features updater --example update_sign -- keygen
//!   cargo run -p kith-client --features updater --example update_sign -- sign <pkcs8.pem> <file>
//!   cargo run -p kith-client --features updater --example update_sign -- verify <pubkey.b64> <file> <sig.b64>

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair as _};

fn decode_pem(pem: &str) -> Result<Vec<u8>, String> {
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).map(str::trim).collect();
    STANDARD.decode(body).map_err(|err| err.to_string())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("keygen") => {
            let rng = SystemRandom::new();
            let doc = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| "failed to generate Ed25519 key")?;
            let pair = Ed25519KeyPair::from_pkcs8(doc.as_ref()).map_err(|_| "invalid generated key")?;
            println!("private_pkcs8_b64={}", STANDARD.encode(doc.as_ref()));
            println!("public_key_b64={}", STANDARD.encode(pair.public_key().as_ref()));
        }
        Some("sign") if args.len() == 3 => {
            let pem = std::fs::read_to_string(&args[1])?;
            let der = decode_pem(&pem)?;
            let pair = Ed25519KeyPair::from_pkcs8_maybe_unchecked(&der)
                .map_err(|err| format!("invalid PKCS#8 Ed25519 key: {err}"))?;
            let data = std::fs::read(&args[2])?;
            println!("{}", STANDARD.encode(pair.sign(&data).as_ref()));
        }
        Some("verify") if args.len() == 4 => {
            let pub_text = std::fs::read_to_string(&args[1])?;
            let key = kith_client::update::parse_public_key_text(&pub_text)?
                .ok_or("public key file does not contain a key")?;
            let data = std::fs::read(&args[2])?;
            let sig = std::fs::read_to_string(&args[3])?;
            kith_client::update::verify_manifest_signature(&data, &sig, &key)?;
            println!("ok");
        }
        _ => {
            eprintln!(
                "Usage:\n  update_sign keygen\n  update_sign sign <pkcs8.pem> <file>\n  update_sign verify <pubkey.b64> <file> <sig.b64>"
            );
            std::process::exit(2);
        }
    }
    Ok(())
}
