use crate::app::actions::Action;
use crate::slash::command::{CommandExecCtx, CommandResult, SlashCommand, slash_meta};

pub struct BranchCommand;

impl SlashCommand for BranchCommand {
    slash_meta! {
        name: "branch",
        description: "Create a session-tree branch without a model call",
        usage: "/branch [label]",
        takes_args: true,
        args_required: false,
        session_scoped: true,
        arg_placeholder: "[label]",
    }

    fn run(&self, _ctx: &mut CommandExecCtx, args: &str) -> CommandResult {
        let label = match args.trim() {
            "" => None,
            value => Some(value.to_owned()),
        };
        CommandResult::Action(Action::SessionBranch(label))
    }
}

pub struct TreeCommand;

impl SlashCommand for TreeCommand {
    slash_meta! {
        name: "tree",
        description: "Show branches and summaries for this session",
        usage: "/tree",
        session_scoped: true,
    }

    fn run(&self, _ctx: &mut CommandExecCtx, _args: &str) -> CommandResult {
        CommandResult::Action(Action::SessionTree)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_ctx(models: &crate::acp::model_state::ModelState) -> CommandExecCtx<'_> {
        let bundle = Box::leak(Box::new(crate::app::bundle::BundleState::default()));
        CommandExecCtx {
            models,
            session_id: None,
            bundle_state: bundle,
            screen_mode: crate::app::ScreenMode::Inline,
            billing_surface_visible: true,
            usage_command_visible: true,
            pager_state: crate::settings::PagerLocalSnapshot::default(),
        }
    }

    #[test]
    fn branch_label_is_trimmed_and_optional() {
        let command = BranchCommand;
        let models = crate::acp::model_state::ModelState::default();
        let mut ctx = make_ctx(&models);
        let CommandResult::Action(Action::SessionBranch(None)) = command.run(&mut ctx, " ") else {
            panic!("empty label must be None");
        };
        let CommandResult::Action(Action::SessionBranch(Some(label))) =
            command.run(&mut ctx, " side investigation ")
        else {
            panic!("expected label");
        };
        assert_eq!(label, "side investigation");
    }
}
