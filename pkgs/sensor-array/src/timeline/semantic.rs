//! Semantic intent expansion and query synthesis for Universal Memory full-text search.
//!
//! Maps high-level developer and agent intents (e.g. "build failure", "network disconnect")
//! into SQLite FTS5 query expressions with tokenization, Porter stemming, and BM25 relevance ranking.

/// Rule specifying primary keywords, optional co-occurrence terms, and expanded search tokens.
struct IntentRule {
    primary: &'static [&'static str],
    secondary: &'static [&'static str],
    expansions: &'static [&'static str],
}

const INTENT_RULES: &[IntentRule] = &[
    IntentRule {
        primary: &[
            "build",
            "compile",
            "compiler",
            "compilation",
            "cargo",
            "rustc",
            "gcc",
            "clang",
            "make",
        ],
        secondary: &[
            "fail", "failed", "failure", "error", "err", "exit", "broken", "panic", "bug", "crash",
        ],
        expansions: &[
            "\"cargo\"",
            "\"rustc\"",
            "\"exit code 101\"",
            "\"build.rs\"",
            "\"compilation\"",
            "\"syntax error\"",
            "\"linker\"",
        ],
    },
    IntentRule {
        primary: &[
            "network",
            "net",
            "wifi",
            "wlan",
            "eth",
            "ethernet",
            "connection",
            "connect",
            "internet",
        ],
        secondary: &[
            "disconnect",
            "disconnected",
            "down",
            "drop",
            "dropped",
            "lost",
            "fail",
            "failed",
            "offline",
            "timeout",
            "deauth",
            "deauthenticated",
        ],
        expansions: &[
            "\"wlan0\"",
            "\"deauthenticated\"",
            "\"carrier down\"",
            "\"link down\"",
            "\"disconnected\"",
            "\"no route\"",
            "\"dns\"",
        ],
    },
    IntentRule {
        primary: &[
            "sandbox",
            "bwrap",
            "bubblewrap",
            "isolation",
            "container",
            "worktree",
        ],
        secondary: &[],
        expansions: &[
            "\"bwrap\"",
            "\"bubblewrap\"",
            "\"namespace\"",
            "\"pivot_root\"",
            "\"worktree\"",
        ],
    },
    IntentRule {
        primary: &[
            "permission",
            "denied",
            "forbidden",
            "unauthorized",
            "access",
            "polkit",
        ],
        secondary: &[],
        expansions: &[
            "\"eacces\"",
            "\"eperm\"",
            "\"permission denied\"",
            "\"operation not permitted\"",
            "\"polkit\"",
        ],
    },
    IntentRule {
        primary: &[
            "crash", "panic", "segfault", "oom", "killed", "fault", "sigkill", "sigsegv",
        ],
        secondary: &[],
        expansions: &[
            "\"panic\"",
            "\"core dumped\"",
            "\"sigsegv\"",
            "\"sigkill\"",
            "\"oom-killer\"",
            "\"backtrace\"",
        ],
    },
    IntentRule {
        primary: &[
            "audio",
            "sound",
            "volume",
            "pipewire",
            "wireplumber",
            "wpctl",
            "mute",
        ],
        secondary: &[],
        expansions: &[
            "\"wpctl\"",
            "\"pipewire\"",
            "\"wireplumber\"",
            "\"sink\"",
            "\"volume\"",
        ],
    },
    IntentRule {
        primary: &[
            "window",
            "workspace",
            "hyprland",
            "monitor",
            "display",
            "compositor",
        ],
        secondary: &[],
        expansions: &[
            "\"hyprland\"",
            "\"workspace\"",
            "\"dispatch\"",
            "\"monitor\"",
        ],
    },
    IntentRule {
        primary: &["systemd", "service", "daemon", "unit"],
        secondary: &[],
        expansions: &["\"systemd\"", "\"restart\"", "\"active\"", "\"failed\""],
    },
    IntentRule {
        primary: &[
            "undo",
            "rollback",
            "revert",
            "reverted",
            "restore",
            "restored",
            "time-travel",
        ],
        secondary: &[],
        expansions: &[
            "\"audit_rollback\"",
            "\"undo_proposal\"",
            "\"rollback\"",
            "\"time_travel\"",
            "\"reverted\"",
        ],
    },
    IntentRule {
        primary: &[
            "synthesize",
            "synthesized",
            "environment",
            "toolchain",
            "packages",
        ],
        secondary: &[],
        expansions: &[
            "\"holodeck_synthesize\"",
            "\"save_synthesized_env\"",
            "\"shell.nix\"",
            "\"mkShell\"",
            "\"holodeck\"",
        ],
    },
];

/// Splits raw user search input into normalized alphanumeric tokens.
#[must_use]
pub fn tokenize(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();

    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }

    if !current.is_empty() {
        tokens.push(current);
    }

    tokens
}

/// Expands semantic domain intents into synonym expressions for FTS5 queries.
#[must_use]
pub fn expand_semantic_intents(tokens: &[String]) -> Vec<String> {
    let mut expansions = Vec::new();

    for rule in INTENT_RULES {
        let has_primary = tokens.iter().any(|t| rule.primary.contains(&t.as_str()));
        let has_secondary = rule.secondary.is_empty()
            || tokens.iter().any(|t| rule.secondary.contains(&t.as_str()));

        if has_primary && has_secondary {
            for exp in rule.expansions {
                let s = (*exp).to_string();
                if !expansions.contains(&s) {
                    expansions.push(s);
                }
            }
        }
    }

    expansions
}

/// Builds an FTS5 search query string combining exact phrases, stemmed tokens, and semantic intents.
///
/// Returns `None` if the input string contains no valid searchable tokens.
#[must_use]
pub fn build_fts_query(raw_query: &str, semantic: bool) -> Option<String> {
    let tokens = tokenize(raw_query);
    if tokens.is_empty() {
        return None;
    }

    let mut parts = Vec::new();

    // 1. Exact phrase if multiple tokens
    if tokens.len() > 1 {
        let phrase = tokens.join(" ");
        parts.push(format!("\"{phrase}\""));
    }

    // 2. AND-conjunction of all tokens (stemmed)
    if tokens.len() > 1 {
        let and_expr = tokens
            .iter()
            .map(|t| format!("\"{t}\""))
            .collect::<Vec<_>>()
            .join(" AND ");
        parts.push(format!("({and_expr})"));
    } else if let Some(single) = tokens.first() {
        parts.push(format!("\"{single}\""));
        // Prefix match for single word
        parts.push(format!("{single}*"));
    }

    // 3. Semantic intent expansions if enabled
    if semantic {
        let intent_expansions = expand_semantic_intents(&tokens);
        if !intent_expansions.is_empty() {
            let or_expr = intent_expansions.join(" OR ");
            parts.push(format!("({or_expr})"));
        }
    }

    // Combine all clauses with OR
    Some(parts.join(" OR "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tokenize_basic() {
        let tokens = tokenize("build failure in Cargo.lock!");
        assert_eq!(tokens, vec!["build", "failure", "in", "cargo", "lock"]);
    }

    #[test]
    fn test_expand_semantic_intents_build() {
        let tokens = vec!["build".to_string(), "failure".to_string()];
        let expansions = expand_semantic_intents(&tokens);
        assert!(expansions.contains(&"\"cargo\"".to_string()));
        assert!(expansions.contains(&"\"exit code 101\"".to_string()));
    }

    #[test]
    fn test_expand_semantic_intents_network() {
        let tokens = vec!["network".to_string(), "disconnect".to_string()];
        let expansions = expand_semantic_intents(&tokens);
        assert!(expansions.contains(&"\"wlan0\"".to_string()));
        assert!(expansions.contains(&"\"deauthenticated\"".to_string()));
    }

    #[test]
    fn test_build_fts_query_single_term() {
        let query = build_fts_query("holodeck", false);
        assert!(query.is_some());
        let q = query.unwrap_or_default();
        assert!(q.contains("\"holodeck\""));
        assert!(q.contains("holodeck*"));
    }

    #[test]
    fn test_build_fts_query_semantic() {
        let query = build_fts_query("build failure", true);
        assert!(query.is_some());
        let q = query.unwrap_or_default();
        assert!(q.contains("\"build failure\""));
        assert!(q.contains("\"exit code 101\""));
    }

    #[test]
    fn test_build_fts_query_empty() {
        assert_eq!(build_fts_query("   !@#$%^&*()   ", false), None);
    }
}
