use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

use serde::{Deserialize, Serialize};
use xai_grok_swarm::Board;

use crate::implementations::grok_build::task::types::SessionIdResource;
use crate::types::tool::{ToolKind, ToolNamespace};

pub const SWARM_BOARD_TOOL_NAME: &str = "swarm_board";
static BOARDS: LazyLock<RwLock<HashMap<String, Board>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

pub fn register_swarm_board(agent_id: String, board: Board) {
    BOARDS
        .write()
        .expect("swarm board registry poisoned")
        .insert(agent_id, board);
}

pub fn unregister_swarm_board(agent_id: &str) {
    BOARDS
        .write()
        .expect("swarm board registry poisoned")
        .remove(agent_id);
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SwarmBoardAction {
    Read,
    Post,
    Claim,
    MarkDone,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SwarmBoardInput {
    pub action: SwarmBoardAction,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub addressee_agent_id: Option<String>,
    #[serde(default)]
    pub after_sequence: u64,
    #[serde(default = "default_read_limit")]
    pub limit: usize,
}

fn default_read_limit() -> usize {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmBoardOutput {
    pub posts: Vec<xai_grokzilla_state::BoardPost>,
    pub result: String,
}

impl xai_tool_runtime::ToolOutput for SwarmBoardOutput {}

impl From<SwarmBoardOutput> for crate::types::output::ToolOutput {
    fn from(output: SwarmBoardOutput) -> Self {
        Self::Text(crate::types::output::TextOutput {
            text: serde_json::to_string(&output).unwrap_or_else(|_| output.result),
            consumed_completion_task_id: None,
        })
    }
}

#[derive(Debug, Default)]
pub struct SwarmBoardTool;

impl crate::types::tool_metadata::ToolMetadata for SwarmBoardTool {
    fn kind(&self) -> ToolKind {
        ToolKind::Other
    }
    fn tool_namespace(&self) -> ToolNamespace {
        ToolNamespace::GrokBuild
    }
    fn description_template(&self) -> &str {
        "Read, post, claim, or mark done on your active swarm board. Only the run and agent owning this session may be accessed."
    }
}

impl xai_tool_runtime::Tool for SwarmBoardTool {
    type Args = SwarmBoardInput;
    type Output = SwarmBoardOutput;

    fn id(&self) -> xai_tool_protocol::ToolId {
        xai_tool_protocol::ToolId::new(SWARM_BOARD_TOOL_NAME).expect("valid tool id")
    }

    fn description(
        &self,
        _ctx: &xai_tool_runtime::ListToolsContext,
    ) -> xai_tool_types::ToolDescription {
        xai_tool_types::ToolDescription::new(
            SWARM_BOARD_TOOL_NAME,
            crate::types::tool_metadata::ToolMetadata::sanitized_description_template(self),
        )
    }

    fn capabilities(&self) -> xai_tool_protocol::ToolCapabilities {
        xai_tool_protocol::ToolCapabilities {
            is_read_only: false,
            tool_scope: Some(xai_tool_protocol::ToolScope::Write),
            ..Default::default()
        }
    }

    async fn run(
        &self,
        ctx: xai_tool_runtime::ToolCallContext,
        input: SwarmBoardInput,
    ) -> Result<SwarmBoardOutput, xai_tool_runtime::ToolError> {
        let resources = crate::types::tool_metadata::shared_resources(&ctx)?;
        let session_id = resources
            .lock()
            .await
            .get::<SessionIdResource>()
            .map(|id| id.0.clone())
            .ok_or_else(|| {
                xai_tool_runtime::ToolError::custom(
                    "swarm_not_active",
                    "No swarm board is attached to this session",
                )
            })?;
        let board = BOARDS
            .read()
            .expect("swarm board registry poisoned")
            .get(&session_id)
            .cloned()
            .ok_or_else(|| {
                xai_tool_runtime::ToolError::custom(
                    "swarm_not_active",
                    "No swarm board is attached to this session",
                )
            })?;
        let required = |value: Option<String>, name: &str| {
            value.ok_or_else(|| {
                xai_tool_runtime::ToolError::invalid_arguments(format!("{name} is required"))
            })
        };
        let mut posts = Vec::new();
        let result = match input.action {
            SwarmBoardAction::Read => {
                posts = board
                    .read(input.after_sequence, input.limit.min(1_000))
                    .await
                    .map_err(state_error)?;
                format!("read {} posts", posts.len())
            }
            SwarmBoardAction::Post => board
                .post(required(input.body, "body")?, input.addressee_agent_id)
                .await
                .map_err(state_error)?
                .sequence
                .to_string(),
            SwarmBoardAction::Claim => format!(
                "{:?}",
                board
                    .claim(required(input.task_id, "task_id")?)
                    .await
                    .map_err(state_error)?
            ),
            SwarmBoardAction::MarkDone => {
                let task = board
                    .mark_done(required(input.task_id, "task_id")?)
                    .await
                    .map_err(state_error)?;
                format!("{}: {:?}", task.task_id, task.status)
            }
        };
        Ok(SwarmBoardOutput { posts, result })
    }
}

fn state_error(error: xai_grokzilla_state::StateError) -> xai_tool_runtime::ToolError {
    xai_tool_runtime::ToolError::custom("swarm_state", error.to_string())
}
