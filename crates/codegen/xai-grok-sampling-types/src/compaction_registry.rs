use xai_grok_compaction::strategy::{RegistryItem, RegistryItemKind};

use crate::conversation::ConversationItem;

impl RegistryItem for ConversationItem {
    fn kind(&self) -> RegistryItemKind {
        match self {
            Self::System(_) => RegistryItemKind::System,
            Self::User(_) => RegistryItemKind::User,
            Self::Assistant(_) => RegistryItemKind::Assistant,
            Self::ToolResult(_) => RegistryItemKind::ToolResult,
            Self::Reasoning(_) => RegistryItemKind::Reasoning,
            Self::BackendToolCall(_) => RegistryItemKind::Other,
        }
    }

    fn text(&self) -> String {
        self.text_content().to_owned()
    }

    fn tool_call_ids(&self) -> Vec<String> {
        match self {
            Self::Assistant(assistant) => assistant
                .tool_calls
                .iter()
                .map(|call| call.id.to_string())
                .collect(),
            _ => Vec::new(),
        }
    }

    fn tool_result_id(&self) -> Option<&str> {
        match self {
            Self::ToolResult(result) => Some(&result.tool_call_id),
            _ => None,
        }
    }

    fn verbatim_eq(&self, other: &Self) -> bool {
        serde_json::to_vec(self).ok() == serde_json::to_vec(other).ok()
    }

    fn metadata_item(text: String) -> Self {
        <Self as xai_grok_compaction::CompactionItemFactory>::new_user_meta(text)
    }
}
