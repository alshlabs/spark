//! Chat turns against Bifrost's OpenAI-compatible API: request validation,
//! in-memory conversations, the tool loop and client tools run in the browser.

mod charts;
mod conversations;
mod error;
mod history;
mod live;
mod naming;
mod pending;
mod request;
mod steps;
#[cfg(test)]
mod test;
mod turn;
mod wire;

pub use charts::with_chart_instructions;
pub use conversations::Conversations;
pub use error::ChatError;
pub use history::conversation_title;
pub use history::count_turns;
pub use history::display_turns;
pub use history::keep_turns;
pub use history::mentions;
pub use live::LiveChats;
pub use live::LiveEvent;
pub use naming::name_conversation;
pub use naming::summarize_steps;
pub use pending::PendingToolCalls;
pub use request::ChatRequest;
pub use request::truncate_result;
pub use request::valid_conversation_id;
pub use request::validate_mcp_servers;
pub use rig_core::completion::Message;
pub use steps::Steps;
pub use steps::add_summaries;
pub use turn::TurnConfig;
pub use turn::TurnEvent;
pub use turn::run_turn;
