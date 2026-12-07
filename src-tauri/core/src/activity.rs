//! Estado de actividad de la mascota (contrato §10.1). Los hooks
//! `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PermissionRequest` y
//! `Stop` dejan en `activity.json` `{v,mood,label,project,ts}`. Nunca se guarda
//! el prompt ni el contenido de los ficheros. La clasificación herramienta →
//! estado está adaptada de crab-buddy (MIT, ver THIRD_PARTY_NOTICES.md).

use std::io;

use serde_json::{json, Value};

use crate::fsutil::write_atomic;
use crate::paths::TowPaths;

/// Máximo de caracteres del comando y del nombre de fichero en el `label`.
pub const CMD_MAX: usize = 40;
/// Máximo del `label` de `done` (resumen).
pub const DONE_LABEL_MAX: usize = 120;

pub const MOODS: [&str; 12] = [
    "idle", "think", "read", "type", "test", "git", "web", "sub", "mcp", "run", "ask", "done",
];

/// Recorta a `max` caracteres; si corta, el último es `…`.
pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Una sola línea (espacios colapsados) y recortada.
pub fn one_line(s: &str, max: usize) -> String {
    clip(&s.split_whitespace().collect::<Vec<_>>().join(" "), max)
}

/// Nombre del fichero sin ruta (acepta `/` y `\`).
fn file_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
}

fn input_file(tool_input: &Value) -> Option<String> {
    ["file_path", "notebook_path", "path"]
        .iter()
        .filter_map(|k| tool_input.get(*k).and_then(Value::as_str))
        .map(file_name)
        .find(|n| !n.is_empty())
        .map(|n| clip(n, CMD_MAX))
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// ¿Contiene `phrase` como palabra(s) completa(s)?
fn has_phrase(hay: &str, phrase: &str) -> bool {
    let (h, p) = (hay.as_bytes(), phrase.as_bytes());
    let mut from = 0;
    while let Some(i) = hay[from..].find(phrase) {
        let start = from + i;
        let end = start + p.len();
        let before = start == 0 || !is_word_byte(h[start - 1]);
        let after = end >= h.len() || !is_word_byte(h[end]);
        if before && after {
            return true;
        }
        from = start + 1;
        while from < hay.len() && !hay.is_char_boundary(from) {
            from += 1;
        }
    }
    false
}

fn is_test_command(cmd: &str) -> bool {
    const PHRASES: [&str; 12] = [
        "npm test", "npm run test", "pnpm test", "pnpm run test", "yarn test", "yarn run test",
        "pytest", "jest", "vitest", "cargo test", "go test", "node --test",
    ];
    PHRASES.iter().any(|p| has_phrase(cmd, p))
}

/// Subcomando de `git (commit|push|merge|rebase)`, si lo hay.
fn git_sub(cmd: &str) -> Option<&'static str> {
    let toks: Vec<&str> = cmd
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')'))
        .filter(|t| !t.is_empty())
        .collect();
    toks.windows(2).find_map(|w| {
        if w[0] != "git" {
            return None;
        }
        ["commit", "push", "merge", "rebase"]
            .into_iter()
            .find(|s| *s == w[1])
    })
}

/// Clasifica una llamada a herramienta (`PreToolUse`) en `(mood, label)`.
pub fn classify(tool: &str, tool_input: &Value) -> (&'static str, String) {
    match tool {
        "Read" | "Grep" | "Glob" | "LS" => (
            "read",
            match input_file(tool_input) {
                Some(f) => format!("Leyendo {f}"),
                None => "Leyendo archivos".to_string(),
            },
        ),
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => (
            "type",
            match input_file(tool_input) {
                Some(f) => format!("Editando {f}"),
                None => "Editando archivos".to_string(),
            },
        ),
        "Bash" => {
            let raw = tool_input.get("command").and_then(Value::as_str).unwrap_or("");
            let cmd = one_line(raw, usize::MAX);
            if is_test_command(&cmd) {
                ("test", format!("Tests: {}", clip(&cmd, CMD_MAX)))
            } else if let Some(sub) = git_sub(&cmd) {
                ("git", format!("git {sub}"))
            } else {
                ("run", format!("Ejecutando {}", clip(&cmd, CMD_MAX)))
            }
        }
        "WebFetch" | "WebSearch" => ("web", "Buscando en la web".to_string()),
        "Task" | "Agent" => ("sub", "Delegando en un agente".to_string()),
        _ => {
            if let Some(rest) = tool.strip_prefix("mcp__") {
                let srv = rest.split("__").next().unwrap_or("");
                return ("mcp", format!("Usando {}", clip(srv, CMD_MAX)));
            }
            ("run", clip(tool, CMD_MAX))
        }
    }
}

/// Escribe `activity.json` de forma atómica.
pub fn write_activity(
    paths: &TowPaths,
    mood: &str,
    label: &str,
    project: &str,
    ts: u64,
) -> io::Result<()> {
    let v = json!({"v": 1, "mood": mood, "label": label, "project": project, "ts": ts});
    write_atomic(&paths.activity, v.to_string().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(tool: &str, input: Value) -> (&'static str, String) {
        classify(tool, &input)
    }

    #[test]
    fn read_and_edit_tools_use_bare_file_name() {
        for t in ["Read", "Grep", "Glob", "LS"] {
            assert_eq!(
                c(t, json!({"file_path": "C:\\Users\\yo\\src\\main.rs"})),
                ("read", "Leyendo main.rs".into())
            );
        }
        assert_eq!(c("Grep", json!({"pattern": "secreto", "path": "/a/b/dir/"})), ("read", "Leyendo dir".into()));
        assert_eq!(c("Glob", json!({"pattern": "**/*.rs"})), ("read", "Leyendo archivos".into()));
        for t in ["Edit", "Write", "MultiEdit"] {
            assert_eq!(
                c(t, json!({"file_path": "/home/yo/p/lib.rs", "content": "contenido secreto"})),
                ("type", "Editando lib.rs".into())
            );
        }
        assert_eq!(
            c("NotebookEdit", json!({"notebook_path": "/n/a.ipynb"})),
            ("type", "Editando a.ipynb".into())
        );
    }

    #[test]
    fn bash_tests() {
        for cmd in [
            "npm test", "npm run test", "pnpm test", "pnpm run test:unit", "yarn test", "yarn run test",
            "pytest -q", "npx jest src", "npx vitest run", "cd src-tauri && cargo test -p x", "go test ./...",
            "node --test", "CI=1 npm test",
        ] {
            let (m, l) = c("Bash", json!({"command": cmd}));
            assert_eq!(m, "test", "{cmd}");
            assert!(l.starts_with("Tests: "), "{l}");
        }
        for cmd in ["npm install", "echo contest", "cargo build", "my-jester run"] {
            assert_eq!(c("Bash", json!({"command": cmd})).0, "run", "{cmd}");
        }
    }

    #[test]
    fn bash_git_and_run() {
        for sub in ["commit", "push", "merge", "rebase"] {
            assert_eq!(
                c("Bash", json!({"command": format!("git {sub} -m 'x'")})),
                ("git", format!("git {sub}"))
            );
        }
        assert_eq!(c("Bash", json!({"command": "cd a && git push origin main"})).1, "git push");
        assert_eq!(c("Bash", json!({"command": "git status"})), ("run", "Ejecutando git status".into()));
        assert_eq!(c("Bash", json!({"command": "ls -la"})), ("run", "Ejecutando ls -la".into()));
        assert_eq!(c("Bash", json!({})), ("run", "Ejecutando ".into()));
    }

    #[test]
    fn other_tools() {
        assert_eq!(c("WebFetch", json!({"url": "https://x"})), ("web", "Buscando en la web".into()));
        assert_eq!(c("WebSearch", json!({"query": "q"})).0, "web");
        assert_eq!(c("Task", json!({})), ("sub", "Delegando en un agente".into()));
        assert_eq!(c("Agent", json!({})).0, "sub");
        assert_eq!(c("mcp__github__create_issue", json!({})), ("mcp", "Usando github".into()));
        assert_eq!(c("TodoWrite", json!({})), ("run", "TodoWrite".into()));
    }

    #[test]
    fn command_clipped_to_40_and_one_line() {
        let long = format!("echo {}", "x".repeat(200));
        let (_, l) = c("Bash", json!({"command": long}));
        assert_eq!(l.chars().count(), "Ejecutando ".chars().count() + CMD_MAX);
        assert!(l.ends_with('…'));
        let (_, l) = c("Bash", json!({"command": "a\n  b\tc"}));
        assert_eq!(l, "Ejecutando a b c");
        // multibyte: no hace panic
        let (_, l) = c("Bash", json!({"command": "é".repeat(100)}));
        assert!(l.chars().count() <= 11 + CMD_MAX);
    }

    #[test]
    fn labels_never_contain_path_or_content() {
        let (_, l) = c("Read", json!({"file_path": "/very/secret/dir/a.txt"}));
        assert!(!l.contains("secret") && !l.contains('/'));
        let (_, l) = c("Write", json!({"file_path": "C:\\priv\\a.txt", "content": "PASSWORD"}));
        assert!(!l.contains("priv") && !l.contains("PASSWORD") && !l.contains('\\'));
    }

    #[test]
    fn write_activity_is_atomic_json() {
        let d = crate::testutil::TempDir::new();
        let p = TowPaths::in_dir(d.path());
        write_activity(&p, "think", "Pensando", "proj", 7).unwrap();
        let v: Value = serde_json::from_slice(&std::fs::read(&p.activity).unwrap()).unwrap();
        assert_eq!(v, json!({"v":1,"mood":"think","label":"Pensando","project":"proj","ts":7}));
        assert!(MOODS.contains(&"think"));
    }
}
