use std::io::{BufRead, Write};
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn run(args: &[String]) {
    let arg = |name: &str| args.windows(2).find(|a| a[0] == name).unwrap()[1].as_str();
    let number = |name| arg(name).parse::<usize>().unwrap();
    let dir = Path::new(arg("--runtime-dir")).parent().unwrap();
    let sha = arg("--model-sha256");
    let runtime = arg("--runtime-sha256");
    let ids = [10, 11, 12, 13, 14, 15];
    let control = || -> Value {
        std::fs::read(dir.join("control.json")).ok().map(|b| serde_json::from_slice(&b).unwrap()).unwrap_or(json!({}))
    };
    let prepared_flag = args.iter().any(|a| a == "--prepared-rubric");
    assert!(!args.iter().any(|a| a == "--gpu"));
    assert_eq!(std::env::var("CUDA_VISIBLE_DEVICES").unwrap(), "");
    let c = control();
    let model_id = c["modelId"].as_str().unwrap_or("local-muse-glimmer-unridden-v1");
    let shard = args.windows(2).find(|a| a[0] == "--shard").map(|a| a[1].as_str());
    let python_env: Vec<String> = std::env::vars().filter(|(k, _)| k.starts_with("PYTHON")).map(|(k, _)| k).collect();
    let mut launches = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("launches.jsonl")).unwrap();
    writeln!(
        launches,
        "{}",
        json!({
            "argv": args,
            "pid": std::process::id(),
            "cwd": std::env::current_dir().ok().map(|p| p.display().to_string()),
            "path": std::env::var("PATH").ok(),
            "pythonEnv": python_env,
            "shard": shard,
            "preparedFlag": prepared_flag
        })
    )
    .unwrap();
    let mut hello = json!({
        "type":"hello", "protocol_version":3, "model_id":model_id,
        "model_name":"synthetic", "model_sha256":sha, "runtime_sha256":runtime,
        "labels":["A","B","C","D","E","F"], "label_token_ids":ids, "context_size":number("--context"),
        "batch_size":number("--batch"), "ubatch_size":number("--ubatch"), "threads":number("--threads"),
        "max_questions":number("--max-questions"), "batched_mode":false, "batched_context":0,
        "generated_tokens":0, "callbacks_enabled":false, "execution_mode":"full"
    });
    if prepared_flag && model_id == "local-muse-glimmer-unridden-v1" && c["omitCapability"] != true {
        hello["prepared_capability"] = json!("rubric-prefix-v1");
    }
    println!("{hello}");
    let mut resident = None;
    let mut events = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("events.jsonl")).unwrap();
    for line in std::io::stdin().lock().lines() {
        let req: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let id = &req["id"];
        let handle = &req["prepared_id"];
        if req["type"] == "invalidate" {
            resident = None;
            writeln!(events, "{}", json!({"invalidated":handle})).unwrap();
            println!("{}", json!({"type":"invalidated","id":id,"prepared_id":handle}));
            continue;
        }
        let c = control();
        let mut rows = Vec::new();
        for q in req["questions"].as_array().unwrap() {
            let text = q["messages"][0]["content"].as_str().unwrap();
            let (prefix, state) = if handle.is_string() {
                assert_eq!(q["prompt_version"], "unridden-rubric-first-v1");
                let parts = text.split_at(q["shared_prefix_bytes"].as_u64().unwrap() as usize);
                assert!(parts.0.ends_with("\nSTATE:"));
                parts
            } else {
                assert_eq!(q["prompt_version"], "unridden-gemma-choice-v1");
                ("", text)
            };
            let key = handle.as_str().map(|h| (h.to_owned(), hash(prefix.as_bytes())));
            let warm = key.is_some() && resident == key && c["evict"] != true;
            resident = key;
            let used = if warm { 12 } else { 0 };
            let n = q["labels"].as_array().unwrap().len();
            let mut logits = json!(vec![0; n]);
            let scripted = c["logits"].as_object().and_then(|all| all.iter().find(|(said, _)| state.contains(*said)));
            if let Some((_, questions)) = scripted {
                logits = questions[q["id"].as_str().unwrap()].clone();
            } else if c["abstain"] != true {
                logits[usize::from(state.contains("Running tests"))] = json!(8);
            }
            writeln!(
                events,
                "{}",
                json!({
                    "handle":handle,"warm":warm,"prefix":hash(prefix.as_bytes()),"prompt":hash(text.as_bytes()),
                    "leaked":text.contains("do-not-retain"),"generated":0,"tzOverride":std::env::var_os("TZ").is_some()
                })
            )
            .unwrap();
            std::thread::sleep(Duration::from_millis(c["delay"].as_u64().unwrap_or_default()));
            rows.push(json!({
                "id":q["id"],"label_logits":logits,"label_token_ids":&ids[..n], "allowed_label_mass":0.99,
                "full_vocabulary_argmax":{"token_id":10,"logit":8.0}, "prompt_sha256":hash(text.as_bytes()),
                "prompt_tokens":20,"processed_tokens":20-used,"reused_tokens":used,"cache_cleared":!warm,
                "evaluation_mode":"sequential","batch_sequences":1,"timing_ms":0.2
            }));
        }
        let mut reply = json!({
            "type":"result","id":id,"model_sha256":sha,"runtime_sha256":runtime,"execution_mode":"full",
            "generated_tokens":0,"callbacks_enabled":false,"batched_fallback":null,"questions":rows
        });
        if handle.is_string() {
            reply["prepared_id"] = if c["wrongHandle"] == true { json!("wrong") } else { handle.clone() };
            reply["prefix_tokens"] = json!(12);
        }
        println!("{reply}");
    }
}
