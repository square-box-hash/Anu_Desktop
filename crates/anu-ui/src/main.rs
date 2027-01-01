//! Anu Desktop — Milestone 2
//!
//! Slate UI built on `iced` + `anu-core`:
//! - Collapsible left conversation sidebar backed by SQLite (`anu.db`)
//! - Immediate user message persistence, assistant save on completion/stop/error
//! - Multi-turn history sent with configurable character budget (default 24000)
//! - Per-provider saved-models lists, keychain entries (`anu/<provider>`), and
//!   routing UI (Manual / Rules + explicit ordered fallback chain)
//! - Per-message Markdown view, `SELECT` read-only `text_editor`, `COPY` (`COPIED` 1.5s),
//!   and provider/model/`via fallback` labels.

mod markdown_view;
mod theme;

use anu_core::config::secrets::{KeyPresence, KeychainStore, SecretSource};
use anu_core::config::{AppConfig, ModelRef, load_config, save_config};
use anu_core::extract_copy_text;
use anu_core::providers::{
    ApiFormat, ChatMessage, ChatRequest, Role, Usage, build_provider,
};
use anu_core::router::{
    AvailableProvider, RouteRequestContext, RoutedStreamEvent, RoutingMode, RoutingRule,
    RuleCondition, route, stream_with_fallback,
};
use anu_core::store::history::apply_history_budget;
use anu_core::store::{
    Conversation, MessageStatus, NewMessage, Store, StoredMessage, auto_title,
};
use anu_core::updater::{
    UpdateCheckResult, UpdateInfo, check_for_update, cleanup_old_binary,
    download_and_install_update, resolve_update_repo, spawn_relaunch,
};
use iced::futures;
use iced::keyboard;
use iced::widget::{
    button, column, container, row, scrollable, space, text, text_editor, text_input,
};
use iced::{Alignment, Element, Length, Padding, Task, Theme, clipboard, task};
use markdown_view::{MarkdownAction, SlateMarkdownDoc};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use theme::{
    FONT_BODY, FONT_DISPLAY, FONT_MONO, FONT_MONO_BOLD, INTER_BYTES, JETBRAINS_MONO_BYTES, Slate,
    UNBOUNDED_BYTES, active_tab_button, composer_editor, conv_item_button, ghost_button,
    hairline_panel, hairline_rule, header_bar, primary_button, root_bg, secondary_button,
    selectable_reply_editor, selectable_user_editor, sidebar_bg, slate_input, slate_scrollable,
    slate_theme, user_bubble, warn_panel,
};
use tokio::sync::watch;

const SYSTEM_PROMPT: &str =
    "You are Anu. Reply clearly using clean Markdown with fenced code blocks where helpful.";
const COPIED_BADGE_DURATION: Duration = Duration::from_millis(1500);
const CONFIG_DEBOUNCE: Duration = Duration::from_millis(300);

pub fn main() -> iced::Result {
    cleanup_old_binary();
    iced::application(AnuApp::boot, AnuApp::update, AnuApp::view)
        .title("Anu")
        .theme(AnuApp::theme)
        .font(INTER_BYTES)
        .font(UNBOUNDED_BYTES)
        .font(JETBRAINS_MONO_BYTES)
        .default_font(FONT_BODY)
        .window_size((1280.0, 840.0))
        .centered()
        .run()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfigTab {
    Providers,
    Routing,
    Updates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NewRuleKind {
    PromptLengthAbove,
    PromptContainsCodeFence,
    ConversationMessagesAbove,
    Always,
}

impl NewRuleKind {
    const ALL: [NewRuleKind; 4] = [
        NewRuleKind::PromptLengthAbove,
        NewRuleKind::PromptContainsCodeFence,
        NewRuleKind::ConversationMessagesAbove,
        NewRuleKind::Always,
    ];

    fn label(self) -> &'static str {
        match self {
            NewRuleKind::PromptLengthAbove => "PROMPT > N",
            NewRuleKind::PromptContainsCodeFence => "CODE FENCE",
            NewRuleKind::ConversationMessagesAbove => "MSGS > N",
            NewRuleKind::Always => "ALWAYS",
        }
    }

    fn needs_threshold(self) -> bool {
        matches!(
            self,
            NewRuleKind::PromptLengthAbove | NewRuleKind::ConversationMessagesAbove
        )
    }
}

struct ChatEntry {
    role: Role,
    raw_markdown: String,
    doc: SlateMarkdownDoc,
    selectable_content: text_editor::Content,
    select_mode: bool,
    copied: bool,
    copy_rev: u64,
    provider: Option<String>,
    model_id: Option<String>,
    via_fallback: bool,
    status: MessageStatus,
    latency_ms: Option<u128>,
    usage: Option<Usage>,
}

impl ChatEntry {
    fn from_stored(msg: &StoredMessage) -> Self {
        let doc = SlateMarkdownDoc::parse(&msg.content);
        Self {
            role: msg.role,
            raw_markdown: msg.content.clone(),
            doc,
            selectable_content: text_editor::Content::new(),
            select_mode: false,
            copied: false,
            copy_rev: 0,
            provider: msg.provider.clone(),
            model_id: msg.model_id.clone(),
            via_fallback: msg.via_fallback,
            status: msg.status,
            latency_ms: None,
            usage: None,
        }
    }

    fn new_user(content: String) -> Self {
        let doc = SlateMarkdownDoc::parse(&content);
        Self {
            role: Role::User,
            raw_markdown: content,
            doc,
            selectable_content: text_editor::Content::new(),
            select_mode: false,
            copied: false,
            copy_rev: 0,
            provider: None,
            model_id: None,
            via_fallback: false,
            status: MessageStatus::Complete,
            latency_ms: None,
            usage: None,
        }
    }

    fn new_streaming_assistant(provider: String, model_id: String, via_fallback: bool) -> Self {
        Self {
            role: Role::Assistant,
            raw_markdown: String::new(),
            doc: SlateMarkdownDoc::default(),
            selectable_content: text_editor::Content::new(),
            select_mode: false,
            copied: false,
            copy_rev: 0,
            provider: Some(provider),
            model_id: Some(model_id),
            via_fallback,
            status: MessageStatus::Complete,
            latency_ms: None,
            usage: None,
        }
    }

    fn push_token(&mut self, token: &str) {
        self.raw_markdown.push_str(token);
        self.doc = SlateMarkdownDoc::parse(&self.raw_markdown);
        if self.select_mode {
            self.selectable_content = text_editor::Content::with_text(&self.raw_markdown);
        }
    }

    fn sync_selectable(&mut self) {
        self.selectable_content = text_editor::Content::with_text(&self.raw_markdown);
    }

    fn toggle_select(&mut self) {
        self.select_mode = !self.select_mode;
        if self.select_mode {
            self.sync_selectable();
        }
    }
}

#[derive(Debug, Clone)]
enum Message {
    ToggleSidebar,
    NewChat,
    OpenConversation(String),
    BeginRename(String, String),
    RenameInputChanged(String),
    ConfirmRename,
    CancelRename,
    RequestDelete(String),
    CancelDelete,
    ConfirmDelete(String),

    ToggleConfig,
    SelectConfigTab(ConfigTab),
    SelectEditingProvider(ApiFormat),
    BaseUrlChanged(String),
    ApiKeyChanged(String),
    SaveKey,
    NewModelIdChanged(String),
    NewModelLabelChanged(String),
    AddModel,
    RemoveModel(ApiFormat, String),
    SelectActiveModel(ModelRef),

    SetRoutingMode(RoutingMode),
    HistoryBudgetChanged(String),
    SelectNewRuleKind(NewRuleKind),
    NewRuleThresholdChanged(String),
    SelectNewRuleTarget(ModelRef),
    AddRoutingRule,
    RemoveRoutingRule(usize),
    MoveRoutingRuleUp(usize),
    MoveRoutingRuleDown(usize),
    AddFallbackModel(ModelRef),
    RemoveFallbackModel(usize),
    MoveFallbackUp(usize),
    MoveFallbackDown(usize),

    FlushConfigSave(u64),
    ComposerAction(text_editor::Action),
    SendPrompt,
    StopStream,
    RoutedEvent(RoutedStreamEvent),

    ToggleSelectMode(usize),
    SelectableAction(usize, text_editor::Action),
    CopyMessage(usize),
    ClipboardReadback {
        index: usize,
        rev: u64,
        expected: String,
        actual: Option<String>,
    },
    ClearCopied {
        index: usize,
        rev: u64,
    },
    MarkdownAction(MarkdownAction),

    UpdateRepoChanged(String),
    ToggleCheckUpdatesOnStartup,
    CheckForUpdates,
    UpdateCheckFinished(Result<UpdateCheckResult, String>),
    InstallUpdate,
    UpdateInstallFinished(Result<String, String>),
    RestartForUpdate,
}

struct AnuApp {
    config: AppConfig,
    config_save_rev: u64,

    store: Option<Store>,
    conversations: Vec<Conversation>,
    active_conversation_id: Option<String>,
    renaming_id: Option<String>,
    rename_draft: String,
    confirm_delete_id: Option<String>,

    show_config: bool,
    config_tab: ConfigTab,
    editing_provider: Option<ApiFormat>,
    api_key_input: String,
    key_presences: BTreeMap<ApiFormat, KeyPresence>,

    new_model_id: String,
    new_model_label: String,
    history_budget_input: String,

    new_rule_kind: NewRuleKind,
    new_rule_threshold: String,
    new_rule_target: Option<ModelRef>,

    composer: text_editor::Content,
    messages: Vec<ChatEntry>,
    error_banner: Option<String>,
    status_note: Option<String>,

    streaming: bool,
    stream_started_at: Option<Instant>,
    stream_assistant_idx: Option<usize>,
    stream_conv_id: Option<String>,
    stream_model: Option<ModelRef>,
    stream_via_fallback: bool,
    cancel_tx: Option<watch::Sender<bool>>,
    stream_handle: Option<task::Handle>,

    update_repo_input: String,
    update_checking: bool,
    update_installing: bool,
    update_available: Option<UpdateInfo>,
    update_installed: bool,
    update_status: Option<String>,
    update_error: Option<String>,
}

impl AnuApp {
    fn inspect_all_keys() -> BTreeMap<ApiFormat, KeyPresence> {
        let mut map = BTreeMap::new();
        for format in ApiFormat::ALL {
            let (presence, err) = KeychainStore::inspect_provider_key(format);
            if let Some(e) = err {
                tracing::warn!("Keychain inspection failed for {}: {e}", format.slug());
            }
            if let Some(p) = presence {
                map.insert(format, p);
            }
        }
        map
    }

    fn refresh_provider_key(&mut self, format: ApiFormat) {
        let (presence, err) = KeychainStore::inspect_provider_key(format);
        if let Some(e) = err {
            tracing::warn!("Keychain inspection failed for {}: {e}", format.slug());
        }
        match presence {
            Some(p) => {
                self.key_presences.insert(format, p);
            }
            None => {
                self.key_presences.remove(&format);
            }
        }
    }

    fn boot() -> (Self, Task<Message>) {
        let config = load_config();
        let key_presences = Self::inspect_all_keys();
        let editing_provider = config.active_provider;
        let history_budget_input = config.history_char_limit.to_string();
        let new_rule_target = config
            .active_model_ref()
            .or_else(|| config.all_saved_models().into_iter().next());

        let mut error_banner = None;
        let store = match Store::open_default() {
            Ok(s) => Some(s),
            Err(err) => {
                tracing::warn!("Failed to open SQLite store: {err}");
                error_banner = Some(err.to_string());
                None
            }
        };

        let mut conversations = Vec::new();
        let mut active_conversation_id = None;
        let mut messages = Vec::new();

        if let Some(ref s) = store {
            match s.list_conversations() {
                Ok(list) => conversations = list,
                Err(err) => error_banner = Some(err.to_string()),
            }

            if let Some(ref last_id) = config.last_conversation_id {
                if conversations.iter().any(|c| &c.id == last_id) {
                    match s.load_messages(last_id) {
                        Ok(loaded) => {
                            active_conversation_id = Some(last_id.clone());
                            messages = loaded.iter().map(ChatEntry::from_stored).collect();
                        }
                        Err(err) => error_banner = Some(err.to_string()),
                    }
                }
            }
        }

        let active_has_key = config
            .active_provider
            .is_some_and(|p| key_presences.contains_key(&p));
        let show_config = config.active_model_ref().is_none() || !active_has_key;

        let update_repo_input = config.update_repo.clone().unwrap_or_default();
        let startup_repo = if config.check_updates_on_startup {
            resolve_update_repo(config.update_repo.as_deref())
        } else {
            None
        };
        let update_checking = startup_repo.is_some();

        let state = Self {
            config,
            config_save_rev: 0,
            store,
            conversations,
            active_conversation_id,
            renaming_id: None,
            rename_draft: String::new(),
            confirm_delete_id: None,
            show_config,
            config_tab: ConfigTab::Providers,
            editing_provider,
            api_key_input: String::new(),
            key_presences,
            new_model_id: String::new(),
            new_model_label: String::new(),
            history_budget_input,
            new_rule_kind: NewRuleKind::PromptLengthAbove,
            new_rule_threshold: String::from("1500"),
            new_rule_target,
            composer: text_editor::Content::new(),
            messages,
            error_banner,
            status_note: None,
            streaming: false,
            stream_started_at: None,
            stream_assistant_idx: None,
            stream_conv_id: None,
            stream_model: None,
            stream_via_fallback: false,
            cancel_tx: None,
            stream_handle: None,
            update_repo_input,
            update_checking,
            update_installing: false,
            update_available: None,
            update_installed: false,
            update_status: None,
            update_error: None,
        };
        let boot_task = match startup_repo {
            Some(repo) => Task::perform(
                async move {
                    check_for_update(env!("CARGO_PKG_VERSION"), Some(&repo))
                        .await
                        .map_err(|err| err.to_string())
                },
                Message::UpdateCheckFinished,
            ),
            None => Task::none(),
        };
        (state, boot_task)
    }

    fn persist_config_now(&self) {
        if let Err(err) = save_config(&self.config) {
            tracing::warn!("Failed to persist config.json: {err}");
        }
    }

    fn schedule_config_save(&mut self) -> Task<Message> {
        self.config_save_rev += 1;
        let rev = self.config_save_rev;
        Task::perform(
            async move {
                tokio::time::sleep(CONFIG_DEBOUNCE).await;
                rev
            },
            Message::FlushConfigSave,
        )
    }

    fn refresh_conversations(&mut self) {
        if let Some(ref store) = self.store {
            match store.list_conversations() {
                Ok(list) => self.conversations = list,
                Err(err) => self.error_banner = Some(err.to_string()),
            }
        }
    }

    fn active_provider_has_key(&self) -> bool {
        let Some(provider) = self.config.active_provider else {
            return false;
        };
        if self.editing_provider == Some(provider) && !self.api_key_input.trim().is_empty() {
            return true;
        }
        self.key_presences.contains_key(&provider)
    }

    fn can_send_now(&self) -> bool {
        if self.streaming {
            return false;
        }
        match self.config.routing.mode {
            RoutingMode::Manual => {
                self.config.active_model_ref().is_some() && self.active_provider_has_key()
            }
            RoutingMode::Rules => {
                // Allow sending if selected model is keyed OR at least one rule targets a keyed model.
                let selected_ok =
                    self.config.active_model_ref().is_some() && self.active_provider_has_key();
                let any_rule_ok = self
                    .config
                    .routing
                    .rules
                    .iter()
                    .any(|r| self.key_presences.contains_key(&r.target.provider));
                selected_ok || any_rule_ok
            }
        }
    }

    fn missing_key_notice(&self) -> Option<String> {
        match self.config.active_model_ref() {
            Some(mref) => {
                if !self.active_provider_has_key()
                    && self.config.routing.mode == RoutingMode::Manual
                {
                    Some(format!("No key for {}", mref.provider.slug()))
                } else {
                    None
                }
            }
            None => {
                if self.config.routing.mode == RoutingMode::Rules
                    && !self.config.routing.rules.is_empty()
                {
                    None
                } else {
                    Some(String::from("Add and select a model in BYOK CONFIG"))
                }
            }
        }
    }

    fn available_providers(&self) -> Vec<AvailableProvider> {
        ApiFormat::ALL
            .into_iter()
            .map(|format| AvailableProvider {
                format,
                has_key: self.key_presences.contains_key(&format)
                    || (self.editing_provider == Some(format)
                        && !self.api_key_input.trim().is_empty()),
            })
            .collect()
    }

    fn theme(&self) -> Theme {
        slate_theme()
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleSidebar => {
                self.config.sidebar_collapsed = !self.config.sidebar_collapsed;
                self.persist_config_now();
                Task::none()
            }
            Message::NewChat => {
                if self.streaming {
                    self.cancel_active_stream();
                }
                self.active_conversation_id = None;
                self.messages.clear();
                self.renaming_id = None;
                self.confirm_delete_id = None;
                self.error_banner = None;
                self.status_note = None;
                self.config.last_conversation_id = None;
                self.persist_config_now();
                Task::none()
            }
            Message::OpenConversation(id) => {
                if self.streaming {
                    self.cancel_active_stream();
                }
                self.renaming_id = None;
                self.confirm_delete_id = None;
                self.error_banner = None;
                self.status_note = None;
                if let Some(ref store) = self.store {
                    match store.load_messages(&id) {
                        Ok(loaded) => {
                            self.active_conversation_id = Some(id.clone());
                            self.messages = loaded.iter().map(ChatEntry::from_stored).collect();
                            self.config.last_conversation_id = Some(id);
                            self.persist_config_now();
                        }
                        Err(err) => self.error_banner = Some(err.to_string()),
                    }
                }
                Task::none()
            }
            Message::BeginRename(id, current_title) => {
                self.confirm_delete_id = None;
                self.renaming_id = Some(id);
                self.rename_draft = current_title;
                Task::none()
            }
            Message::RenameInputChanged(val) => {
                self.rename_draft = val;
                Task::none()
            }
            Message::ConfirmRename => {
                if let (Some(id), Some(store)) = (self.renaming_id.take(), self.store.as_ref()) {
                    if let Err(err) = store.rename_conversation(&id, &self.rename_draft) {
                        self.error_banner = Some(err.to_string());
                    }
                }
                self.rename_draft.clear();
                self.refresh_conversations();
                Task::none()
            }
            Message::CancelRename => {
                self.renaming_id = None;
                self.rename_draft.clear();
                Task::none()
            }
            Message::RequestDelete(id) => {
                self.renaming_id = None;
                self.confirm_delete_id = Some(id);
                Task::none()
            }
            Message::CancelDelete => {
                self.confirm_delete_id = None;
                Task::none()
            }
            Message::ConfirmDelete(id) => {
                self.confirm_delete_id = None;
                if let Some(ref store) = self.store {
                    if let Err(err) = store.delete_conversation(&id) {
                        self.error_banner = Some(err.to_string());
                        return Task::none();
                    }
                }
                if self.active_conversation_id.as_deref() == Some(id.as_str()) {
                    self.active_conversation_id = None;
                    self.messages.clear();
                    self.config.last_conversation_id = None;
                    self.persist_config_now();
                }
                self.refresh_conversations();
                Task::none()
            }

            Message::ToggleConfig => {
                self.show_config = !self.show_config;
                Task::none()
            }
            Message::SelectConfigTab(tab) => {
                self.config_tab = tab;
                Task::none()
            }
            Message::SelectEditingProvider(format) => {
                self.editing_provider = Some(format);
                self.api_key_input.clear();
                self.refresh_provider_key(format);
                self.error_banner = None;
                self.status_note = None;
                Task::none()
            }
            Message::BaseUrlChanged(val) => {
                if let Some(fmt) = self.editing_provider {
                    self.config.provider_config_mut(fmt).base_url = val;
                    return self.schedule_config_save();
                }
                Task::none()
            }
            Message::ApiKeyChanged(val) => {
                self.api_key_input = val;
                Task::none()
            }
            Message::SaveKey => {
                let Some(format) = self.editing_provider else {
                    self.error_banner = Some(String::from("Select a provider format first."));
                    return Task::none();
                };
                let key_trimmed = self.api_key_input.trim();
                if key_trimmed.is_empty() {
                    self.error_banner =
                        Some(format!("Paste an API key for {} first.", format.slug()));
                    return Task::none();
                }

                match KeychainStore::set_provider_key(format, key_trimmed) {
                    Ok(()) => {
                        self.api_key_input.clear();
                        self.refresh_provider_key(format);
                        self.status_note = Some(format!(
                            "API key saved to OS keychain ({}).",
                            KeychainStore::entry_name(format)
                        ));
                        self.error_banner = None;
                    }
                    Err(err) => {
                        tracing::warn!("Failed to store key for {}: {err}", format.slug());
                        self.error_banner = Some(format!(
                            "OS keychain unavailable ({err}); key was not saved."
                        ));
                    }
                }
                self.persist_config_now();
                Task::none()
            }
            Message::NewModelIdChanged(val) => {
                self.new_model_id = val;
                Task::none()
            }
            Message::NewModelLabelChanged(val) => {
                self.new_model_label = val;
                Task::none()
            }
            Message::AddModel => {
                let Some(format) = self.editing_provider else {
                    self.error_banner = Some(String::from("Select a provider format first."));
                    return Task::none();
                };
                if self
                    .config
                    .add_model(format, self.new_model_id.clone(), self.new_model_label.clone())
                {
                    let added_id = self.new_model_id.trim().to_owned();
                    self.new_model_id.clear();
                    self.new_model_label.clear();
                    if self.new_rule_target.is_none() {
                        self.new_rule_target = Some(ModelRef {
                            provider: format,
                            model_id: added_id,
                        });
                    }
                    self.error_banner = None;
                    self.persist_config_now();
                }
                Task::none()
            }
            Message::RemoveModel(format, model_id) => {
                self.config.remove_model(format, &model_id);
                self.config
                    .routing
                    .fallback_chain
                    .retain(|m| !(m.provider == format && m.model_id == model_id));
                self.config
                    .routing
                    .rules
                    .retain(|r| !(r.target.provider == format && r.target.model_id == model_id));
                if self.new_rule_target.as_ref().is_some_and(|t| {
                    t.provider == format && t.model_id == model_id
                }) {
                    self.new_rule_target = self.config.all_saved_models().into_iter().next();
                }
                self.persist_config_now();
                Task::none()
            }
            Message::SelectActiveModel(model_ref) => {
                self.config.active_provider = Some(model_ref.provider);
                self.config.active_model_id = Some(model_ref.model_id);
                self.editing_provider = Some(model_ref.provider);
                self.refresh_provider_key(model_ref.provider);
                self.error_banner = None;
                self.persist_config_now();
                Task::none()
            }

            Message::SetRoutingMode(mode) => {
                self.config.routing.mode = mode;
                self.persist_config_now();
                Task::none()
            }
            Message::HistoryBudgetChanged(val) => {
                self.history_budget_input = val.clone();
                if let Ok(parsed) = val.trim().parse::<usize>() {
                    if parsed >= 256 {
                        self.config.history_char_limit = parsed;
                        return self.schedule_config_save();
                    }
                }
                Task::none()
            }
            Message::SelectNewRuleKind(kind) => {
                self.new_rule_kind = kind;
                Task::none()
            }
            Message::NewRuleThresholdChanged(val) => {
                self.new_rule_threshold = val;
                Task::none()
            }
            Message::SelectNewRuleTarget(target) => {
                self.new_rule_target = Some(target);
                Task::none()
            }
            Message::AddRoutingRule => {
                let Some(target) = self
                    .new_rule_target
                    .clone()
                    .or_else(|| self.config.active_model_ref())
                else {
                    self.error_banner = Some(String::from("Save a model before adding a rule."));
                    return Task::none();
                };
                let threshold = self.new_rule_threshold.trim().parse::<usize>().unwrap_or(1000);
                let condition = match self.new_rule_kind {
                    NewRuleKind::PromptLengthAbove => {
                        RuleCondition::PromptLengthAbove { chars: threshold }
                    }
                    NewRuleKind::PromptContainsCodeFence => RuleCondition::PromptContainsCodeFence,
                    NewRuleKind::ConversationMessagesAbove => {
                        RuleCondition::ConversationMessagesAbove { count: threshold }
                    }
                    NewRuleKind::Always => RuleCondition::Always,
                };
                self.config
                    .routing
                    .rules
                    .push(RoutingRule { condition, target });
                self.error_banner = None;
                self.persist_config_now();
                Task::none()
            }
            Message::RemoveRoutingRule(idx) => {
                if idx < self.config.routing.rules.len() {
                    self.config.routing.rules.remove(idx);
                    self.persist_config_now();
                }
                Task::none()
            }
            Message::MoveRoutingRuleUp(idx) => {
                if idx > 0 && idx < self.config.routing.rules.len() {
                    self.config.routing.rules.swap(idx - 1, idx);
                    self.persist_config_now();
                }
                Task::none()
            }
            Message::MoveRoutingRuleDown(idx) => {
                if idx + 1 < self.config.routing.rules.len() {
                    self.config.routing.rules.swap(idx, idx + 1);
                    self.persist_config_now();
                }
                Task::none()
            }
            Message::AddFallbackModel(model_ref) => {
                if !self.config.routing.fallback_chain.contains(&model_ref) {
                    self.config.routing.fallback_chain.push(model_ref);
                    self.persist_config_now();
                }
                Task::none()
            }
            Message::RemoveFallbackModel(idx) => {
                if idx < self.config.routing.fallback_chain.len() {
                    self.config.routing.fallback_chain.remove(idx);
                    self.persist_config_now();
                }
                Task::none()
            }
            Message::MoveFallbackUp(idx) => {
                if idx > 0 && idx < self.config.routing.fallback_chain.len() {
                    self.config.routing.fallback_chain.swap(idx - 1, idx);
                    self.persist_config_now();
                }
                Task::none()
            }
            Message::MoveFallbackDown(idx) => {
                if idx + 1 < self.config.routing.fallback_chain.len() {
                    self.config.routing.fallback_chain.swap(idx, idx + 1);
                    self.persist_config_now();
                }
                Task::none()
            }

            Message::FlushConfigSave(rev) => {
                if rev == self.config_save_rev {
                    self.persist_config_now();
                }
                Task::none()
            }
            Message::ComposerAction(action) => {
                self.composer.perform(action);
                Task::none()
            }
            Message::SendPrompt => {
                if self.streaming {
                    return Task::none();
                }
                let prompt = self.composer.text().trim().to_owned();
                if prompt.is_empty() {
                    return Task::none();
                }

                let selected = self.config.active_model_ref();
                let available = self.available_providers();
                let decision = route(
                    &RouteRequestContext {
                        prompt: &prompt,
                        message_count: self.messages.len() + 1,
                        selected_model: selected.as_ref(),
                    },
                    &self.config.routing,
                    &available,
                );

                let Some(decision) = decision else {
                    self.error_banner =
                        Some(String::from("Add and select a model before sending."));
                    self.show_config = true;
                    return Task::none();
                };

                // Enforce strict per-provider key check on the primary selected model.
                let primary_has_key = self
                    .key_presences
                    .contains_key(&decision.primary.provider)
                    || (self.editing_provider == Some(decision.primary.provider)
                        && !self.api_key_input.trim().is_empty());
                if !primary_has_key {
                    self.error_banner =
                        Some(format!("No key for {}", decision.primary.provider.slug()));
                    self.show_config = true;
                    return Task::none();
                }

                // Resolve keys transiently for primary and explicitly chained fallback providers only.
                let mut transient_keys: BTreeMap<ApiFormat, String> = BTreeMap::new();
                let mut transient_urls: BTreeMap<ApiFormat, String> = BTreeMap::new();
                for model_ref in std::iter::once(&decision.primary).chain(decision.fallbacks.iter())
                {
                    let fmt = model_ref.provider;
                    if transient_keys.contains_key(&fmt) {
                        continue;
                    }
                    let key_opt = if self.editing_provider == Some(fmt)
                        && !self.api_key_input.trim().is_empty()
                    {
                        Some(self.api_key_input.trim().to_owned())
                    } else {
                        let (resolved, err) = KeychainStore::resolve_provider_key(fmt);
                        if let Some(e) = err {
                            tracing::warn!("Keychain lookup failed for {}: {e}", fmt.slug());
                        }
                        resolved.map(|s| s.value)
                    };
                    if let Some(k) = key_opt {
                        transient_keys.insert(fmt, k);
                    }
                    transient_urls.insert(fmt, self.config.provider_config(fmt).base_url);
                }

                if transient_urls
                    .get(&decision.primary.provider)
                    .is_some_and(|u| u.trim().is_empty())
                    && decision.primary.provider == ApiFormat::OpenAiCompatible
                {
                    self.error_banner = Some(String::from(
                        "Configure a Base URL for OpenAI-compatible in BYOK CONFIG before sending.",
                    ));
                    self.show_config = true;
                    return Task::none();
                }

                // Ensure conversation exists in SQLite and persist user message immediately.
                let conv_id = if let Some(ref existing) = self.active_conversation_id {
                    if self.messages.is_empty() {
                        if let Some(ref store) = self.store {
                            let title = auto_title(&prompt);
                            if let Err(err) = store.rename_conversation(existing, &title) {
                                self.error_banner = Some(err.to_string());
                            }
                        }
                    }
                    Some(existing.clone())
                } else if let Some(ref store) = self.store {
                    let title = auto_title(&prompt);
                    match store.create_conversation(&title) {
                        Ok(conv) => {
                            self.active_conversation_id = Some(conv.id.clone());
                            self.config.last_conversation_id = Some(conv.id.clone());
                            self.persist_config_now();
                            Some(conv.id)
                        }
                        Err(err) => {
                            self.error_banner = Some(err.to_string());
                            None
                        }
                    }
                } else {
                    None
                };

                if let (Some(cid), Some(store)) = (conv_id.as_deref(), self.store.as_ref()) {
                    if let Err(err) = store.append_message(&NewMessage {
                        conversation_id: cid.to_owned(),
                        role: Role::User,
                        content: prompt.clone(),
                        provider: None,
                        model_id: None,
                        via_fallback: false,
                        status: MessageStatus::Complete,
                    }) {
                        self.error_banner = Some(err.to_string());
                    }
                }
                self.refresh_conversations();

                // Build multi-turn history under character budget.
                let raw_history: Vec<ChatMessage> = self
                    .messages
                    .iter()
                    .filter(|m| !m.raw_markdown.trim().is_empty())
                    .map(|m| ChatMessage {
                        role: m.role,
                        content: m.raw_markdown.clone(),
                    })
                    .chain(std::iter::once(ChatMessage {
                        role: Role::User,
                        content: prompt.clone(),
                    }))
                    .collect();

                let (sys_prompt, budgeted_messages) = apply_history_budget(
                    Some(SYSTEM_PROMPT),
                    &raw_history,
                    self.config.history_char_limit,
                );

                self.error_banner = None;
                self.status_note = None;
                self.composer = text_editor::Content::new();
                self.messages.push(ChatEntry::new_user(prompt));

                let assistant_idx = self.messages.len();
                let primary_ref = decision.primary.clone();
                self.messages.push(ChatEntry::new_streaming_assistant(
                    primary_ref.provider.slug().to_owned(),
                    primary_ref.model_id.clone(),
                    false,
                ));

                self.streaming = true;
                self.stream_started_at = Some(Instant::now());
                self.stream_assistant_idx = Some(assistant_idx);
                self.stream_conv_id = conv_id;
                self.stream_model = Some(primary_ref);
                self.stream_via_fallback = false;

                let req = ChatRequest {
                    model_id: decision.primary.model_id.clone(),
                    messages: budgeted_messages,
                    system_prompt: sys_prompt,
                    temperature: None,
                    max_output_tokens: Some(4096),
                };

                let (cancel_tx, cancel_rx) = watch::channel(false);
                self.cancel_tx = Some(cancel_tx);

                let rx = stream_with_fallback(decision, req, cancel_rx, move |mref| {
                    let key = transient_keys.get(&mref.provider)?.clone();
                    let base_url = transient_urls
                        .get(&mref.provider)
                        .cloned()
                        .unwrap_or_default();
                    Some(build_provider(
                        mref.provider.slug().to_owned(),
                        mref.provider,
                        base_url,
                        key,
                        mref.model_id.clone(),
                    ))
                });

                let (stream_task, handle) =
                    Task::run(tokio_stream_from_mpsc(rx), Message::RoutedEvent).abortable();
                self.stream_handle = Some(handle);
                stream_task
            }
            Message::StopStream => {
                self.cancel_active_stream();
                Task::none()
            }
            Message::RoutedEvent(event) => match event {
                RoutedStreamEvent::AttemptStarted {
                    model,
                    via_fallback,
                } => {
                    self.stream_model = Some(model.clone());
                    self.stream_via_fallback = via_fallback;
                    if let Some(idx) = self.stream_assistant_idx {
                        if let Some(entry) = self.messages.get_mut(idx) {
                            entry.provider = Some(model.provider.slug().to_owned());
                            entry.model_id = Some(model.model_id);
                            entry.via_fallback = via_fallback;
                        }
                    }
                    Task::none()
                }
                RoutedStreamEvent::Token(tok) => {
                    if let Some(idx) = self.stream_assistant_idx {
                        if let Some(entry) = self.messages.get_mut(idx) {
                            entry.push_token(&tok);
                        }
                    }
                    Task::none()
                }
                RoutedStreamEvent::Done {
                    model,
                    via_fallback,
                    usage,
                } => {
                    self.finish_stream(
                        Some(model),
                        via_fallback,
                        usage,
                        MessageStatus::Complete,
                        None,
                    );
                    Task::none()
                }
                RoutedStreamEvent::Error {
                    model,
                    via_fallback,
                    error,
                } => {
                    let status = if matches!(error, anu_core::providers::ProviderError::Cancelled) {
                        MessageStatus::Cancelled
                    } else {
                        MessageStatus::Error
                    };
                    let err_msg = if status == MessageStatus::Error {
                        Some(error.to_string())
                    } else {
                        None
                    };
                    self.finish_stream(Some(model), via_fallback, None, status, err_msg);
                    Task::none()
                }
            },

            Message::ToggleSelectMode(index) => {
                if let Some(entry) = self.messages.get_mut(index) {
                    entry.toggle_select();
                }
                Task::none()
            }
            Message::SelectableAction(index, action) => {
                if !action.is_edit() {
                    if let Some(entry) = self.messages.get_mut(index) {
                        entry.selectable_content.perform(action);
                    }
                }
                Task::none()
            }
            Message::CopyMessage(index) => {
                let Some(entry) = self.messages.get_mut(index) else {
                    return Task::none();
                };
                let payload = extract_copy_text(&entry.raw_markdown);
                entry.copy_rev += 1;
                let rev = entry.copy_rev;
                let expected = payload.clone();

                clipboard::write::<Message>(payload).chain(clipboard::read().map(move |actual| {
                    Message::ClipboardReadback {
                        index,
                        rev,
                        expected: expected.clone(),
                        actual,
                    }
                }))
            }
            Message::ClipboardReadback {
                index,
                rev,
                expected,
                actual,
            } => {
                if actual.as_deref() == Some(expected.as_str()) {
                    if let Some(entry) = self.messages.get_mut(index) {
                        if entry.copy_rev == rev {
                            entry.copied = true;
                        }
                    }
                    self.error_banner = None;
                    return Task::perform(
                        async move {
                            tokio::time::sleep(COPIED_BADGE_DURATION).await;
                        },
                        move |()| Message::ClearCopied { index, rev },
                    );
                }

                tracing::warn!(
                    "Clipboard copy verification failed for message {index}; expected {} bytes, readback present={}",
                    expected.len(),
                    actual.is_some()
                );
                self.error_banner =
                    Some(String::from("Failed to copy message to system clipboard."));
                Task::none()
            }
            Message::ClearCopied { index, rev } => {
                if let Some(entry) = self.messages.get_mut(index) {
                    if entry.copy_rev == rev {
                        entry.copied = false;
                    }
                }
                Task::none()
            }
            Message::MarkdownAction(action) => match action {
                MarkdownAction::LinkClicked(url) => {
                    self.status_note = Some(format!("Link clicked: {url}"));
                    Task::none()
                }
                MarkdownAction::CopyCode(code) => clipboard::write(code),
            },

            Message::UpdateRepoChanged(val) => {
                self.update_repo_input = val.clone();
                let trimmed = val.trim();
                self.config.update_repo = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_owned())
                };
                self.update_error = None;
                self.schedule_config_save()
            }
            Message::ToggleCheckUpdatesOnStartup => {
                self.config.check_updates_on_startup = !self.config.check_updates_on_startup;
                self.schedule_config_save()
            }
            Message::CheckForUpdates => {
                if self.update_checking || self.update_installing {
                    return Task::none();
                }
                let repo = resolve_update_repo(self.config.update_repo.as_deref());
                self.update_checking = true;
                self.update_error = None;
                self.update_status = Some(String::from("Checking GitHub Releases..."));
                Task::perform(
                    async move {
                        check_for_update(env!("CARGO_PKG_VERSION"), repo.as_deref())
                            .await
                            .map_err(|err| err.to_string())
                    },
                    Message::UpdateCheckFinished,
                )
            }
            Message::UpdateCheckFinished(res) => {
                self.update_checking = false;
                match res {
                    Ok(UpdateCheckResult::UpToDate { current }) => {
                        self.update_available = None;
                        self.update_error = None;
                        self.update_status = Some(format!("Up to date (v{current})"));
                    }
                    Ok(UpdateCheckResult::UpdateAvailable(info)) => {
                        self.update_error = None;
                        self.update_installed = false;
                        self.update_status = Some(format!("Update available: {}", info.tag_name));
                        self.update_available = Some(info);
                    }
                    Err(err) => {
                        self.update_status = None;
                        self.update_error = Some(err);
                    }
                }
                Task::none()
            }
            Message::InstallUpdate => {
                if self.update_installing || self.update_checking {
                    return Task::none();
                }
                let Some(info) = self.update_available.clone() else {
                    return Task::none();
                };
                self.update_installing = true;
                self.update_error = None;
                self.update_status = Some(format!(
                    "Downloading {} & verifying SHA-256...",
                    info.asset_name
                ));
                let tag = info.tag_name.clone();
                Task::perform(
                    async move {
                        download_and_install_update(&info)
                            .await
                            .map(|path| format!("Installed {tag} to {}. Restart to finish.", path.display()))
                            .map_err(|err| err.to_string())
                    },
                    Message::UpdateInstallFinished,
                )
            }
            Message::UpdateInstallFinished(res) => {
                self.update_installing = false;
                match res {
                    Ok(msg) => {
                        self.update_installed = true;
                        self.update_error = None;
                        self.update_status = Some(msg);
                    }
                    Err(err) => {
                        self.update_status = None;
                        self.update_error = Some(err);
                    }
                }
                Task::none()
            }
            Message::RestartForUpdate => match spawn_relaunch() {
                Ok(()) => iced::exit(),
                Err(err) => {
                    self.update_error = Some(err.to_string());
                    Task::none()
                }
            },
        }
    }

    fn cancel_active_stream(&mut self) {
        if let Some(tx) = self.cancel_tx.take() {
            let _ = tx.send(true);
        }
        if let Some(handle) = self.stream_handle.take() {
            handle.abort();
        }
        let model = self.stream_model.clone();
        let via_fb = self.stream_via_fallback;
        self.finish_stream(model, via_fb, None, MessageStatus::Cancelled, None);
    }

    fn finish_stream(
        &mut self,
        model: Option<ModelRef>,
        via_fallback: bool,
        usage: Option<Usage>,
        status: MessageStatus,
        error_msg: Option<String>,
    ) {
        self.streaming = false;
        self.cancel_tx = None;
        self.stream_handle = None;
        let elapsed = self
            .stream_started_at
            .take()
            .map(|t| t.elapsed().as_millis())
            .unwrap_or(0);
        let idx = self.stream_assistant_idx.take();
        let conv_id = self.stream_conv_id.take();
        self.stream_model = None;
        self.stream_via_fallback = false;

        if let Some(err) = error_msg {
            self.error_banner = Some(err);
        }

        let mut persisted_content = String::new();
        let mut persisted_provider = None;
        let mut persisted_model_id = None;

        if let Some(i) = idx {
            if let Some(entry) = self.messages.get_mut(i) {
                if let Some(ref m) = model {
                    entry.provider = Some(m.provider.slug().to_owned());
                    entry.model_id = Some(m.model_id.clone());
                }
                entry.via_fallback = via_fallback;
                entry.status = status;
                entry.latency_ms = Some(elapsed);
                entry.usage = usage;
                entry.sync_selectable();

                persisted_content = entry.raw_markdown.clone();
                persisted_provider = entry.provider.clone();
                persisted_model_id = entry.model_id.clone();
            }
        }

        if let (Some(cid), Some(store)) = (conv_id.as_deref(), self.store.as_ref()) {
            let res = store.append_message(&NewMessage {
                conversation_id: cid.to_owned(),
                role: Role::Assistant,
                content: persisted_content,
                provider: persisted_provider,
                model_id: persisted_model_id,
                via_fallback,
                status,
            });
            if let Err(err) = res {
                self.error_banner = Some(err.to_string());
            }
            self.refresh_conversations();
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let mode_badge = match self.config.routing.mode {
            RoutingMode::Manual => "MANUAL",
            RoutingMode::Rules => "RULES",
        };
        let header_meta = match self.config.active_model_ref() {
            Some(mref) => format!(
                "{} · {} · {}",
                mode_badge,
                mref.provider.slug().to_uppercase(),
                mref.model_id.to_uppercase()
            ),
            None => format!("{mode_badge} · NO MODEL"),
        };

        let header = container(
            row![
                button(
                    text(if self.config.sidebar_collapsed {
                        "CHATS"
                    } else {
                        "HIDE CHATS"
                    })
                    .font(FONT_MONO_BOLD)
                    .size(10)
                )
                .padding([6, 10])
                .style(secondary_button)
                .on_press(Message::ToggleSidebar),
                text("ANU").font(FONT_MONO_BOLD).size(11).color(Slate::INK),
                space::horizontal(),
                text(header_meta)
                    .font(FONT_MONO)
                    .size(11)
                    .color(Slate::MUTED),
                if let Some(ref info) = self.update_available {
                    Element::from(
                        button(
                            text(if self.update_installed {
                                String::from("RESTART UPDATE")
                            } else {
                                format!("UPDATE {}", info.tag_name.to_uppercase())
                            })
                            .font(FONT_MONO_BOLD)
                            .size(10)
                            .color(Slate::ACCENT),
                        )
                        .padding([6, 10])
                        .style(secondary_button)
                        .on_press(if self.update_installed {
                            Message::RestartForUpdate
                        } else {
                            Message::SelectConfigTab(ConfigTab::Updates)
                        }),
                    )
                } else {
                    Element::from(space::horizontal().width(0))
                },
                button(
                    text(if self.show_config {
                        "HIDE CONFIG"
                    } else {
                        "BYOK CONFIG"
                    })
                    .font(FONT_MONO_BOLD)
                    .size(10)
                )
                .padding([6, 12])
                .style(if self.show_config {
                    active_tab_button
                } else {
                    secondary_button
                })
                .on_press(Message::ToggleConfig),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([12, 20])
        .width(Length::Fill)
        .style(header_bar);

        let mut main_col = column![
            header,
            container(space::horizontal())
                .height(1)
                .width(Length::Fill)
                .style(hairline_rule)
        ];

        if self.show_config {
            main_col = main_col.push(self.view_config_panel());
            main_col = main_col.push(
                container(space::horizontal())
                    .height(1)
                    .width(Length::Fill)
                    .style(hairline_rule),
            );
        }

        main_col = main_col.push(self.view_thread_area());

        if let Some(ref err) = self.error_banner {
            main_col = main_col.push(
                container(
                    container(
                        text(err)
                            .font(FONT_MONO)
                            .size(11)
                            .color(Slate::WARN_INK),
                    )
                    .padding([10, 14])
                    .max_width(720)
                    .width(Length::Fill)
                    .style(warn_panel),
                )
                .width(Length::Fill)
                .center_x(Length::Fill)
                .padding([0, 24]),
            );
        } else if let Some(ref note) = self.status_note {
            main_col = main_col.push(
                container(
                    text(note)
                        .font(FONT_MONO)
                        .size(10)
                        .color(Slate::ACCENT),
                )
                .width(Length::Fill)
                .center_x(Length::Fill)
                .padding([4, 24]),
            );
        }

        main_col = main_col.push(self.view_composer());

        let body: Element<'_, Message> = if self.config.sidebar_collapsed {
            main_col.width(Length::Fill).height(Length::Fill).into()
        } else {
            row![
                self.view_sidebar(),
                container(space::vertical())
                    .width(1)
                    .height(Length::Fill)
                    .style(hairline_rule),
                main_col.width(Length::Fill).height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        };

        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(root_bg)
            .into()
    }

    fn view_sidebar(&self) -> Element<'_, Message> {
        let top = row![
            text("CONVERSATIONS")
                .font(FONT_MONO_BOLD)
                .size(10)
                .color(Slate::MUTED),
            space::horizontal(),
            button(text("NEW").font(FONT_MONO_BOLD).size(10))
                .padding([4, 8])
                .style(secondary_button)
                .on_press(Message::NewChat),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill);

        let mut list_col = column![].spacing(6).width(Length::Fill);
        if self.conversations.is_empty() {
            list_col = list_col.push(
                text("No chats yet")
                    .font(FONT_MONO)
                    .size(11)
                    .color(Slate::FAINT),
            );
        } else {
            for conv in &self.conversations {
                let is_active = self.active_conversation_id.as_deref() == Some(conv.id.as_str());
                if self.renaming_id.as_deref() == Some(conv.id.as_str()) {
                    let rename_row = column![
                        text_input("Title", &self.rename_draft)
                            .font(FONT_BODY)
                            .size(12)
                            .padding([6, 8])
                            .style(slate_input)
                            .on_input(Message::RenameInputChanged)
                            .on_submit(Message::ConfirmRename),
                        row![
                            button(text("SAVE").font(FONT_MONO).size(9))
                                .padding([3, 7])
                                .style(secondary_button)
                                .on_press(Message::ConfirmRename),
                            button(text("CANCEL").font(FONT_MONO).size(9))
                                .padding([3, 7])
                                .style(ghost_button)
                                .on_press(Message::CancelRename),
                        ]
                        .spacing(6),
                    ]
                    .spacing(4);
                    list_col = list_col.push(
                        container(rename_row)
                            .padding(6)
                            .width(Length::Fill)
                            .style(hairline_panel),
                    );
                } else if self.confirm_delete_id.as_deref() == Some(conv.id.as_str()) {
                    let cid = conv.id.clone();
                    let confirm_row = column![
                        text(format!("Delete \"{}\"?", conv.title))
                            .font(FONT_BODY)
                            .size(12)
                            .color(Slate::WARN_INK),
                        row![
                            button(text("YES, DELETE").font(FONT_MONO).size(9))
                                .padding([3, 7])
                                .style(secondary_button)
                                .on_press(Message::ConfirmDelete(cid)),
                            button(text("NO").font(FONT_MONO).size(9))
                                .padding([3, 7])
                                .style(ghost_button)
                                .on_press(Message::CancelDelete),
                        ]
                        .spacing(6),
                    ]
                    .spacing(4);
                    list_col = list_col.push(
                        container(confirm_row)
                            .padding(6)
                            .width(Length::Fill)
                            .style(warn_panel),
                    );
                } else {
                    let open_id = conv.id.clone();
                    let ren_id = conv.id.clone();
                    let ren_title = conv.title.clone();
                    let del_id = conv.id.clone();
                    let item = row![
                        button(
                            text(&conv.title)
                                .font(FONT_BODY)
                                .size(13)
                                .wrapping(iced::widget::text::Wrapping::None)
                        )
                        .padding([7, 8])
                        .width(Length::Fill)
                        .style(conv_item_button(is_active))
                        .on_press(Message::OpenConversation(open_id)),
                        button(text("REN").font(FONT_MONO).size(9))
                            .padding([4, 5])
                            .style(ghost_button)
                            .on_press(Message::BeginRename(ren_id, ren_title)),
                        button(text("DEL").font(FONT_MONO).size(9))
                            .padding([4, 5])
                            .style(ghost_button)
                            .on_press(Message::RequestDelete(del_id)),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center);
                    list_col = list_col.push(item);
                }
            }
        }

        container(
            column![
                top,
                container(space::horizontal())
                    .height(1)
                    .width(Length::Fill)
                    .style(hairline_rule),
                scrollable(list_col)
                    .height(Length::Fill)
                    .style(slate_scrollable),
            ]
            .spacing(10)
            .padding(12),
        )
        .width(260)
        .height(Length::Fill)
        .style(sidebar_bg)
        .into()
    }

    fn view_thread_area(&self) -> Element<'_, Message> {
        let content: Element<'_, Message> = if self.messages.is_empty() {
            container(
                column![
                    text("Anu Desktop")
                        .font(FONT_DISPLAY)
                        .size(22)
                        .color(Slate::INK),
                    text("Add a provider key and saved model in BYOK CONFIG, then send a message. Conversations save locally in SQLite and resume automatically.")
                        .font(FONT_BODY)
                        .size(15)
                        .line_height(1.7)
                        .color(Slate::MUTED),
                ]
                .spacing(10)
                .max_width(560),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .padding(32)
            .into()
        } else {
            let mut items = column![].spacing(22).width(Length::Fill);
            for (idx, msg) in self.messages.iter().enumerate() {
                if matches!(msg.role, Role::User) {
                    let body: Element<'_, Message> = if msg.select_mode {
                        read_only_editor(
                            &msg.selectable_content,
                            selectable_user_editor,
                            move |a| Message::SelectableAction(idx, a),
                        )
                    } else {
                        msg.doc.view_compact().map(Message::MarkdownAction)
                    };

                    let controls = row![
                        space::horizontal(),
                        button(
                            text(if msg.select_mode { "DONE" } else { "SELECT" })
                                .font(FONT_MONO)
                                .size(10)
                        )
                        .padding([3, 8])
                        .style(ghost_button)
                        .on_press(Message::ToggleSelectMode(idx)),
                        button(
                            text(if msg.copied { "COPIED" } else { "COPY" })
                                .font(FONT_MONO)
                                .size(10)
                        )
                        .padding([3, 8])
                        .style(ghost_button)
                        .on_press(Message::CopyMessage(idx)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill);

                    items = items.push(
                        column![
                            container(
                                container(body)
                                    .padding([12, 16])
                                    .max_width(560)
                                    .style(user_bubble),
                            )
                            .width(Length::Fill)
                            .align_x(iced::alignment::Horizontal::Right),
                            controls,
                        ]
                        .spacing(6),
                    );
                } else {
                    let is_active_empty = self.streaming
                        && self.stream_assistant_idx == Some(idx)
                        && msg.raw_markdown.is_empty();
                    let body: Element<'_, Message> = if is_active_empty {
                        text("STREAMING...")
                            .font(FONT_MONO)
                            .size(11)
                            .color(Slate::ACCENT)
                            .into()
                    } else if msg.select_mode {
                        read_only_editor(
                            &msg.selectable_content,
                            selectable_reply_editor,
                            move |a| Message::SelectableAction(idx, a),
                        )
                    } else {
                        msg.doc.view().map(Message::MarkdownAction)
                    };

                    let mut meta_parts = Vec::new();
                    if let (Some(p), Some(m)) = (&msg.provider, &msg.model_id) {
                        if msg.via_fallback {
                            meta_parts.push(format!("{p} · {m} · via fallback"));
                        } else {
                            meta_parts.push(format!("{p} · {m}"));
                        }
                    }
                    match msg.status {
                        MessageStatus::Cancelled => meta_parts.push(String::from("CANCELLED")),
                        MessageStatus::Error => meta_parts.push(String::from("ERROR")),
                        MessageStatus::Complete => {}
                    }
                    if self.streaming && self.stream_assistant_idx == Some(idx) {
                        meta_parts.push(String::from("STREAMING"));
                    } else if let Some(ms) = msg.latency_ms {
                        meta_parts.push(format!("{:.1} S", ms as f64 / 1000.0));
                    }
                    if let Some(usage) = msg.usage {
                        if usage.input_tokens > 0 || usage.output_tokens > 0 {
                            meta_parts.push(format!(
                                "{} IN · {} OUT",
                                usage.input_tokens, usage.output_tokens
                            ));
                        }
                    }

                    let controls = row![
                        text(meta_parts.join(" · "))
                            .font(FONT_MONO)
                            .size(10)
                            .color(if msg.via_fallback {
                                Slate::ACCENT
                            } else {
                                Slate::FAINT
                            }),
                        space::horizontal(),
                        button(
                            text(if msg.select_mode { "DONE" } else { "SELECT" })
                                .font(FONT_MONO)
                                .size(10)
                        )
                        .padding([3, 8])
                        .style(ghost_button)
                        .on_press(Message::ToggleSelectMode(idx)),
                        button(
                            text(if msg.copied { "COPIED" } else { "COPY" })
                                .font(FONT_MONO)
                                .size(10)
                        )
                        .padding([3, 8])
                        .style(ghost_button)
                        .on_press(Message::CopyMessage(idx)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill);

                    items = items.push(column![body, controls].spacing(10));
                }
            }

            scrollable(
                container(items.max_width(720))
                    .width(Length::Fill)
                    .center_x(Length::Fill)
                    .padding([24, 24]),
            )
            .height(Length::Fill)
            .style(slate_scrollable)
            .into()
        };

        container(content)
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    }

    fn view_composer(&self) -> Element<'_, Message> {
        let can_send = self.can_send_now();
        let action_button = if self.streaming {
            button(text("STOP").font(FONT_MONO_BOLD).size(11))
                .padding([10, 18])
                .style(primary_button)
                .on_press(Message::StopStream)
        } else {
            button(text("SEND").font(FONT_MONO_BOLD).size(11))
                .padding([10, 18])
                .style(primary_button)
                .on_press_maybe(can_send.then_some(Message::SendPrompt))
        };

        let composer_box = container(
            row![
                text_editor(&self.composer)
                    .placeholder("Ask Anu")
                    .font(FONT_BODY)
                    .size(15)
                    .padding([8, 10])
                    .min_height(38)
                    .max_height(140)
                    .style(composer_editor)
                    .on_action(Message::ComposerAction)
                    .key_binding(move |key_press| {
                        if key_press.key == keyboard::Key::Named(keyboard::key::Named::Enter)
                            && !key_press.modifiers.shift()
                        {
                            can_send.then_some(text_editor::Binding::Custom(Message::SendPrompt))
                        } else {
                            text_editor::Binding::from_key_press(key_press)
                        }
                    }),
                action_button,
            ]
            .spacing(12)
            .align_y(Alignment::End),
        )
        .padding([8, 10])
        .max_width(720)
        .width(Length::Fill)
        .style(hairline_panel);

        let mut footer = column![composer_box]
            .spacing(8)
            .align_x(Alignment::Center)
            .width(Length::Fill);

        if let Some(msg) = self.missing_key_notice() {
            footer = footer.push(text(msg).font(FONT_MONO).size(11).color(Slate::WARN_INK));
        } else {
            footer = footer.push(
                text("ENTER TO SEND · SHIFT+ENTER FOR A NEW LINE")
                    .font(FONT_MONO)
                    .size(10)
                    .color(Slate::FAINT),
            );
        }

        container(footer)
            .width(Length::Fill)
            .padding(Padding {
                top: 10.0,
                bottom: 16.0,
                left: 24.0,
                right: 24.0,
            })
            .into()
    }

    fn view_config_panel(&self) -> Element<'_, Message> {
        let tabs = row![
            button(text("PROVIDERS & MODELS").font(FONT_MONO_BOLD).size(10))
                .padding([5, 12])
                .style(if self.config_tab == ConfigTab::Providers {
                    active_tab_button
                } else {
                    secondary_button
                })
                .on_press(Message::SelectConfigTab(ConfigTab::Providers)),
            button(text("ROUTING & FALLBACK").font(FONT_MONO_BOLD).size(10))
                .padding([5, 12])
                .style(if self.config_tab == ConfigTab::Routing {
                    active_tab_button
                } else {
                    secondary_button
                })
                .on_press(Message::SelectConfigTab(ConfigTab::Routing)),
            button(
                text(if self.update_available.is_some() {
                    "UPDATES *"
                } else {
                    "UPDATES"
                })
                .font(FONT_MONO_BOLD)
                .size(10),
            )
            .padding([5, 12])
            .style(if self.config_tab == ConfigTab::Updates {
                active_tab_button
            } else {
                secondary_button
            })
            .on_press(Message::SelectConfigTab(ConfigTab::Updates)),
        ]
        .spacing(6);

        let inner = match self.config_tab {
            ConfigTab::Providers => self.view_providers_tab(),
            ConfigTab::Routing => self.view_routing_tab(),
            ConfigTab::Updates => self.view_updates_tab(),
        };

        container(
            column![tabs, inner]
                .spacing(12)
                .max_width(920),
        )
        .width(Length::Fill)
        .center_x(Length::Fill)
        .padding([12, 20])
        .style(hairline_panel)
        .into()
    }

    fn view_providers_tab(&self) -> Element<'_, Message> {
        let format_tabs = row(ApiFormat::ALL.into_iter().map(|fmt| {
            let active = self.editing_provider == Some(fmt);
            button(
                text(fmt.label().to_uppercase())
                    .font(FONT_MONO_BOLD)
                    .size(10),
            )
            .padding([5, 10])
            .style(if active {
                active_tab_button
            } else {
                secondary_button
            })
            .on_press(Message::SelectEditingProvider(fmt))
            .into()
        }))
        .spacing(6);

        let mut top_row = row![
            text("PROVIDER").font(FONT_MONO).size(10).color(Slate::MUTED),
            format_tabs,
            space::horizontal(),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let active_presence = self
            .editing_provider
            .and_then(|fmt| self.key_presences.get(&fmt));
        if let Some(presence) = active_presence {
            let status = match presence.source {
                SecretSource::Keychain => format!("KEYCHAIN · {}", presence.masked),
                SecretSource::EnvVar(var) => format!("ENV ({var}) · {}", presence.masked),
            };
            top_row = top_row.push(text(status).font(FONT_MONO).size(10).color(Slate::ACCENT));
        }

        let current_url = self
            .editing_provider
            .map(|f| self.config.provider_config(f).base_url)
            .unwrap_or_default();
        let key_placeholder = match active_presence {
            Some(KeyPresence {
                source: SecretSource::Keychain,
                ..
            }) => "Saved in keychain",
            _ => "Paste API key",
        };
        let save_enabled =
            self.editing_provider.is_some() && !self.api_key_input.trim().is_empty();

        let creds_row = row![
            column![
                text("BASE URL").font(FONT_MONO).size(10).color(Slate::MUTED),
                text_input("https://...", &current_url)
                    .font(FONT_MONO)
                    .size(12)
                    .padding([7, 9])
                    .style(slate_input)
                    .on_input(Message::BaseUrlChanged),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                text("API KEY").font(FONT_MONO).size(10).color(Slate::MUTED),
                row![
                    text_input(key_placeholder, &self.api_key_input)
                        .secure(true)
                        .font(FONT_MONO)
                        .size(12)
                        .padding([7, 9])
                        .style(slate_input)
                        .on_input(Message::ApiKeyChanged),
                    button(text("SAVE KEY").font(FONT_MONO_BOLD).size(10))
                        .padding([8, 12])
                        .style(secondary_button)
                        .on_press_maybe(save_enabled.then_some(Message::SaveKey)),
                ]
                .spacing(6),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
        ]
        .spacing(12)
        .width(Length::Fill);

        let mut models_section = column![
            text("SAVED MODELS")
                .font(FONT_MONO)
                .size(10)
                .color(Slate::MUTED),
        ]
        .spacing(6);

        if let Some(fmt) = self.editing_provider {
            let pcfg = self.config.provider_config(fmt);
            let mut list_row = row![].spacing(6).align_y(Alignment::Center);
            if pcfg.models.is_empty() {
                list_row = list_row.push(
                    text("No models saved for this provider")
                        .font(FONT_MONO)
                        .size(10)
                        .color(Slate::FAINT),
                );
            } else {
                for m in pcfg.models {
                    let is_active = self.config.active_provider == Some(fmt)
                        && self.config.active_model_id.as_deref() == Some(m.id.as_str());
                    let mref = ModelRef {
                        provider: fmt,
                        model_id: m.id.clone(),
                    };
                    let rm_id = m.id.clone();
                    let label = if m.label != m.id {
                        format!("{} ({})", m.label, m.id)
                    } else {
                        m.id.clone()
                    };
                    list_row = list_row.push(
                        row![
                            button(
                                text(if is_active {
                                    format!("● {label}")
                                } else {
                                    label
                                })
                                .font(FONT_MONO)
                                .size(10)
                            )
                            .padding([4, 8])
                            .style(if is_active {
                                active_tab_button
                            } else {
                                secondary_button
                            })
                            .on_press(Message::SelectActiveModel(mref)),
                            button(text("×").font(FONT_MONO).size(10))
                                .padding([4, 6])
                                .style(ghost_button)
                                .on_press(Message::RemoveModel(fmt, rm_id)),
                        ]
                        .spacing(2),
                    );
                }
            }
            models_section = models_section.push(
                scrollable(list_row).direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::default(),
                )),
            );
        }

        let add_enabled =
            self.editing_provider.is_some() && !self.new_model_id.trim().is_empty();
        let add_row = row![
            text_input("model id", &self.new_model_id)
                .font(FONT_MONO)
                .size(12)
                .padding([6, 9])
                .style(slate_input)
                .on_input(Message::NewModelIdChanged)
                .width(Length::FillPortion(2)),
            text_input("display label (optional)", &self.new_model_label)
                .font(FONT_MONO)
                .size(12)
                .padding([6, 9])
                .style(slate_input)
                .on_input(Message::NewModelLabelChanged)
                .width(Length::FillPortion(2)),
            button(text("ADD MODEL").font(FONT_MONO_BOLD).size(10))
                .padding([7, 12])
                .style(secondary_button)
                .on_press_maybe(add_enabled.then_some(Message::AddModel)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        models_section = models_section.push(add_row);

        column![top_row, creds_row, models_section]
            .spacing(10)
            .into()
    }

    fn view_routing_tab(&self) -> Element<'_, Message> {
        let mode_row = row![
            text("MODE").font(FONT_MONO).size(10).color(Slate::MUTED),
            button(text("MANUAL").font(FONT_MONO_BOLD).size(10))
                .padding([5, 10])
                .style(if self.config.routing.mode == RoutingMode::Manual {
                    active_tab_button
                } else {
                    secondary_button
                })
                .on_press(Message::SetRoutingMode(RoutingMode::Manual)),
            button(text("RULES").font(FONT_MONO_BOLD).size(10))
                .padding([5, 10])
                .style(if self.config.routing.mode == RoutingMode::Rules {
                    active_tab_button
                } else {
                    secondary_button
                })
                .on_press(Message::SetRoutingMode(RoutingMode::Rules)),
            space::horizontal(),
            text("HISTORY CHARS")
                .font(FONT_MONO)
                .size(10)
                .color(Slate::MUTED),
            text_input("24000", &self.history_budget_input)
                .font(FONT_MONO)
                .size(11)
                .padding([4, 8])
                .width(90)
                .style(slate_input)
                .on_input(Message::HistoryBudgetChanged),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let all_models = self.config.all_saved_models();

        // Rules list + add rule controls
        let mut rules_col = column![
            text("ROUTING RULES (FIRST MATCH WINS)")
                .font(FONT_MONO)
                .size(10)
                .color(Slate::MUTED),
        ]
        .spacing(4);

        for (i, rule) in self.config.routing.rules.iter().enumerate() {
            rules_col = rules_col.push(
                row![
                    text(format!("{}. {} → {}", i + 1, rule.condition.summary(), rule.target.display_label()))
                        .font(FONT_MONO)
                        .size(10)
                        .color(Slate::INK),
                    space::horizontal(),
                    button(text("↑").font(FONT_MONO).size(10))
                        .padding([2, 6])
                        .style(ghost_button)
                        .on_press_maybe((i > 0).then_some(Message::MoveRoutingRuleUp(i))),
                    button(text("↓").font(FONT_MONO).size(10))
                        .padding([2, 6])
                        .style(ghost_button)
                        .on_press_maybe(
                            (i + 1 < self.config.routing.rules.len())
                                .then_some(Message::MoveRoutingRuleDown(i))
                        ),
                    button(text("×").font(FONT_MONO).size(10))
                        .padding([2, 6])
                        .style(ghost_button)
                        .on_press(Message::RemoveRoutingRule(i)),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }

        let kind_buttons = row(NewRuleKind::ALL.into_iter().map(|k| {
            button(text(k.label()).font(FONT_MONO).size(9))
                .padding([4, 7])
                .style(if self.new_rule_kind == k {
                    active_tab_button
                } else {
                    secondary_button
                })
                .on_press(Message::SelectNewRuleKind(k))
                .into()
        }))
        .spacing(4);

        let mut add_rule_row = row![kind_buttons].spacing(6).align_y(Alignment::Center);
        if self.new_rule_kind.needs_threshold() {
            add_rule_row = add_rule_row.push(
                text_input("N", &self.new_rule_threshold)
                    .font(FONT_MONO)
                    .size(10)
                    .padding([4, 6])
                    .width(64)
                    .style(slate_input)
                    .on_input(Message::NewRuleThresholdChanged),
            );
        }
        add_rule_row = add_rule_row.push(
            button(text("ADD RULE").font(FONT_MONO_BOLD).size(9))
                .padding([5, 10])
                .style(secondary_button)
                .on_press_maybe(self.new_rule_target.is_some().then_some(Message::AddRoutingRule)),
        );

        let mut target_row = row![
            text("TARGET").font(FONT_MONO).size(9).color(Slate::MUTED),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        for m in &all_models {
            let active = self.new_rule_target.as_ref() == Some(m);
            target_row = target_row.push(
                button(text(m.display_label()).font(FONT_MONO).size(9))
                    .padding([3, 7])
                    .style(if active {
                        active_tab_button
                    } else {
                        secondary_button
                    })
                    .on_press(Message::SelectNewRuleTarget(m.clone())),
            );
        }

        rules_col = rules_col.push(
            scrollable(target_row).direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::default(),
            )),
        );
        rules_col = rules_col.push(add_rule_row);

        // Fallback chain
        let mut fb_col = column![
            text("FALLBACK CHAIN (ONLY ON RATE LIMIT / NETWORK / SERVER BEFORE FIRST TOKEN)")
                .font(FONT_MONO)
                .size(10)
                .color(Slate::MUTED),
        ]
        .spacing(4);

        for (i, mref) in self.config.routing.fallback_chain.iter().enumerate() {
            let has_key = self.key_presences.contains_key(&mref.provider);
            let label = if has_key {
                format!("{}. {}", i + 1, mref.display_label())
            } else {
                format!("{}. {} (NO KEY)", i + 1, mref.display_label())
            };
            fb_col = fb_col.push(
                row![
                    text(label).font(FONT_MONO).size(10).color(if has_key {
                        Slate::INK
                    } else {
                        Slate::WARN_INK
                    }),
                    space::horizontal(),
                    button(text("↑").font(FONT_MONO).size(10))
                        .padding([2, 6])
                        .style(ghost_button)
                        .on_press_maybe((i > 0).then_some(Message::MoveFallbackUp(i))),
                    button(text("↓").font(FONT_MONO).size(10))
                        .padding([2, 6])
                        .style(ghost_button)
                        .on_press_maybe(
                            (i + 1 < self.config.routing.fallback_chain.len())
                                .then_some(Message::MoveFallbackDown(i))
                        ),
                    button(text("×").font(FONT_MONO).size(10))
                        .padding([2, 6])
                        .style(ghost_button)
                        .on_press(Message::RemoveFallbackModel(i)),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }

        let mut add_fb_row = row![
            text("ADD:").font(FONT_MONO).size(9).color(Slate::MUTED),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        for m in all_models {
            if !self.config.routing.fallback_chain.contains(&m) {
                add_fb_row = add_fb_row.push(
                    button(text(format!("+ {}", m.display_label())).font(FONT_MONO).size(9))
                        .padding([3, 7])
                        .style(secondary_button)
                        .on_press(Message::AddFallbackModel(m)),
                );
            }
        }
        fb_col = fb_col.push(
            scrollable(add_fb_row).direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::default(),
            )),
        );

        container(
            scrollable(column![mode_row, rules_col, fb_col].spacing(10))
                .style(slate_scrollable),
        )
        .max_height(240)
        .into()
    }

    fn view_updates_tab(&self) -> Element<'_, Message> {
        let effective_repo = resolve_update_repo(self.config.update_repo.as_deref());
        let repo_placeholder = anu_core::updater::default_update_repo()
            .unwrap_or("owner/repo (e.g. yourname/anu)");

        let version_row = row![
            text(format!("CURRENT VERSION: v{}", env!("CARGO_PKG_VERSION")))
                .font(FONT_MONO_BOLD)
                .size(10)
                .color(Slate::INK),
            text(format!(
                "PLATFORM: {}",
                anu_core::updater::platform_asset_name()
            ))
            .font(FONT_MONO)
            .size(10)
            .color(Slate::MUTED),
            space::horizontal(),
            button(
                text(if self.config.check_updates_on_startup {
                    "CHECK ON STARTUP: ON"
                } else {
                    "CHECK ON STARTUP: OFF"
                })
                .font(FONT_MONO_BOLD)
                .size(10),
            )
            .padding([5, 10])
            .style(if self.config.check_updates_on_startup {
                active_tab_button
            } else {
                secondary_button
            })
            .on_press(Message::ToggleCheckUpdatesOnStartup),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let check_btn = button(
            text(if self.update_checking {
                "CHECKING..."
            } else {
                "CHECK FOR UPDATES"
            })
            .font(FONT_MONO_BOLD)
            .size(10),
        )
        .padding([7, 14])
        .style(primary_button);
        let check_btn = if self.update_checking || self.update_installing {
            check_btn
        } else {
            check_btn.on_press(Message::CheckForUpdates)
        };

        let repo_row = row![
            text("GITHUB REPO")
                .font(FONT_MONO)
                .size(10)
                .color(Slate::MUTED),
            text_input(repo_placeholder, &self.update_repo_input)
                .font(FONT_MONO)
                .size(12)
                .padding([6, 10])
                .style(slate_input)
                .on_input(Message::UpdateRepoChanged)
                .width(Length::Fill),
            check_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut col = column![version_row, repo_row].spacing(10);

        if effective_repo.is_none() {
            col = col.push(
                text("Set your GitHub repository slug (owner/repo) to check Releases for SHA-256 verified upgrades.")
                    .font(FONT_MONO)
                    .size(10)
                    .color(Slate::FAINT),
            );
        }

        if let Some(ref err) = self.update_error {
            col = col.push(
                container(
                    text(err)
                        .font(FONT_MONO)
                        .size(10)
                        .color(Slate::WARN_INK),
                )
                .padding([8, 12])
                .width(Length::Fill)
                .style(warn_panel),
            );
        } else if let Some(ref status) = self.update_status {
            col = col.push(
                text(status)
                    .font(FONT_MONO)
                    .size(10)
                    .color(Slate::ACCENT),
            );
        }

        if let Some(ref info) = self.update_available {
            let size_label = if info.asset_size >= 1024 * 1024 {
                format!("{:.1} MB", info.asset_size as f64 / (1024.0 * 1024.0))
            } else if info.asset_size > 0 {
                format!("{} KB", (info.asset_size + 1023) / 1024)
            } else {
                String::from("size unknown")
            };

            let action_btn = if self.update_installed {
                button(text("RESTART NOW").font(FONT_MONO_BOLD).size(10))
                    .padding([7, 14])
                    .style(primary_button)
                    .on_press(Message::RestartForUpdate)
            } else {
                let btn = button(
                    text(if self.update_installing {
                        "INSTALLING..."
                    } else {
                        "DOWNLOAD & INSTALL"
                    })
                    .font(FONT_MONO_BOLD)
                    .size(10),
                )
                .padding([7, 14])
                .style(primary_button);
                if self.update_installing || self.update_checking {
                    btn
                } else {
                    btn.on_press(Message::InstallUpdate)
                }
            };

            let mut info_col = column![
                row![
                    text(format!("{} READY", info.tag_name.to_uppercase()))
                        .font(FONT_MONO_BOLD)
                        .size(11)
                        .color(Slate::INK),
                    text(format!("{} · {size_label} · SHA-256 REQUIRED", info.asset_name))
                        .font(FONT_MONO)
                        .size(10)
                        .color(Slate::MUTED),
                    space::horizontal(),
                    action_btn,
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(6);

            if !info.notes.is_empty() {
                info_col = info_col.push(
                    text(&info.notes)
                        .font(FONT_BODY)
                        .size(12)
                        .color(Slate::MUTED),
                );
            }

            col = col.push(
                container(info_col)
                    .padding([10, 14])
                    .width(Length::Fill)
                    .style(user_bubble),
            );
        }

        col.into()
    }
}

fn read_only_editor<'a>(
    content: &'a text_editor::Content,
    style_fn: fn(&Theme, text_editor::Status) -> text_editor::Style,
    on_action: impl Fn(text_editor::Action) -> Message + 'a,
) -> Element<'a, Message> {
    text_editor(content)
        .font(FONT_BODY)
        .size(15)
        .line_height(1.7)
        .padding(Padding::ZERO)
        .style(style_fn)
        .on_action(on_action)
        .key_binding(|key_press| {
            match text_editor::Binding::<Message>::from_key_press(key_press) {
                Some(
                    b @ (text_editor::Binding::Copy
                    | text_editor::Binding::Move(_)
                    | text_editor::Binding::Select(_)
                    | text_editor::Binding::SelectWord
                    | text_editor::Binding::SelectLine
                    | text_editor::Binding::SelectAll
                    | text_editor::Binding::Unfocus),
                ) => Some(b),
                _ => None,
            }
        })
        .into()
}

fn tokio_stream_from_mpsc(
    mut rx: tokio::sync::mpsc::Receiver<RoutedStreamEvent>,
) -> impl futures::Stream<Item = RoutedStreamEvent> {
    futures::stream::poll_fn(move |cx| rx.poll_recv(cx))
}
