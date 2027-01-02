//! Parse Desktop Entry Exec arguments without adding a shell or interpreting operators.
use std::{
    path::Path,
    process::{Child, Command},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// A validated command description. Displaying or parsing it has no side effects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSpec {
    /// Executable (absolute path or a PATH name).
    pub program: String,
    /// Literal arguments after Desktop Entry field-code expansion.
    pub args: Vec<String>,
    /// Optional working directory declared by the entry.
    pub cwd: Option<String>,
}

impl LaunchSpec {
    /// Display an unambiguous argv preview, not an executable shell command.
    pub fn preview(&self) -> String {
        let argv = std::iter::once(&self.program)
            .chain(self.args.iter())
            .map(|s| format!("{s:?}"))
            .collect::<Vec<_>>()
            .join(" ");
        self.cwd.as_ref().map_or(argv.clone(), |cwd| {
            format!("{argv} · working directory {cwd:?}")
        })
    }

    /// Launch only after the host has received an explicit user action.
    /// No shell is injected, and file/URL field codes are never guessed.
    pub fn launch(&self) -> std::io::Result<()> {
        self.launch_tracked().map(|_| ())
    }

    /// Launch and retain a lightweight lifetime marker, including before a window maps.
    pub(crate) fn launch_tracked(&self) -> std::io::Result<(u32, Arc<AtomicBool>)> {
        Ok(track(self.command().spawn()?))
    }

    /// As [`Self::launch_tracked`], keeping both ends of a conversation.
    #[cfg(feature = "shell")]
    pub(crate) fn launch_connected(
        &self,
    ) -> std::io::Result<(
        (u32, Arc<AtomicBool>),
        std::process::ChildStdin,
        std::process::ChildStdout,
    )> {
        let mut child = self
            .command()
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        Ok((
            track(child),
            input.expect("piped input"),
            output.expect("piped output"),
        ))
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args);
        bd_session::environment::remove_secrets(&mut command);
        if let Some(cwd) = &self.cwd {
            command.current_dir(cwd);
        }
        command
    }
}

fn track(mut child: Child) -> (u32, Arc<AtomicBool>) {
    let pid = child.id();
    let running = Arc::new(AtomicBool::new(true));
    let marker = running.clone();
    std::thread::spawn(move || {
        let _ = child.wait();
        marker.store(false, Ordering::Release);
    });
    (pid, running)
}

pub(super) fn parse_exec(
    exec: &str,
    name: &str,
    icon: Option<&str>,
    source: &Path,
    cwd: Option<String>,
) -> Result<LaunchSpec, &'static str> {
    if exec.len() > 8192 || exec.chars().any(char::is_control) {
        return Err("Unsupported Exec field");
    }
    let tokens = tokenize(exec)?;
    if tokens.first().is_none_or(|t| {
        t.is_empty() || t.contains('%') || (t.contains('/') && !Path::new(t).is_absolute())
    }) {
        return Err("Executable must be a literal PATH name or absolute path");
    }
    if cwd.as_ref().is_some_and(|p| !Path::new(p).is_absolute()) {
        return Err("Working directory must be absolute");
    }
    let mut argv = Vec::new();
    for token in tokens {
        match token.as_str() {
            "%f" | "%F" | "%u" | "%U" => continue, // launcher has no file/URL to open
            "%i" => {
                if let Some(icon) = icon {
                    argv.extend(["--icon".into(), icon.into()]);
                }
            }
            "%c" => argv.push(name.into()),
            "%k" => argv.push(source.to_str().ok_or("Non-UTF8 entry path")?.into()),
            _ => {
                let mut literal = String::new();
                let mut chars = token.chars();
                while let Some(ch) = chars.next() {
                    if ch == '%' {
                        if chars.next() != Some('%') {
                            return Err("Unsupported or embedded Exec field code");
                        }
                        literal.push('%');
                    } else {
                        literal.push(ch);
                    }
                }
                argv.push(literal);
            }
        }
    }
    let program = argv
        .first()
        .filter(|p| !p.is_empty())
        .ok_or("Missing executable")?
        .clone();
    if program.starts_with('-') || program.contains('=') {
        return Err("Unsupported executable");
    }
    Ok(LaunchSpec {
        program,
        args: argv.into_iter().skip(1).collect(),
        cwd,
    })
}

fn tokenize(text: &str) -> Result<Vec<String>, &'static str> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' => {
                let next = chars.next().ok_or("Trailing escape")?;
                if quoted && !matches!(next, '"' | '\\' | '$' | '`') {
                    token.push('\\');
                }
                token.push(next);
                started = true;
            }
            c if c.is_ascii_whitespace() && !quoted => {
                if started {
                    tokens.push(std::mem::take(&mut token));
                    started = false;
                }
            }
            c => {
                token.push(c);
                started = true;
            }
        }
    }
    if quoted {
        return Err("Unclosed Exec quotation");
    }
    if started {
        tokens.push(token);
    }
    Ok(tokens)
}
