const PREFIXES: &[(&str, &str)] = &[
    ("claude", "claude"),
    ("chatgpt", "gpt"),
    ("gpt", "gpt"),
    ("codex", "gpt"),
    ("gemini", "gemini"),
    ("gemma", "gemini"),
    ("qwen", "qwen"),
    ("qwq", "qwen"),
    ("llama", "llama"),
    ("mistral", "mistral"),
    ("mixtral", "mistral"),
    ("codestral", "mistral"),
    ("devstral", "mistral"),
    ("magistral", "mistral"),
    ("deepseek", "deepseek"),
    ("grok", "grok"),
    ("glm", "glm"),
    ("kimi", "kimi"),
];

const WORDS: &[(&str, &str)] = &[
    ("opus", "claude"),
    ("sonnet", "claude"),
    ("haiku", "claude"),
    ("fable", "claude"),
    ("sol", "gpt"),
    ("o1", "gpt"),
    ("o3", "gpt"),
    ("o4", "gpt"),
];

pub fn model_family(model: &str) -> Option<&'static str> {
    let lower = model.trim().to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).find_map(|token| {
        PREFIXES
            .iter()
            .find(|(p, _)| token.starts_with(p))
            .or_else(|| WORDS.iter().find(|(w, _)| token == *w))
            .map(|(_, family)| *family)
    })
}

pub fn family_name(raw: &str) -> String {
    model_family(raw).map_or_else(|| raw.trim().to_ascii_lowercase(), String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_come_from_the_model_id() {
        for (model, family) in [
            ("claude-opus-5-5", Some("claude")),
            ("anthropic/claude-sonnet-5-5", Some("claude")),
            ("opus", Some("claude")),
            ("gpt-6.2-sol", Some("gpt")),
            ("o3-mini", Some("gpt")),
            ("gpt-5.3-codex", Some("gpt")),
            ("gemini-4-neon", Some("gemini")),
            ("models/gemini-3-pro", Some("gemini")),
            ("qwen3.8-27b-262k", Some("qwen")),
            ("deepseek-v4", Some("deepseek")),
            ("solar-pro", None),
            ("house-model", None),
            ("", None),
        ] {
            assert_eq!(model_family(model), family, "{model}");
        }
    }

    #[test]
    fn a_family_argument_takes_a_family_or_a_model() {
        assert_eq!(family_name("Claude"), "claude");
        assert_eq!(family_name("gpt-6.2-sol"), "gpt");
        assert_eq!(family_name(" Mystery "), "mystery");
    }
}
