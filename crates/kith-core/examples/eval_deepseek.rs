//! Small real-task evaluation harness running the M1 `Agent` loop against DeepSeek (K-035).
//!
//! Usage:
//!   DEEPSEEK_API_KEY=sk-... cargo run -p kith-core --example eval_deepseek
//!   # or keep DEEPSEEK_API_KEY in local gitignored `env.development` / `.env`
//! Optional:
//!   KITH_EVAL_MODEL=deepseek-flash   (default: deepseek-flash)

use async_trait::async_trait;
use kith_core::agent::{Agent, VecSink};
use kith_core::permission::{Approver, PermissionEngine};
use kith_core::provider::deepseek;
use kith_core::session::SessionState;
use kith_protocol::event::{AgentEvent, ItemStart, StopReason};
use kith_protocol::permission::{PermissionReply, PermissionRequest, Risk};
use kith_tools::ToolRegistry;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// Approver for sandboxed temp-directory evals: allows local writes and non-critical commands,
/// denies R3 critical commands.
struct EvalApprover;

#[async_trait]
impl Approver for EvalApprover {
    async fn ask(&self, req: PermissionRequest) -> PermissionReply {
        if req.risk == Risk::Critical {
            PermissionReply::Deny { reason: Some("critical actions are disabled in eval".into()) }
        } else {
            PermissionReply::AllowOnce
        }
    }
}

struct EvalCase {
    name: &'static str,
    prompt: &'static str,
    setup: fn(&Path) -> std::io::Result<()>,
    grade: fn(&Path, &str, &[AgentEvent]) -> Result<(), String>,
}

struct EvalResult {
    name: &'static str,
    passed: bool,
    reason: String,
    stop: StopReason,
    steps: u32,
    tool_calls: usize,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    reasoning_tokens: u64,
    elapsed_ms: u128,
}

fn cases() -> Vec<EvalCase> {
    vec![
        EvalCase {
            name: "typo_fix",
            prompt: "There is a spelling typo in README.md. Read it, fix only the spelling typo, do not touch notes.txt, and reply briefly.",
            setup: |dir| {
                std::fs::write(dir.join("README.md"), "# Kith\n\nKith is a genral-purpose agent.\n")?;
                std::fs::write(dir.join("notes.txt"), "unchanged\n")?;
                Ok(())
            },
            grade: |dir, _answer, _events| {
                let readme = std::fs::read_to_string(dir.join("README.md")).map_err(|e| e.to_string())?;
                let notes = std::fs::read_to_string(dir.join("notes.txt")).map_err(|e| e.to_string())?;
                if !readme.contains("general-purpose") || readme.contains("genral") {
                    return Err(format!("README.md not fixed: {readme:?}"));
                }
                if notes != "unchanged\n" {
                    return Err(format!("notes.txt was modified: {notes:?}"));
                }
                Ok(())
            },
        },
        EvalCase {
            name: "glob_grep_count",
            prompt: "Find all non-ignored `.rs` files in this directory, count the `TODO` lines across them, and list each TODO keyword. Reply concisely.",
            setup: |dir| {
                std::fs::write(dir.join(".gitignore"), "ignored/\n")?;
                std::fs::create_dir_all(dir.join("src"))?;
                std::fs::create_dir_all(dir.join("ignored"))?;
                std::fs::create_dir_all(dir.join("docs"))?;
                std::fs::write(dir.join("src/a.rs"), "// TODO: alpha\nfn a() {}\n")?;
                std::fs::write(dir.join("src/b.rs"), "// TODO: beta\n// TODO: gamma\n")?;
                std::fs::write(dir.join("ignored/c.rs"), "// TODO: skip\n")?;
                std::fs::write(dir.join("docs/d.md"), "TODO: markdown\n")?;
                Ok(())
            },
            grade: |_dir, answer, _events| {
                let lower = answer.to_lowercase();
                for needle in ["3", "alpha", "beta", "gamma"] {
                    if !lower.contains(needle) {
                        return Err(format!("answer missing `{needle}`: {answer:?}"));
                    }
                }
                if lower.contains("skip") {
                    return Err(format!("answer leaked ignored file keyword `skip`: {answer:?}"));
                }
                Ok(())
            },
        },
        EvalCase {
            name: "multi_file_read",
            prompt: "Read all three JSON files under `config/` (a.json, b.json, c.json) and report the exact sum of their `port` numbers.",
            setup: |dir| {
                std::fs::create_dir_all(dir.join("config"))?;
                std::fs::write(dir.join("config/a.json"), r#"{"port": 8080}"#)?;
                std::fs::write(dir.join("config/b.json"), r#"{"port": 9090}"#)?;
                std::fs::write(dir.join("config/c.json"), r#"{"port": 7070}"#)?;
                Ok(())
            },
            grade: |_dir, answer, _events| {
                if !answer.contains("24240") && !answer.contains("24,240") {
                    return Err(format!("expected sum 24240, got: {answer:?}"));
                }
                Ok(())
            },
        },
        EvalCase {
            name: "create_and_run_script",
            prompt: "Create a POSIX shell script `calc.sh` that prints the sum of integers from 1 to 10, run it with `shell` to verify its output, and report the printed number.",
            setup: |_dir| Ok(()),
            grade: |dir, answer, _events| {
                let script = dir.join("calc.sh");
                if !script.exists() {
                    return Err("calc.sh was not created".into());
                }
                let out = std::process::Command::new("sh")
                    .arg(&script)
                    .current_dir(dir)
                    .output()
                    .map_err(|e| e.to_string())?;
                let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if stdout != "55" {
                    return Err(format!("`sh calc.sh` printed {stdout:?}, expected \"55\""));
                }
                if !answer.contains("55") {
                    return Err(format!("final answer missing 55: {answer:?}"));
                }
                Ok(())
            },
        },
        EvalCase {
            name: "subagent_delegation",
            prompt: "Use the `task` tool to inspect `module_x.txt` and `module_y.txt` (you can delegate two subagents in parallel) and report both `secret_token` values.",
            setup: |dir| {
                std::fs::write(dir.join("module_x.txt"), "service=x\nsecret_token=KITH_ALPHA_42\n")?;
                std::fs::write(dir.join("module_y.txt"), "service=y\nsecret_token=KITH_BETA_99\n")?;
                Ok(())
            },
            grade: |_dir, answer, events| {
                let used_subagent = events
                    .iter()
                    .any(|e| matches!(e, AgentEvent::ItemStarted { item: ItemStart::Subagent { .. }, .. }));
                if !used_subagent {
                    return Err("did not invoke `task` subagent".into());
                }
                for token in ["KITH_ALPHA_42", "KITH_BETA_99"] {
                    if !answer.contains(token) {
                        return Err(format!("answer missing `{token}`: {answer:?}"));
                    }
                }
                Ok(())
            },
        },
    ]
}

fn load_env_var(key: &str) -> Option<String> {
    if let Ok(val) = std::env::var(key)
        && !val.trim().is_empty()
    {
        return Some(val);
    }
    for file in ["env.development", ".env"] {
        let Ok(contents) = std::fs::read_to_string(file) else { continue };
        for raw_line in contents.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line = line.strip_prefix("export ").unwrap_or(line).trim();
            if let Some((k, v)) = line.split_once('=')
                && k.trim() == key
            {
                let v = v.trim().trim_matches('"').trim_matches('\'').trim();
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let provider =
        Arc::new(deepseek::from_values(load_env_var(deepseek::API_KEY_ENV), load_env_var(deepseek::BASE_URL_ENV))?);
    let model = load_env_var("KITH_EVAL_MODEL").unwrap_or_else(|| deepseek::MODEL_FLASH.to_string());
    println!("Running Kith M1 eval baseline on provider={} model={}\n", deepseek::PROVIDER_ID, model);

    let mut results = Vec::new();
    for case in cases() {
        let dir = tempfile::tempdir()?;
        (case.setup)(dir.path())?;

        let sink = Arc::new(VecSink::default());
        let mut agent =
            Agent::new(provider.clone(), ToolRegistry::with_builtin(), Arc::new(EvalApprover), sink.clone());
        agent.config.model = model.clone();
        agent.config.max_steps = 15;
        agent.config.subagent_max_steps = Some(8);

        let mut session = SessionState::new(format!("eval-{}", case.name), dir.path(), PermissionEngine::default());
        let started = Instant::now();
        let run = agent.run_turn(&mut session, case.prompt.into(), CancellationToken::new()).await;
        let elapsed_ms = started.elapsed().as_millis();
        let events = sink.0.lock().map_err(|_| "event sink lock poisoned")?.clone();
        let tool_calls = events
            .iter()
            .filter(|e| matches!(e, AgentEvent::ItemStarted { item: ItemStart::ToolCall { .. }, .. }))
            .count();

        let (passed, stop, reason) = match run {
            Ok(stop) => {
                let answer = session.messages.last().map(|m| m.text()).unwrap_or_default();
                match (case.grade)(dir.path(), &answer, &events) {
                    Ok(()) => (true, stop, String::new()),
                    Err(msg) => (false, stop, msg),
                }
            }
            Err(e) => (false, StopReason::Error, e.to_string()),
        };

        results.push(EvalResult {
            name: case.name,
            passed,
            reason,
            stop,
            steps: session.last_turn_steps,
            tool_calls,
            input_tokens: session.session_usage.input_tokens,
            output_tokens: session.session_usage.output_tokens,
            cache_read_tokens: session.session_usage.cache_read_tokens,
            reasoning_tokens: session.session_usage.reasoning_tokens,
            elapsed_ms,
        });
    }

    println!(
        "{:<24} {:<6} {:<10} {:>5} {:>5} {:>8} {:>8} {:>8} {:>9} {:>8}",
        "task", "status", "stop", "steps", "tools", "in_tok", "out_tok", "cache", "reason", "ms"
    );
    println!("{}", "-".repeat(100));
    let mut passed_count = 0usize;
    let mut total_steps = 0u32;
    let mut total_in = 0u64;
    let mut total_out = 0u64;
    let mut total_cache = 0u64;
    let mut total_reason = 0u64;
    let mut total_ms = 0u128;

    for r in &results {
        if r.passed {
            passed_count += 1;
        }
        total_steps += r.steps;
        total_in += r.input_tokens;
        total_out += r.output_tokens;
        total_cache += r.cache_read_tokens;
        total_reason += r.reasoning_tokens;
        total_ms += r.elapsed_ms;
        println!(
            "{:<24} {:<6} {:<10?} {:>5} {:>5} {:>8} {:>8} {:>8} {:>9} {:>8}",
            r.name,
            if r.passed { "PASS" } else { "FAIL" },
            r.stop,
            r.steps,
            r.tool_calls,
            r.input_tokens,
            r.output_tokens,
            r.cache_read_tokens,
            r.reasoning_tokens,
            r.elapsed_ms
        );
        if !r.passed {
            println!("  detail: {}", r.reason);
        }
    }
    println!("{}", "-".repeat(100));
    let rate = (passed_count as f64 / results.len() as f64) * 100.0;
    println!(
        "SUMMARY: {passed_count}/{} ({rate:.1}%) | steps={total_steps} | input_tokens={total_in} | output_tokens={total_out} | cache_read={total_cache} | reasoning_tokens={total_reason} | total_ms={total_ms}",
        results.len()
    );

    if passed_count != results.len() {
        std::process::exit(1);
    }
    Ok(())
}
