use crate::app::actions::Action;
use crate::slash::command::{CommandExecCtx, CommandResult, SlashCommand, slash_meta};

pub struct RewindCommand;

impl SlashCommand for RewindCommand {
    slash_meta! {
        name: "rewind",
        aliases: ["undo"],
        description: "Create a branch at a previous turn",
        usage: "/rewind [point]",
        takes_args: true,
        args_required: false,
        session_scoped: true,
        arg_placeholder: "[point]",
    }

    fn run(&self, _ctx: &mut CommandExecCtx, args: &str) -> CommandResult {
        let point = args.trim();
        if point.is_empty() {
            return CommandResult::Action(Action::RewindShowPicker);
        }
        match point.parse::<usize>() {
            Ok(point) => CommandResult::Action(Action::RewindAt(point)),
            Err(_) => CommandResult::Error("Usage: /rewind [point-number]".into()),
        }
    }
}
