/// Parse tmux configuration from probe output (see `detect.rs` for the probe).
///
/// Consumes the text of `tmux show-options -g prefix`, `tmux list-keys -T prefix`,
/// and the tmux config (`~/.tmux.conf`, else `~/.config/tmux/tmux.conf` — the
/// fallback when the server isn't running), and parses tmux key notation
/// (C-a, M-n, C-Space, F1, ...) into [`keys::Key`] combos. Pure functions —
/// no I/O.
use crate::keys::{self, Key};
use std::collections::HashMap;

/// Auto-detected tmux configuration.
#[derive(Debug, Clone)]
pub struct TmuxDetected {
    /// Detected prefix as a key combo (e.g., `[Ctrl, 'a']`).
    pub prefix: Option<Vec<Key>>,
    /// Map of tmux command → key combo for the key bound to that command.
    /// e.g., "previous-window" → `['p']`, "kill-window" → `[Shift, '7']`
    actions: HashMap<String, Vec<Key>>,
}

impl TmuxDetected {
    /// Look up the key combo bound to a given tmux action/command.
    pub fn key_for_action(&self, action: &str) -> Option<&Vec<Key>> {
        self.actions.get(action)
    }
}

/// Parse tmux configuration from probe output sections.
/// Returns `None` if nothing could be parsed (tmux not present at all).
pub fn parse(prefix_out: &str, keys_out: &str, conf_out: &str) -> Option<TmuxDetected> {
    let prefix = parse_prefix(prefix_out, conf_out);
    let actions = parse_bindings(keys_out, conf_out);

    if prefix.is_none() && actions.is_empty() {
        log::warn!("Tmux detection found nothing. Using config defaults.");
        return None;
    }

    if let Some(ref p) = prefix {
        log::info!("Detected tmux prefix: {p:?}");
    } else {
        log::warn!("Could not detect tmux prefix, using config value");
    }
    log::info!("Detected {} tmux key bindings", actions.len());

    Some(TmuxDetected { prefix, actions })
}

// ── Prefix detection ─────────────────────────────────────────────────

fn parse_prefix(prefix_out: &str, conf_out: &str) -> Option<Vec<Key>> {
    // Prefer the running tmux server's answer. Format: "prefix C-a\n"
    for line in prefix_out.lines() {
        if let Some(key_str) = line.strip_prefix("prefix ") {
            let key_str = key_str.trim();
            if !key_str.is_empty() {
                log::debug!("Prefix from tmux server: {key_str}");
                return parse_tmux_key(key_str);
            }
        }
    }

    // Fallback: parse ~/.tmux.conf directly
    for line in conf_out.lines() {
        let line = line.trim();
        // Match: set -g prefix C-a  or  set-option -g prefix C-a
        if (line.starts_with("set ") || line.starts_with("set-option "))
            && line.contains("prefix")
            && !line.starts_with('#')
        {
            // Extract the key after "prefix"
            if let Some(idx) = line.find("prefix") {
                let after = line[idx + 6..].trim();
                // Skip "prefix2" lines
                if after.starts_with('2') {
                    continue;
                }
                let key_str = after.split_whitespace().next().unwrap_or("");
                if !key_str.is_empty() {
                    log::debug!("Prefix from tmux.conf: {key_str}");
                    return parse_tmux_key(key_str);
                }
            }
        }
    }

    None
}

// ── Binding table detection ──────────────────────────────────────────

fn parse_bindings(keys_out: &str, conf_out: &str) -> HashMap<String, Vec<Key>> {
    let mut actions = HashMap::new();

    // Prefer the running tmux server's binding table
    for line in keys_out.lines() {
        if let Some((vkeys, command)) = parse_binding_line(line) {
            insert_binding(&mut actions, command, vkeys);
        }
    }
    if !actions.is_empty() {
        return actions;
    }

    // Fallback: parse ~/.tmux.conf bind commands
    for line in conf_out.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some((vkeys, command)) = parse_conf_bind(line) {
            insert_binding(&mut actions, command, vkeys);
        }
    }

    actions
}

fn insert_binding(actions: &mut HashMap<String, Vec<Key>>, command: String, vkeys: Vec<Key>) {
    if command.is_empty() {
        return;
    }
    // Store full command (e.g., "resize-pane -Z")
    actions
        .entry(command.clone())
        .or_insert_with(|| vkeys.clone());
    // Also store base command (e.g., "resize-pane") if different
    if let Some(base) = command.split_whitespace().next()
        && base != command
    {
        actions.entry(base.to_string()).or_insert(vkeys);
    }
}

/// Parse a tmux.conf bind/bind-key line.
/// Format: `bind [-r] <key> <command> [args...]` or `bind-key [-r] <key> <command> [args...]`
fn parse_conf_bind(line: &str) -> Option<(Vec<Key>, String)> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }

    let is_bind = matches!(tokens[0], "bind" | "bind-key");
    if !is_bind {
        return None;
    }

    let mut i = 1;
    // Skip flags
    while i < tokens.len() && tokens[i].starts_with('-') {
        // Skip -T <table> pair
        if tokens[i] == "-T" {
            i += 1; // skip the table name
            // If it's not prefix table, skip this binding
            if i < tokens.len() && tokens[i] != "prefix" {
                return None;
            }
        }
        i += 1;
    }

    if i >= tokens.len() {
        return None;
    }

    let key_str = tokens[i];
    let vkeys = parse_tmux_key(key_str)?;

    let cmd_start = i + 1;
    if cmd_start >= tokens.len() {
        return None;
    }

    let command = extract_command(&tokens[cmd_start..]);
    Some((vkeys, command))
}

/// Parse a single `tmux list-keys -T prefix` line.
/// Returns (key_vkeys, extracted_command).
fn parse_binding_line(line: &str) -> Option<(Vec<Key>, String)> {
    // Format: "bind-key [-r] -T prefix <key> <command> [args...]"
    let parts: Vec<&str> = line.split_whitespace().collect();

    // Find "prefix" keyword
    let prefix_idx = parts.iter().position(|&p| p == "prefix")?;
    let key_idx = prefix_idx + 1;
    if key_idx >= parts.len() {
        return None;
    }

    let key_str = parts[key_idx];
    let vkeys = parse_tmux_key(key_str)?;

    let cmd_start = key_idx + 1;
    if cmd_start >= parts.len() {
        return None;
    }

    let command = extract_command(&parts[cmd_start..]);
    Some((vkeys, command))
}

/// Extract the effective tmux command from a binding's command + args.
///
/// Handles wrappers like `confirm-before` and `command-prompt`,
/// and includes semantically important flags (e.g., `-h`, `-v`, `-Z`).
fn extract_command(tokens: &[&str]) -> String {
    if tokens.is_empty() {
        return String::new();
    }

    match tokens[0] {
        "confirm-before" => {
            // Pattern: confirm-before -p "kill-window #W? (y/n)" kill-window
            // Skip flags and quoted strings to find the actual command
            let mut in_quote = false;
            for &token in &tokens[1..] {
                if in_quote {
                    if token.ends_with('"') {
                        in_quote = false;
                    }
                    continue;
                }
                if token.starts_with('-') {
                    continue;
                }
                if token.starts_with('"') {
                    if !token.ends_with('"') || token.len() == 1 {
                        in_quote = true;
                    }
                    continue;
                }
                // Found the actual command
                return token.to_string();
            }
            String::new()
        }
        "command-prompt" => {
            // Pattern: command-prompt [...] { <cmd> ... }
            if let Some(brace_idx) = tokens.iter().position(|&t| t == "{")
                && brace_idx + 1 < tokens.len()
                && tokens[brace_idx + 1] != "}"
            {
                return tokens[brace_idx + 1].to_string();
            }
            String::new()
        }
        // Too complex to extract meaningfully
        "if-shell" | "run-shell" | "display-menu" => String::new(),
        // Internal tmux actions we don't map to gamepad buttons
        "send-keys" | "send-prefix" => String::new(),
        cmd => {
            // Direct command, include single-char flags that change semantics
            // e.g., split-window -h, resize-pane -Z
            let mut result = cmd.to_string();
            for &token in &tokens[1..] {
                if token.starts_with('-') && token.len() == 2 {
                    result.push(' ');
                    result.push_str(token);
                } else {
                    break;
                }
            }
            result
        }
    }
}

// ── Tmux key notation parser ─────────────────────────────────────────

/// Parse tmux key notation into a key combo.
///
/// Delegates to the shared [`keys::parse_combo`] grammar — the single source
/// of truth for config combos and detected tmux binds — which accepts:
/// - Modifier prefixes: `C-a` (Ctrl+A), `M-n` (Alt+N), `S-Left` (Shift+Left)
/// - Named keys after a modifier: `C-Space`, `C-Enter`, `C-Tab`, `C-F1`
/// - Escaped symbols: `\;`, `\#`, `\{`, etc.
/// - Named keys: `Space`, `Enter`, `Up`, `Down`, `F1`…`F24`, etc.
/// - Single characters: `p`, `n`, `c`, `&`, `[`, etc.
pub fn parse_tmux_key(s: &str) -> Option<Vec<Key>> {
    keys::parse_combo(s)
}

// ── Tests ────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ctrl_a() {
        let keys = parse_tmux_key("C-a").unwrap();
        assert_eq!(keys, vec![Key::Ctrl, Key::Char('a')]);
    }

    #[test]
    fn parse_ctrl_b() {
        let keys = parse_tmux_key("C-b").unwrap();
        assert_eq!(keys, vec![Key::Ctrl, Key::Char('b')]);
    }

    #[test]
    fn parse_alt_n() {
        let keys = parse_tmux_key("M-n").unwrap();
        assert_eq!(keys, vec![Key::Alt, Key::Char('n')]);
    }

    #[test]
    fn parse_plain_letter() {
        assert_eq!(parse_tmux_key("p").unwrap(), vec![Key::Char('p')]);
        assert_eq!(parse_tmux_key("n").unwrap(), vec![Key::Char('n')]);
        assert_eq!(parse_tmux_key("c").unwrap(), vec![Key::Char('c')]);
    }

    #[test]
    fn parse_uppercase_letter() {
        let keys = parse_tmux_key("D").unwrap();
        assert_eq!(keys, vec![Key::Shift, Key::Char('d')]);
    }

    #[test]
    fn parse_ampersand() {
        let keys = parse_tmux_key("&").unwrap();
        assert_eq!(keys, vec![Key::Shift, Key::Char('7')]);
    }

    #[test]
    fn parse_left_bracket() {
        let keys = parse_tmux_key("[").unwrap();
        assert_eq!(keys, vec![Key::Char('[')]);
    }

    #[test]
    fn parse_escaped_semicolon() {
        let keys = parse_tmux_key("\\;").unwrap();
        assert_eq!(keys, vec![Key::Char(';')]);
    }

    #[test]
    fn parse_named_key_space() {
        let keys = parse_tmux_key("Space").unwrap();
        assert_eq!(keys, vec![Key::Space]);
    }

    #[test]
    fn parse_pipe() {
        let keys = parse_tmux_key("|").unwrap();
        assert_eq!(keys, vec![Key::Shift, Key::Char('\\')]);
    }

    #[test]
    fn parse_minus() {
        let keys = parse_tmux_key("-").unwrap();
        assert_eq!(keys, vec![Key::Char('-')]);
    }

    #[test]
    fn parse_ctrl_named_keys() {
        assert_eq!(
            parse_tmux_key("C-Space").unwrap(),
            vec![Key::Ctrl, Key::Space]
        );
        assert_eq!(
            parse_tmux_key("C-Enter").unwrap(),
            vec![Key::Ctrl, Key::Enter]
        );
        assert_eq!(parse_tmux_key("C-Tab").unwrap(), vec![Key::Ctrl, Key::Tab]);
        assert_eq!(parse_tmux_key("C-F1").unwrap(), vec![Key::Ctrl, Key::F(1)]);
    }

    #[test]
    fn parse_alt_space() {
        assert_eq!(
            parse_tmux_key("M-Space").unwrap(),
            vec![Key::Alt, Key::Space]
        );
    }

    #[test]
    fn parse_function_keys() {
        assert_eq!(parse_tmux_key("F1").unwrap(), vec![Key::F(1)]);
        assert_eq!(parse_tmux_key("F12").unwrap(), vec![Key::F(12)]);
        assert_eq!(parse_tmux_key("F24").unwrap(), vec![Key::F(24)]);
        assert_eq!(
            parse_tmux_key("S-F1").unwrap(),
            vec![Key::Shift, Key::F(1)]
        );
        assert_eq!(parse_tmux_key("F25"), None);
    }

    #[test]
    fn parse_delegates_to_shared_grammar() {
        // tmux_detect must not grow a second key table: every accepted form
        // equals keys::parse_combo's result.
        for form in [
            "C-a", "M-n", "M-C-a", "M-Up", "S-Left", "M-S-7", "Space", "Enter", "F5", "C-Space",
            "\\;", "&", "|", "p",
        ] {
            assert_eq!(
                parse_tmux_key(form),
                keys::parse_combo(form),
                "tmux form {form:?}"
            );
        }
    }

    #[test]
    fn extract_direct_command() {
        let tokens = vec!["previous-window"];
        assert_eq!(extract_command(&tokens), "previous-window");
    }

    #[test]
    fn extract_command_with_flags() {
        let tokens = vec!["split-window", "-h"];
        assert_eq!(extract_command(&tokens), "split-window -h");

        let tokens = vec!["resize-pane", "-Z"];
        assert_eq!(extract_command(&tokens), "resize-pane -Z");
    }

    #[test]
    fn extract_confirm_before() {
        // confirm-before -p "kill-window #W? (y/n)" kill-window
        let tokens = vec![
            "confirm-before",
            "-p",
            "\"kill-window",
            "#W?",
            "(y/n)\"",
            "kill-window",
        ];
        assert_eq!(extract_command(&tokens), "kill-window");
    }

    #[test]
    fn extract_command_prompt() {
        // command-prompt -I "#W" { rename-window "%%" }
        let tokens = vec![
            "command-prompt",
            "-I",
            "\"#W\"",
            "{",
            "rename-window",
            "\"%%\"",
            "}",
        ];
        assert_eq!(extract_command(&tokens), "rename-window");
    }

    #[test]
    fn binding_line_simple() {
        let line = "bind-key    -T prefix p       previous-window";
        let (keys, cmd) = parse_binding_line(line).unwrap();
        assert_eq!(keys, vec![Key::Char('p')]);
        assert_eq!(cmd, "previous-window");
    }

    #[test]
    fn binding_line_with_repeat_flag() {
        let line = "bind-key -r -T prefix Up      select-pane -U";
        let (keys, cmd) = parse_binding_line(line).unwrap();
        assert_eq!(keys, vec![Key::Up]);
        assert_eq!(cmd, "select-pane -U");
    }

    #[test]
    fn binding_line_confirm_before() {
        let line =
            "bind-key    -T prefix &       confirm-before -p \"kill-window #W? (y/n)\" kill-window";
        let (keys, cmd) = parse_binding_line(line).unwrap();
        assert_eq!(keys, vec![Key::Shift, Key::Char('7')]);
        assert_eq!(cmd, "kill-window");
    }

    #[test]
    fn binding_line_custom_split() {
        let line = "bind-key    -T prefix |       split-window -h";
        let (keys, cmd) = parse_binding_line(line).unwrap();
        assert_eq!(keys, vec![Key::Shift, Key::Char('\\')]);
        assert_eq!(cmd, "split-window -h");
    }

    #[test]
    fn conf_bind_simple() {
        let line = "bind | split-window -h";
        let (keys, cmd) = parse_conf_bind(line).unwrap();
        assert_eq!(keys, vec![Key::Shift, Key::Char('\\')]);
        assert_eq!(cmd, "split-window -h");
    }

    #[test]
    fn conf_bind_with_flag() {
        let line = "bind -r n next-window";
        let (keys, cmd) = parse_conf_bind(line).unwrap();
        assert_eq!(keys, vec![Key::Char('n')]);
        assert_eq!(cmd, "next-window");
    }

    #[test]
    fn conf_bind_key_form() {
        let line = "bind-key r source-file ~/.tmux.conf";
        let (keys, cmd) = parse_conf_bind(line).unwrap();
        assert_eq!(keys, vec![Key::Char('r')]);
        assert_eq!(cmd, "source-file");
    }

    #[test]
    fn conf_bind_non_prefix_table_skipped() {
        // -T copy-mode-vi should be skipped (not prefix table)
        let line = "bind-key -T copy-mode-vi y send-keys -X copy-pipe-and-cancel";
        assert!(parse_conf_bind(line).is_none());
    }
}
