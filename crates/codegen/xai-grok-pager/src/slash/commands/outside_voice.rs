//! `/outside-voice`: configure or invoke the shell-owned independent reviewer.

use crate::slash::command::{CommandExecCtx, CommandResult, SlashCommand, slash_meta};

pub struct OutsideVoiceCommand;

impl SlashCommand for OutsideVoiceCommand {
    slash_meta! {
        name: "outside-voice",
        description: "Configure or request an independent second opinion",
        usage: "/outside-voice off|on|auto|[question]",
    }

    fn run(&self, _ctx: &mut CommandExecCtx, args: &str) -> CommandResult {
        let command = if args.trim().is_empty() {
            "/outside-voice".to_owned()
        } else {
            format!("/outside-voice {args}")
        };
        CommandResult::QueueCommand(command)
    }
}
