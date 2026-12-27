//! Explicit terminal wrapper for Terminal=true entries. No interpretation by a shell.
use super::LaunchSpec;
use std::path::Path;

/// A configured terminal executable and literal argument prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalCommand {
    program: String,
    prefix: Vec<String>,
}
impl TerminalCommand {
    /// Validate a PATH executable or absolute executable path and literal prefix.
    pub fn new(program: String, prefix: Vec<String>) -> Result<Self, &'static str> {
        if program.is_empty()
            || program.starts_with('-')
            || program.contains('=')
            || program.chars().any(char::is_control)
            || (program.contains('/') && !Path::new(&program).is_absolute())
            || prefix.len() > 32
            || prefix
                .iter()
                .any(|arg| arg.len() > 1024 || arg.chars().any(char::is_control))
        {
            return Err("invalid terminal command");
        }
        Ok(Self { program, prefix })
    }
    /// Wrap a parsed launch command; its original argv and working directory remain intact.
    pub fn wrap(&self, command: LaunchSpec) -> LaunchSpec {
        let mut args = self.prefix.clone();
        args.push(command.program);
        args.extend(command.args);
        LaunchSpec {
            program: self.program.clone(),
            args,
            cwd: command.cwd,
        }
    }
}
