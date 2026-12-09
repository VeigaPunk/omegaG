//! Non-blocking process actions. No action path waits for a child to exit.

use std::process::{Child, Command, Stdio};

/// Split an argv string with shell-style single/double quotes and backslash
/// escapes. The result is passed directly to `execvp`/`CreateProcess`; no
/// expansions, substitutions, redirections, or other shell operations happen.
pub fn parse_argv(input: &str) -> Option<Vec<String>> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Quote {
        None,
        Single,
        Double,
    }

    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote = Quote::None;
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        match quote {
            Quote::Single => {
                if c == '\'' {
                    quote = Quote::None;
                } else {
                    word.push(c);
                }
                started = true;
            }
            Quote::Double => match c {
                '"' => {
                    quote = Quote::None;
                    started = true;
                }
                '\\' => match chars.next() {
                    Some(next @ ('"' | '\\' | '$' | '`' | '\n')) => {
                        if next != '\n' {
                            word.push(next);
                        }
                        started = true;
                    }
                    Some(next) => {
                        word.push('\\');
                        word.push(next);
                        started = true;
                    }
                    None => return None,
                },
                _ => {
                    word.push(c);
                    started = true;
                }
            },
            Quote::None => match c {
                '\'' => {
                    quote = Quote::Single;
                    started = true;
                }
                '"' => {
                    quote = Quote::Double;
                    started = true;
                }
                '\\' => {
                    word.push(chars.next()?);
                    started = true;
                }
                c if c.is_whitespace() => {
                    if started {
                        words.push(std::mem::take(&mut word));
                        started = false;
                    }
                }
                _ => {
                    word.push(c);
                    started = true;
                }
            },
        }
    }
    if quote != Quote::None {
        return None;
    }
    if started {
        words.push(word);
    }
    Some(words)
}

fn reap(child: Child) {
    let pid = child.id();
    let child = std::sync::Arc::new(std::sync::Mutex::new(child));
    let reaped = std::sync::Arc::clone(&child);
    match std::thread::Builder::new()
        .name(format!("ds4cc-reap-{pid}"))
        .spawn(move || {
            let mut child = reaped.lock().expect("child reaper poisoned");
            match child.wait() {
                Ok(status) if !status.success() => {
                    log::debug!("command child {pid} exited with {status}");
                }
                Ok(_) => {}
                Err(error) => log::warn!("could not reap command child {pid}: {error}"),
            }
        }) {
        Ok(_) => {}
        Err(error) => {
            // Thread creation failed. Synchronously waiting here is the only
            // way to guarantee no zombie; this path is exceptional.
            log::warn!("could not start reaper for child {pid}: {error}");
            let _ = child.lock().expect("child reaper poisoned").wait();
        }
    }
}

/// Spawn a detached process with null standard I/O and reap it on a separate
/// thread. This function returns as soon as the OS accepts the process.
pub fn spawn_detached(program: &str, args: &[String]) -> bool {
    log::debug!("spawn {program:?} argv={args:?}");
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        command.creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS);
    }
    match command.spawn() {
        Ok(child) => {
            reap(child);
            true
        }
        Err(error) => {
            log::warn!("could not spawn {program:?}: {error}");
            false
        }
    }
}

pub fn spawn_argv(argv: &[String]) -> bool {
    let Some((program, args)) = argv.split_first() else {
        log::warn!("exec action has an empty argv");
        return false;
    };
    spawn_detached(program, args)
}

pub fn shell(command: &str) -> bool {
    #[cfg(windows)]
    return spawn_detached("cmd", &["/C".into(), command.into()]);
    #[cfg(not(windows))]
    return spawn_detached("sh", &["-c".into(), command.into()]);
}

pub fn hypr(args: &[String]) -> bool {
    #[cfg(target_os = "linux")]
    {
        let mut argv = Vec::with_capacity(args.len() + 1);
        argv.push("dispatch".into());
        argv.extend_from_slice(args);
        spawn_detached("hyprctl", &argv)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = args;
        log::warn!("hypr: is only supported on Linux; action ignored");
        false
    }
}

pub fn tmux(args: &[String]) -> bool {
    #[cfg(target_os = "linux")]
    {
        spawn_detached("tmux", args)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = args;
        log::warn!("tmux: commands are only supported on Linux; action ignored");
        false
    }
}

#[cfg(test)]
mod tests {
    use super::parse_argv;

    #[test]
    fn shell_words_preserve_literal_arguments() {
        assert_eq!(
            parse_argv(r#"printf '%s\n' "hello world" '' a\ b '$HOME'"#),
            Some(vec![
                "printf".into(),
                "%s\\n".into(),
                "hello world".into(),
                "".into(),
                "a b".into(),
                "$HOME".into(),
            ])
        );
    }

    #[test]
    fn shell_words_double_quote_escapes_are_posix_compatible() {
        assert_eq!(
            parse_argv(r#"run "a\$HOME\"\\b" "keep\q""#),
            Some(vec!["run".into(), "a$HOME\"\\b".into(), "keep\\q".into()])
        );
    }

    #[test]
    fn shell_words_reject_incomplete_input() {
        for input in ["unterminated '", "bad \\", "bad \"escape\\"] {
            assert_eq!(parse_argv(input), None, "{input:?}");
        }
    }
}
