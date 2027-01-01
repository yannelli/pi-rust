//! Tells the terminal how to resume the current session after the terminal restarts (OSC 7577,
//! upstream `ProgramResumeReporter`). Only active when the terminal supplied `OSC7577_TOKEN`. The
//! terminal holds one command per process: it is replaced when the command changes (new, resumed
//! or forked session, first message written) and cleared when the session has no file to resume
//! or the user quits. Ending pi through the terminal (SIGHUP, SIGTERM) keeps it, because that is
//! when the terminal needs it.

use pi_tui::program_resume::{
    PROGRAM_RESUME_TOKEN_ENV, ProgramResumeCommand, ProgramResumeSender, format_program_resume,
    format_program_resume_clear, program_resume_token,
};

use super::mode::InteractiveMode;

/// Take the token out of the environment of every child process and return it. Called before
/// anything starts a child: pi reports its own resume command, and shells, editors, and extension
/// processes must not replace it or register commands that later run with the user's rights.
pub fn take_program_resume_token() -> Option<String> {
    let token = program_resume_token(pi_ai::env::process_env_value(PROGRAM_RESUME_TOKEN_ENV));
    pi_ai::env::remove_child_process_env(PROGRAM_RESUME_TOKEN_ENV);
    token
}

/// Which reports the terminal has received. Each method returns the sequence to write, if any.
pub struct ProgramResumeReporter {
    token: String,
    /// The command the terminal holds for this process. `None` when it holds none.
    reported: Option<ProgramResumeCommand>,
}

impl ProgramResumeReporter {
    pub fn new(token: String) -> Self {
        Self { token, reported: None }
    }

    /// Report `command` if it changed since the last report.
    pub fn report(&mut self, command: Option<ProgramResumeCommand>) -> Option<String> {
        (command != self.reported).then(|| self.send(command))
    }

    /// Report once the session gets a file to resume. No work while a command is reported: after
    /// that it only changes on a session switch, which calls [`Self::report`].
    pub fn report_if_none(&mut self, command: impl FnOnce() -> Option<ProgramResumeCommand>) -> Option<String> {
        if self.reported.is_some() {
            return None;
        }
        self.report(command())
    }

    /// Report `command` even if unchanged. A program that ran while pi was suspended may have
    /// replaced pi's command in a terminal that keeps only the latest one.
    #[cfg(any(unix, test))]
    pub fn report_again(&mut self, command: Option<ProgramResumeCommand>) -> Option<String> {
        (command.is_some() || self.reported.is_some()).then(|| self.send(command))
    }

    /// Remove the command because the user quit.
    pub fn clear(&mut self) -> Option<String> {
        self.reported.is_some().then(|| self.send(None))
    }

    fn send(&mut self, command: Option<ProgramResumeCommand>) -> String {
        let time =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
        let sender = ProgramResumeSender { token: self.token.clone(), pid: std::process::id(), time };
        // A command the protocol cannot carry is cleared, so the terminal does not resume an older one in its place.
        let sequence = command
            .as_ref()
            .and_then(|command| format_program_resume(command, &sender))
            .unwrap_or_else(|| format_program_resume_clear(&sender));
        self.reported = command;
        sequence
    }
}

impl InteractiveMode {
    /// The command printed on exit, run in the session's directory: `--session <id>` finds the
    /// session there. `None` while the session has no file to open.
    fn program_resume_command(&self) -> Option<ProgramResumeCommand> {
        let session = self.session();
        let argv = super::util::resume_args(&session, &self.agent_dir)?;
        let cwd = session.session_manager().cwd().display().to_string();
        Some(ProgramResumeCommand { argv, cwd: Some(cwd) })
    }

    fn write_program_resume(&self, update: impl FnOnce(&mut ProgramResumeReporter) -> Option<String>) {
        let sequence = self.program_resume.borrow_mut().as_mut().and_then(update);
        if let Some(sequence) = sequence {
            self.terminal.borrow_mut().write(&sequence);
        }
    }

    /// Startup and session switches (`/new`, `/resume`, `/fork`).
    pub(super) fn report_program_resume(&self) {
        if self.program_resume.borrow().is_some() {
            let command = self.program_resume_command();
            self.write_program_resume(|reporter| reporter.report(command));
        }
    }

    /// A new session's file appears when its first prompt is written, after that message's
    /// `message_end`; the reply's `message_start` or the run's end sees it.
    pub(super) fn report_program_resume_if_none(&self) {
        self.write_program_resume(|reporter| reporter.report_if_none(|| self.program_resume_command()));
    }

    /// Back in the foreground after Ctrl+Z.
    #[cfg(unix)]
    pub(super) fn report_program_resume_again(&self) {
        if self.program_resume.borrow().is_some() {
            let command = self.program_resume_command();
            self.write_program_resume(|reporter| reporter.report_again(command));
        }
    }

    /// The user quit, so the terminal must not bring pi back.
    pub(super) fn clear_program_resume(&self) {
        self.write_program_resume(ProgramResumeReporter::clear);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(id: &str) -> Option<ProgramResumeCommand> {
        Some(ProgramResumeCommand { argv: vec!["pi".into(), "--session".into(), id.into()], cwd: Some("/w".into()) })
    }

    fn is_clear(sequence: Option<String>) -> bool {
        sequence.is_some_and(|sequence| sequence.contains(":clear=1:"))
    }

    #[test]
    fn reports_changes_and_clears_only_what_it_reported() {
        let mut reporter = ProgramResumeReporter::new("token".into());
        assert_eq!(reporter.clear(), None);
        assert_eq!(reporter.report(None), None);
        assert!(reporter.report(command("a")).is_some_and(|sequence| sequence.starts_with("\x1b]7577;pid=")));
        assert_eq!(reporter.report(command("a")), None);
        assert_eq!(reporter.report_if_none(|| unreachable!("a command is reported")), None);
        assert!(reporter.report_again(command("a")).is_some());
        assert!(reporter.report(command("b")).is_some());
        assert!(is_clear(reporter.report(None)));
        assert_eq!(reporter.report_again(None), None);
        assert!(reporter.report_if_none(|| command("c")).is_some());
        assert!(is_clear(reporter.clear()));
        assert_eq!(reporter.clear(), None);
    }

    #[test]
    fn clears_a_command_the_protocol_cannot_carry() {
        let mut reporter = ProgramResumeReporter::new("token".into());
        let relative = Some(ProgramResumeCommand { argv: vec!["pi".into()], cwd: Some("relative".into()) });
        assert!(is_clear(reporter.report(relative)));
    }
}
