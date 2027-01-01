//! Program Resume Protocol (OSC 7577): a program tells the terminal which command brings it back
//! after the terminal restarts. Reports carry a SHA-256 `mac` over the report and a token the
//! terminal puts in the environment, so output that merely passes through the terminal (`cat`,
//! logs, `ssh`) cannot register commands.
//! Spec: <https://www.superlogical.com/rex/docs/build/program-resume>

use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

/// Environment variable through which the terminal hands its token to the first process. A program
/// that reports must keep it from its children: a child that kept it could replace the parent's
/// command or, running with fewer rights, register one that later runs with the user's full rights.
pub const PROGRAM_RESUME_TOKEN_ENV: &str = "OSC7577_TOKEN";

/// Limits every terminal accepts. Longer reports may be ignored, which would leave an older command in place.
const MAX_SEQUENCE_BYTES: usize = 2048;
const MAX_ARGV_ELEMENTS: usize = 64;

/// The command a terminal runs to resume a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramResumeCommand {
    /// Program and arguments. The program is a bare command name looked up on `PATH`, or an absolute path.
    pub argv: Vec<String>,
    /// Absolute working directory to resume in.
    pub cwd: Option<String>,
}

/// Who sends a report. `time` is in seconds since the Unix epoch; terminals ignore reports far from their clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramResumeSender {
    pub token: String,
    pub pid: u32,
    pub time: u64,
}

/// The token from an environment lookup, or `None` when it is unset or empty.
pub fn program_resume_token(value: Option<String>) -> Option<String> {
    value.filter(|token| !token.is_empty())
}

/// Encodes a report of `command`. `None` when the protocol cannot carry the command (control
/// characters, a relative program or cwd, or over the limits); the caller then sends
/// [`format_program_resume_clear`] so the terminal does not resume an older command in its place.
pub fn format_program_resume(command: &ProgramResumeCommand, sender: &ProgramResumeSender) -> Option<String> {
    if !is_reportable_command(command) {
        return None;
    }
    let argv: Vec<String> = command.argv.iter().map(|arg| STANDARD.encode(arg)).collect();
    let mut pairs = vec![format!("argv={}", argv.join(","))];
    if let Some(cwd) = &command.cwd {
        pairs.push(format!("cwd={}", STANDARD.encode(cwd)));
    }
    let sequence = format_report(&pairs, sender);
    (sequence.len() <= MAX_SEQUENCE_BYTES).then_some(sequence)
}

/// Encodes a report that removes the sender's command, for example when the user quits the program.
pub fn format_program_resume_clear(sender: &ProgramResumeSender) -> String {
    format_report(&["clear=1".to_string()], sender)
}

fn format_report(pairs: &[String], sender: &ProgramResumeSender) -> String {
    let body = format!("pid={}:time={}:{}", sender.pid, sender.time, pairs.join(":"));
    // Plain SHA-256 with the token last, not an HMAC: the spec chose it so shell scripts can report with sha256sum.
    let digest = ring::digest::digest(&ring::digest::SHA256, format!("{body}:{}", sender.token).as_bytes());
    let mac: String = digest.as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
    format!("\x1b]7577;{body}:mac={mac}\x1b\\")
}

fn is_reportable_text(text: &str) -> bool {
    !text.chars().any(char::is_control)
}

/// Node's `path.isAbsolute`, which on Windows also takes a rooted path without a drive.
fn is_absolute(path: &str) -> bool {
    Path::new(path).is_absolute() || (cfg!(windows) && path.starts_with(['/', '\\']))
}

fn is_reportable_command(command: &ProgramResumeCommand) -> bool {
    let Some(program) = command.argv.first() else { return false };
    if command.argv.len() > MAX_ARGV_ELEMENTS {
        return false;
    }
    let is_bare_name = !program.is_empty() && !program.starts_with('-') && !program.contains(['/', '\\']);
    if !is_bare_name && !is_absolute(program) {
        return false;
    }
    if let Some(cwd) = &command.cwd
        && !(is_absolute(cwd) && is_reportable_text(cwd))
    {
        return false;
    }
    command.argv.iter().all(|arg| is_reportable_text(arg))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Token, pid and time of the examples in the spec, whose mac values are the real hashes.
    fn sender() -> ProgramResumeSender {
        ProgramResumeSender { token: "dummy-token-replace-me".into(), pid: 74877, time: 1795543200 }
    }

    fn command(argv: &[&str], cwd: Option<&str>) -> ProgramResumeCommand {
        ProgramResumeCommand { argv: argv.iter().map(|arg| arg.to_string()).collect(), cwd: cwd.map(str::to_string) }
    }

    #[test]
    fn matches_the_spec_examples() {
        let nvim = command(&["nvim", "-S", "/home/user/.local/state/nvim/sessions/8f2c1d.vim"], None);
        assert_eq!(
            format_program_resume(&nvim, &sender()).as_deref(),
            Some(
                "\x1b]7577;pid=74877:time=1795543200:argv=bnZpbQ==,LVM=,L2hvbWUvdXNlci8ubG9jYWwvc3RhdGUvbnZpbS9zZXNzaW9ucy84ZjJjMWQudmlt:mac=9dbb99bfb856749a87563839d7ce9062818d78cf25909db93f309e0cd3b1909b\x1b\\"
            )
        );
        let lazygit = command(&["lazygit"], Some("/home/user/src/project"));
        assert_eq!(
            format_program_resume(&lazygit, &sender()).as_deref(),
            Some(
                "\x1b]7577;pid=74877:time=1795543200:argv=bGF6eWdpdA==:cwd=L2hvbWUvdXNlci9zcmMvcHJvamVjdA==:mac=35cb909805c380336efd3689a125acc774a9dec8422a1d21492ebec06ca758e1\x1b\\"
            )
        );
        let wrapper = command(&["resume-wrap", "ssh", "devbox"], None);
        assert_eq!(
            format_program_resume(&wrapper, &ProgramResumeSender { pid: 90412, ..sender() }).as_deref(),
            Some(
                "\x1b]7577;pid=90412:time=1795543200:argv=cmVzdW1lLXdyYXA=,c3No,ZGV2Ym94:mac=e76149d0ba54a83570ffab0583867dacdfa23928ba9d18604f0badea88b62b65\x1b\\"
            )
        );
        assert_eq!(
            format_program_resume_clear(&sender()),
            "\x1b]7577;pid=74877:time=1795543200:clear=1:mac=c30603369f98fef581a4098be889175b0c74f0641e49f8b25f4326cb38f97c93\x1b\\"
        );
    }

    #[test]
    fn keeps_empty_arguments_after_the_program() {
        let report = format_program_resume(&command(&["pi", ""], None), &sender()).unwrap();
        assert!(report.contains(":argv=cGk=,:mac="), "{report:?}");
    }

    #[test]
    fn refuses_commands_the_protocol_cannot_carry() {
        let many: Vec<&str> = std::iter::once("pi").chain(std::iter::repeat_n("x", 64)).collect();
        let long = "x".repeat(2048);
        let unreportable = [
            command(&[], None),
            command(&[""], None),
            command(&["./run.sh"], None),
            command(&["bin/pi"], None),
            command(&["-pi"], None),
            command(&["pi", "line\nbreak"], None),
            command(&["pi", "c1\u{9b}control"], None),
            command(&["pi"], Some("project")),
            command(&["pi"], Some("/tmp/\x1b")),
            command(&many, None),
            command(&["pi", &long], None),
        ];
        for command in unreportable {
            assert_eq!(format_program_resume(&command, &sender()), None, "{command:?}");
        }
        assert!(format_program_resume(&command(&["/usr/local/bin/pi"], Some("/")), &sender()).is_some());
    }

    #[test]
    fn treats_a_missing_or_empty_token_as_no_support() {
        assert_eq!(program_resume_token(Some("abc".into())).as_deref(), Some("abc"));
        assert_eq!(program_resume_token(Some(String::new())), None);
        assert_eq!(program_resume_token(None), None);
    }
}
