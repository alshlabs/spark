use rig_core::catalog::ModelFacts;
use rig_core::completion::Accepts;
use rig_core::completion::AssistantContent;
use rig_core::completion::CompletionRequest;
use rig_core::completion::LaterSystem;
use rig_core::completion::Media;
use rig_core::completion::Pairing;
use rig_core::completion::ReplayTarget;
use rig_core::completion::options::OptionFields;
use rig_core::completion::options::OptionMap;
use rig_core::error::EncodeError;
use rig_core::message::Api;
use rig_core::message::Origin;
use rig_core::providers::openai::wire::Chat;
use rig_core::wire::Descriptor;
use rig_core::wire::Mode;
use rig_core::wire::Request;
use rig_core::wire::Wire;

/// rig's Chat Completions wire, for chats whose MCP servers may all be
/// unavailable in a later turn. rig sends a request that declares no tools
/// its history's tool calls and results as plain text (`tools_as_text` in
/// `rig-core/src/completion/history.rs`); with `mcp_tools` set, the request
/// counts as declaring tools, so they stay structured. Every other answer is
/// Chat's, except that `images` says whether the model reads images: rig's
/// catalog doesn't know Bifrost's model names. If not, rig sends a
/// placeholder for those in the history.
#[derive(Clone, Debug)]
pub(super) struct BifrostChat {
  pub(super) chat: Chat,
  pub(super) mcp_tools: bool,
  pub(super) images: bool,
}

impl Wire for BifrostChat {
  type Op = <Chat as Wire>::Op;
  type Payload = <Chat as Wire>::Payload;
  type Frame = <Chat as Wire>::Frame;
  type Event = <Chat as Wire>::Event;
  type Decoder<'id> = <Chat as Wire>::Decoder<'id>;
  type Reassembler = <Chat as Wire>::Reassembler;

  fn describe(&self) -> Descriptor<'_> {
    self.chat.describe().replay(self)
  }

  fn encode(
    &self,
    request: Request<Self>,
    mode: Mode,
  ) -> Result<Self::Payload, EncodeError> {
    self.chat.encode(request, mode)
  }

  fn decoder<'id>(&self) -> Self::Decoder<'id> {
    self.chat.decoder()
  }

  fn reassembler(&self) -> Self::Reassembler {
    self.chat.reassembler()
  }
}

impl ReplayTarget for BifrostChat {
  fn declares_tools(
    &self,
    request: &CompletionRequest,
  ) -> bool {
    self.mcp_tools || self.chat.declares_tools(request)
  }

  fn api(&self) -> Api {
    self.chat.api()
  }

  fn provider(&self) -> &str {
    self.chat.provider()
  }

  fn model(&self) -> &str {
    ReplayTarget::model(&self.chat)
  }

  fn accepts(
    &self,
    model: &str,
  ) -> Accepts {
    Accepts {
      user_images: self.images,
      ..self.chat.accepts(model)
    }
  }

  fn map_options(
    &self,
    request: &CompletionRequest,
    fields: OptionFields<'_>,
  ) -> OptionMap {
    self.chat.map_options(request, fields)
  }

  fn facts(&self) -> Option<&ModelFacts> {
    ReplayTarget::facts(&self.chat)
  }

  fn encodes(
    &self,
    model: &str,
    media: Media<'_>,
  ) -> bool {
    self.chat.encodes(model, media)
  }

  fn normalize_tool_call_id(
    &self,
    id: &str,
    model: &str,
    source: Option<&Origin>,
  ) -> String {
    self.chat.normalize_tool_call_id(id, model, source)
  }

  fn continues_stored(
    &self,
    request: &CompletionRequest,
  ) -> bool {
    self.chat.continues_stored(request)
  }

  fn identity(
    &self,
    item: &serde_json::Value,
  ) -> serde_json::Map<String, serde_json::Value> {
    self.chat.identity(item)
  }

  fn call_id_slot(&self) -> Option<&'static str> {
    self.chat.call_id_slot()
  }

  fn blob_slots(&self) -> &'static [&'static str] {
    self.chat.blob_slots()
  }

  fn states_finish_reason(&self) -> bool {
    self.chat.states_finish_reason()
  }

  fn catalog_priced(&self) -> bool {
    self.chat.catalog_priced()
  }

  fn binds_context(
    &self,
    model: &str,
  ) -> bool {
    self.chat.binds_context(model)
  }

  fn drops_unbound_items(
    &self,
    request: &CompletionRequest,
  ) -> bool {
    self.chat.drops_unbound_items(request)
  }

  fn takes_documents(&self) -> bool {
    self.chat.takes_documents()
  }

  fn needs_next(
    &self,
    item: &serde_json::Value,
  ) -> bool {
    self.chat.needs_next(item)
  }

  fn hosted_pair(
    &self,
    item: &serde_json::Value,
  ) -> Option<(Pairing, String)> {
    self.chat.hosted_pair(item)
  }

  fn starts_with_user(&self) -> bool {
    self.chat.starts_with_user()
  }

  fn later_system(
    &self,
    model: &str,
  ) -> LaterSystem {
    self.chat.later_system(model)
  }

  fn alternates_roles(&self) -> bool {
    self.chat.alternates_roles()
  }

  fn hosted_needs_tools(&self) -> bool {
    self.chat.hosted_needs_tools()
  }

  fn result_parts(
    &self,
    model: &str,
  ) -> bool {
    self.chat.result_parts(model)
  }

  fn sends_alone(
    &self,
    block: &AssistantContent,
  ) -> bool {
    self.chat.sends_alone(block)
  }
}
