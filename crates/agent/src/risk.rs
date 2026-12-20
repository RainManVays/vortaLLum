//! Approval prompts are conservative. Full access is a user account, not an
//! isolation boundary. Only simple, known invocations skip human review.
use serde_json::Value;

fn simple_words(command: &str) -> Option<Vec<String>> {
    if command.contains([
        '*', '?', '[', ']', '\n', '\r', ';', '|', '&', '<', '>', '`', '$', '(', ')', '{', '}',
        '\\', '#', '!',
    ]) {
        return None;
    }
    shlex::split(command).filter(|words| !words.is_empty())
}

// In project mode the narrow forms below are implemented by the file tools.
// Never forward an authorized prefix or the parsed string to an interpreter.
pub(super) fn project_read(command: &str, enabled: &[Value]) -> Option<(&'static str, Value)> {
    let words = simple_words(command)?;
    let (tool, path) = match words.as_slice() {
        [cmd] if cmd == "ls" => ("directory_tree", "."),
        [cmd, path] if cmd == "ls" => ("directory_tree", path.as_str()),
        [cmd, path] if cmd == "cat" => ("read_file", path.as_str()),
        _ => return None,
    };
    if path.starts_with('-') || path.contains(['*', '?', '[', '~']) {
        return None;
    }
    let mut args = serde_json::json!({"path":path});
    crate::registry::validate(tool, &mut args, enabled).ok()?;
    Some((tool, args))
}

pub(super) fn review(runner: &str, args: &Value) -> Option<&'static str> {
    match runner {
        "run_bash" => shell(args["command"].as_str().unwrap_or_default()),
        "run_python" => {
            let code = args["code"].as_str().unwrap_or_default().trim();
            if code
                .strip_prefix("print(")
                .and_then(|s| s.strip_suffix(')'))
                .is_some_and(|expr| {
                    expr.chars()
                        .all(|c| c.is_alphanumeric() || " .,'\"+-*/%_".contains(c))
                })
            {
                None
            } else {
                Some("code")
            }
        }
        _ => None,
    }
}

fn shell(command: &str) -> Option<&'static str> {
    let Some(words) = simple_words(command) else {
        return Some(match command.split_whitespace().next() {
            Some("rm" | "rmdir" | "shred" | "truncate" | "dd" | "mkfs") => "destructive",
            Some("sudo" | "doas" | "su" | "pkexec") => "system",
            _ => "compound",
        });
    };
    let cmd = words[0].as_str();
    let args = &words[1..];
    if args.iter().any(|arg| {
        let path = arg.to_ascii_lowercase();
        [
            ".ssh",
            ".gnupg",
            ".aws",
            ".env",
            "id_rsa",
            "id_ed25519",
            "credentials",
            "/etc/shadow",
            "/proc/self/environ",
            ".key",
            ".pem",
            "secret",
            "token",
        ]
        .iter()
        .any(|part| path.contains(part))
    }) {
        return Some("sensitive");
    }
    match cmd {
        "rm" | "rmdir" | "unlink" | "shred" | "truncate" | "mv" | "dd" | "wipefs" | "mkfs"
        | "cp" | "tee" => Some("destructive"),
        "sudo" | "su" | "doas" | "pkexec" | "chmod" | "chown" | "systemctl" | "shutdown"
        | "reboot" | "kill" | "pkill" | "killall" => Some("system"),
        "curl" | "wget" | "ssh" | "scp" | "rsync" | "nc" => Some("transfer"),
        "date" if !args.is_empty() => Some("system"),
        "file" | "tree" if args.iter().any(|a| a.starts_with('-')) => Some("code"),
        "git"
            if matches!(
                args.first().map(String::as_str),
                Some("status" | "ls-files" | "branch" | "log" | "diff" | "show" | "rev-parse")
            ) && args.iter().skip(1).all(|s| {
                matches!(
                    s.as_str(),
                    "--short"
                        | "--oneline"
                        | "--stat"
                        | "--name-only"
                        | "--cached"
                        | "--staged"
                        | "--show-toplevel"
                        | "-s"
                        | "-sb"
                        | "-a"
                        | "-v"
                )
            }) =>
        {
            None
        }
        "git" => Some("git"),
        "find"
            if args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "-exec"
                        | "-execdir"
                        | "-ok"
                        | "-okdir"
                        | "-delete"
                        | "-fprint"
                        | "-fprint0"
                        | "-fprintf"
                        | "-fls"
                )
            }) =>
        {
            Some("destructive")
        }
        "rg" if args.iter().any(|a| {
            a.starts_with("--pre") || a.starts_with("--host") || a == "-z" || a == "--search-zip"
        }) =>
        {
            Some("code")
        }
        "pwd" | "ls" | "cat" | "head" | "tail" | "wc" | "stat" | "file" | "du" | "df" | "date"
        | "id" | "whoami" | "uname" | "nproc" | "free" | "uptime" | "echo" | "printf"
        | "realpath" | "readlink" | "basename" | "dirname" | "tree" | "grep" | "rg" | "find"
        | "mkdir" | "touch" | "sha256sum" | "which" | "true" | "false" => None,
        _ => Some("code"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn host_checks_entire_command_and_program_arguments() {
        for command in [
            "pwd",
            "ls -la",
            "cat '../folder/note here'",
            "git status --short",
            "rg hello src",
            "find . -type f",
            "nproc",
        ] {
            assert_eq!(shell(command), None, "{command}");
        }
        for command in [
            "rm -r data",
            "sudo reboot",
            "cat .env",
            "cat ~/.ssh/id_rsa",
            "chmod 777 file",
            "git reset --hard",
            "git clean -fd",
            "git branch -D old",
            "git -c foo status",
            "ls && rm x",
            "cat x > y",
            "ls\nrm x",
            "cat $(pwd)",
            "find . -delete",
            "find . -execdir foo +",
            "rg --pre=script text",
            "tree -o file",
            "curl https://example.org",
            "unknown-program",
            "python3 -c 'print(1)'",
        ] {
            assert!(shell(command).is_some(), "{command}");
        }
        assert_eq!(review("run_python", &json!({"code":"print(42)"})), None);
        assert!(review(
            "run_python",
            &json!({"code":"import os; print(os.getcwd())"})
        )
        .is_some());
    }

    #[test]
    fn builtin_read_requires_enabled_schema_and_safe_relative_path() {
        let request = json!({"agent":true,"workspace":"/tmp","settings":{"tools":["read_file","directory_tree"]}});
        let schemas = crate::registry::enabled(&request, false).unwrap().schemas;
        for command in ["ls", "ls src", "cat 'a b.txt'"] {
            assert!(project_read(command, &schemas).is_some(), "{command}");
            assert!(project_read(command, &[]).is_none());
        }
        for command in [
            "ls -a",
            "cat .env",
            "cat ../a",
            "cat /tmp/x",
            "cat a; cat b",
            "cat x | head",
            "cat *.txt",
            "cat a b",
            "ls $HOME",
        ] {
            assert!(project_read(command, &schemas).is_none(), "{command}");
        }
    }
}
