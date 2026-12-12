//! Anu Desktop — Milestone 1 Spike
//!
//! Delivers the core native `iced` spike:
//! - Slate theme + embedded fonts (`Unbounded`, `Inter`, `JetBrains Mono`)
//! - BYOK provider configuration (OpenAI-compatible, Gemini, Anthropic) with
//!   OS keychain persistence via `keyring`
//! - Multi-line composer (`Enter` to send, `Shift+Enter` for newline)
//! - Streamed reply over `tokio::sync::mpsc` rendered as Markdown with text
//!   selection and clipboard copy.

mod markdown_view;
mod theme;

use anu_core::config::secrets::{KeychainStore, SecretSource};
use anu_core::providers::{
    ApiFormat, ChatMessage, ChatRequest, Role, StreamEvent, Usage, build_provider,
};
use iced::futures::{self, StreamExt};
use iced::keyboard;
use iced::widget::{
    button, column, container, markdown, row, scrollable, space, text, text_editor, text_input,
};
use iced::{Alignment, Element, Length, Padding, Task, Theme, clipboard, task};
use markdown_view::{MarkdownAction, SlateViewer};
use std::sync::Arc;
use std::time::Instant;
use theme::{
    FONT_BODY, FONT_DISPLAY, FONT_MONO, FONT_MONO_BOLD, INTER_BYTES, JETBRAINS_MONO_BYTES, Slate,
    UNBOUNDED_BYTES, active_tab_button, composer_editor, ghost_button, hairline_panel,
    hairline_rule, header_bar, primary_button, root_bg, secondary_button, selectable_reply_editor,
    slate_input, slate_scrollable, slate_theme, user_bubble, warn_panel,
};
use tokio::sync::watch;

const SPIKE_PROVIDER_ID: &str = "spike-primary";

pub fn main() -> iced::Result {
    iced::application(AnuSpike::boot, AnuSpike::update, AnuSpike::view)
        .title("Anu — Milestone 1 Spike")
        .theme(AnuSpike::theme)
        .font(INTER_BYTES)
        .font(UNBOUNDED_BYTES)
        .font(JETBRAINS_MONO_BYTES)
        .default_font(FONT_BODY)
        .window_size((1160.0, 820.0))
        .centered()
        .run()
}

struct AssistantTurn {
    raw_markdown: String,
    markdown_content: markdown::Content,
    selectable_content: text_editor::Content,
    select_mode: bool,
    streaming: bool,
    latency_ms: Option<u128>,
    usage: Option<Usage>,
}

impl AssistantTurn {
    fn new_streaming() -> Self {
        Self {
            raw_markdown: String::new(),
            markdown_content: markdown::Content::new(),
            selectable_content: text_editor::Content::new(),
            select_mode: false,
            streaming: true,
            latency_ms: None,
            usage: None,
        }
    }

    fn push_token(&mut self, token: &str) {
        self.raw_markdown.push_str(token);
        self.markdown_content.push_str(token);
        self.selectable_content
            .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
        self.selectable_content
            .perform(text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(
                token.to_owned(),
            ))));
    }

    fn finish(&mut self, elapsed_ms: u128) {
        self.streaming = false;
        self.latency_ms = Some(elapsed_ms);
        self.selectable_content = text_editor::Content::with_text(&self.raw_markdown);
    }
}

struct Turn {
    user_prompt: String,
    assistant: AssistantTurn,
}

#[derive(Debug, Clone)]
enum Message {
    ToggleConfig,
    SelectFormat(ApiFormat),
    BaseUrlChanged(String),
    ModelChanged(String),
    ApiKeyChanged(String),
    SaveKey,
    ComposerAction(text_editor::Action),
    SendPrompt,
    StopStream,
    StreamEvent(StreamEvent),
    ToggleSelectMode(usize),
    SelectableAction(usize, text_editor::Action),
    CopyReply(usize),
    MarkdownAction(MarkdownAction),
}

struct AnuSpike {
    show_config: bool,
    api_format: ApiFormat,
    base_url: String,
    model_id: String,
    api_key: String,
    key_status: String,
    key_from_env: bool,
    composer: text_editor::Content,
    turns: Vec<Turn>,
    error_banner: Option<String>,
    status_note: Option<String>,
    streaming: bool,
    stream_started_at: Option<Instant>,
    cancel_tx: Option<watch::Sender<bool>>,
    stream_handle: Option<task::Handle>,
}

impl AnuSpike {
    fn resolve_initial_key(format: ApiFormat) -> (String, String, bool, bool) {
        let (resolved, err) = KeychainStore::resolve_provider_key(SPIKE_PROVIDER_ID, format);
        match resolved {
            Some(secret) => {
                let masked = KeychainStore::mask_key(&secret.value);
                match secret.source {
                    SecretSource::Keychain => {
                        (secret.value, format!("KEYCHAIN · {masked}"), false, false)
                    }
                    SecretSource::EnvVar(var) => (
                        secret.value,
                        format!("ENV ({var}) · {masked}"),
                        true,
                        false,
                    ),
                }
            }
            None => {
                let status = match err {
                    Some(e) => format!("NOT SET · KEYCHAIN UNAVAILABLE ({e})"),
                    None => String::from("NOT SET (KEYCHAIN OR ENV)"),
                };
                (String::new(), status, false, true)
            }
        }
    }

    fn boot() -> (Self, Task<Message>) {
        let format = ApiFormat::OpenAiCompatible;
        let (api_key, key_status, key_from_env, show_config) = Self::resolve_initial_key(format);

        let state = Self {
            show_config,
            api_format: format,
            base_url: format.default_base_url().to_owned(),
            model_id: format.default_model().to_owned(),
            api_key,
            key_status,
            key_from_env,
            composer: text_editor::Content::new(),
            turns: Vec::new(),
            error_banner: None,
            status_note: None,
            streaming: false,
            stream_started_at: None,
            cancel_tx: None,
            stream_handle: None,
        };
        (state, Task::none())
    }

    fn theme(&self) -> Theme {
        slate_theme()
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleConfig => {
                self.show_config = !self.show_config;
                Task::none()
            }
            Message::SelectFormat(format) => {
                self.api_format = format;
                self.base_url = format.default_base_url().to_owned();
                self.model_id = format.default_model().to_owned();
                if self.api_key.trim().is_empty() || self.key_from_env {
                    let (api_key, key_status, key_from_env, _) = Self::resolve_initial_key(format);
                    self.api_key = api_key;
                    self.key_status = key_status;
                    self.key_from_env = key_from_env;
                }
                Task::none()
            }
            Message::BaseUrlChanged(val) => {
                self.base_url = val;
                Task::none()
            }
            Message::ModelChanged(val) => {
                self.model_id = val;
                Task::none()
            }
            Message::ApiKeyChanged(val) => {
                self.api_key = val;
                self.key_from_env = false;
                Task::none()
            }
            Message::SaveKey => {
                self.key_from_env = false;
                match KeychainStore::set_provider_key(SPIKE_PROVIDER_ID, &self.api_key) {
                    Ok(()) => {
                        let masked = KeychainStore::mask_key(&self.api_key);
                        self.key_status = format!("KEYCHAIN · {masked}");
                        self.status_note = Some(String::from("API key saved to OS keychain."));
                        self.error_banner = None;
                    }
                    Err(err) => {
                        let masked = KeychainStore::mask_key(&self.api_key);
                        self.key_status = format!("MEMORY ONLY · {masked}");
                        self.status_note = Some(format!(
                            "OS keychain unavailable ({err}); key kept in memory for this session."
                        ));
                    }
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
                if self.base_url.trim().is_empty() || self.model_id.trim().is_empty() {
                    self.error_banner = Some(String::from(
                        "Configure a Base URL and Model ID in BYOK CONFIG before sending.",
                    ));
                    self.show_config = true;
                    return Task::none();
                }

                self.error_banner = None;
                self.status_note = None;

                // Build multi-turn context from existing turns + new prompt.
                let mut messages = Vec::new();
                for turn in &self.turns {
                    messages.push(ChatMessage {
                        role: Role::User,
                        content: turn.user_prompt.clone(),
                    });
                    if !turn.assistant.raw_markdown.is_empty() {
                        messages.push(ChatMessage {
                            role: Role::Assistant,
                            content: turn.assistant.raw_markdown.clone(),
                        });
                    }
                }
                messages.push(ChatMessage {
                    role: Role::User,
                    content: prompt.clone(),
                });

                self.composer = text_editor::Content::new();
                self.turns.push(Turn {
                    user_prompt: prompt,
                    assistant: AssistantTurn::new_streaming(),
                });
                self.streaming = true;
                self.stream_started_at = Some(Instant::now());

                let provider = build_provider(
                    String::from(SPIKE_PROVIDER_ID),
                    self.api_format,
                    self.base_url.clone(),
                    self.api_key.clone(),
                    self.model_id.clone(),
                );
                let req = ChatRequest {
                    model: self.model_id.clone(),
                    messages,
                    system_prompt: Some(String::from(
                        "You are Anu. Reply clearly using clean Markdown with fenced code blocks where helpful.",
                    )),
                    temperature: None,
                    max_tokens: Some(4096),
                };

                let (cancel_tx, cancel_rx) = watch::channel(false);
                self.cancel_tx = Some(cancel_tx);

                let event_stream = futures::stream::once(async move {
                    match provider.stream(req, cancel_rx).await {
                        Ok(rx) => {
                            let stream = tokio_stream_from_mpsc(rx);
                            stream.boxed()
                        }
                        Err(err) => {
                            futures::stream::once(async move { StreamEvent::Error(err.to_string()) })
                                .boxed()
                        }
                    }
                })
                .flatten();

                let (stream_task, handle) = Task::run(event_stream, Message::StreamEvent).abortable();
                self.stream_handle = Some(handle);
                stream_task
            }
            Message::StopStream => {
                if let Some(tx) = self.cancel_tx.take() {
                    let _ = tx.send(true);
                }
                if let Some(handle) = self.stream_handle.take() {
                    handle.abort();
                }
                self.finish_active_turn();
                Task::none()
            }
            Message::StreamEvent(event) => match event {
                StreamEvent::Token(tok) => {
                    if let Some(turn) = self.turns.last_mut() {
                        turn.assistant.push_token(&tok);
                    }
                    Task::none()
                }
                StreamEvent::Usage(usage) => {
                    if let Some(turn) = self.turns.last_mut() {
                        turn.assistant.usage = Some(usage);
                    }
                    Task::none()
                }
                StreamEvent::Done => {
                    self.finish_active_turn();
                    Task::none()
                }
                StreamEvent::Error(err) => {
                    self.error_banner = Some(err);
                    self.finish_active_turn();
                    Task::none()
                }
            },
            Message::ToggleSelectMode(index) => {
                if let Some(turn) = self.turns.get_mut(index) {
                    turn.assistant.select_mode = !turn.assistant.select_mode;
                }
                Task::none()
            }
            Message::SelectableAction(index, action) => {
                // Allow selection, cursor movement, scrolling, and copy only; block edits.
                if !action.is_edit() {
                    if let Some(turn) = self.turns.get_mut(index) {
                        turn.assistant.selectable_content.perform(action);
                    }
                }
                Task::none()
            }
            Message::CopyReply(index) => {
                if let Some(turn) = self.turns.get(index) {
                    self.status_note = Some(String::from("Reply copied to clipboard."));
                    return clipboard::write(turn.assistant.raw_markdown.clone());
                }
                Task::none()
            }
            Message::MarkdownAction(action) => match action {
                MarkdownAction::LinkClicked(url) => {
                    self.status_note = Some(format!("Link clicked: {url}"));
                    Task::none()
                }
                MarkdownAction::CopyCode(code) => {
                    self.status_note = Some(String::from("Code block copied to clipboard."));
                    clipboard::write(code)
                }
            },
        }
    }

    fn finish_active_turn(&mut self) {
        self.streaming = false;
        self.cancel_tx = None;
        self.stream_handle = None;
        let elapsed = self
            .stream_started_at
            .take()
            .map(|t| t.elapsed().as_millis())
            .unwrap_or(0);
        if let Some(turn) = self.turns.last_mut() {
            if turn.assistant.streaming {
                turn.assistant.finish(elapsed);
            }
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let header_meta = format!(
            "{} · {}",
            self.api_format.label().to_uppercase(),
            self.model_id.to_uppercase()
        );

        let header = container(
            row![
                text("01 /")
                    .font(FONT_MONO)
                    .size(11)
                    .color(Slate::MUTED),
                text("ANU SPIKE")
                    .font(FONT_MONO_BOLD)
                    .size(11)
                    .color(Slate::INK),
                space::horizontal(),
                text(header_meta)
                    .font(FONT_MONO)
                    .size(11)
                    .color(Slate::MUTED),
                button(
                    text(if self.show_config { "HIDE CONFIG" } else { "BYOK CONFIG" })
                        .font(FONT_MONO_BOLD)
                        .size(10)
                )
                .padding([6, 12])
                .style(if self.show_config { active_tab_button } else { secondary_button })
                .on_press(Message::ToggleConfig),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([12, 24])
        .width(Length::Fill)
        .style(header_bar);

        let mut layout_col = column![header, container(space::horizontal()).height(1).width(Length::Fill).style(hairline_rule)];

        if self.show_config {
            layout_col = layout_col.push(self.view_config_bar());
            layout_col = layout_col.push(
                container(space::horizontal())
                    .height(1)
                    .width(Length::Fill)
                    .style(hairline_rule),
            );
        }

        // Thread area centered at ~720px max width
        let thread_content: Element<'_, Message> = if self.turns.is_empty() {
            container(
                column![
                    text("Anu Desktop — Milestone 1")
                        .font(FONT_DISPLAY)
                        .size(22)
                        .color(Slate::INK),
                    text("Configure any BYOK provider (OpenAI-compatible, Gemini, or Anthropic) above and send a prompt to test live SSE streaming, Markdown rendering, and text selection.")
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
            let mut items = column![].spacing(28).width(Length::Fill);
            for (idx, turn) in self.turns.iter().enumerate() {
                let user_card = container(
                    container(
                        text(&turn.user_prompt)
                            .font(FONT_BODY)
                            .size(15)
                            .line_height(1.6)
                            .color(Slate::INK),
                    )
                    .padding([12, 16])
                    .max_width(560)
                    .style(user_bubble),
                )
                .width(Length::Fill)
                .align_x(iced::alignment::Horizontal::Right);

                let reply_body: Element<'_, Message> = if turn.assistant.raw_markdown.is_empty()
                    && turn.assistant.streaming
                {
                    text("STREAMING...")
                        .font(FONT_MONO)
                        .size(11)
                        .color(Slate::ACCENT)
                        .into()
                } else if turn.assistant.select_mode {
                    text_editor(&turn.assistant.selectable_content)
                        .font(FONT_BODY)
                        .size(15)
                        .line_height(1.7)
                        .padding(Padding::ZERO)
                        .highlight("md", iced::highlighter::Theme::Base16Ocean)
                        .style(selectable_reply_editor)
                        .on_action(move |action| Message::SelectableAction(idx, action))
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
                } else {
                    markdown::view_with(
                        turn.assistant.markdown_content.items(),
                        SlateViewer::settings(),
                        &SlateViewer,
                    )
                    .map(Message::MarkdownAction)
                };

                let mut meta_parts = Vec::new();
                if turn.assistant.streaming {
                    meta_parts.push(String::from("STREAMING"));
                } else if let Some(ms) = turn.assistant.latency_ms {
                    meta_parts.push(format!("{:.1} S", ms as f64 / 1000.0));
                }
                if let Some(usage) = turn.assistant.usage {
                    if usage.input_tokens > 0 || usage.output_tokens > 0 {
                        meta_parts.push(format!(
                            "{} IN · {} OUT",
                            usage.input_tokens, usage.output_tokens
                        ));
                    }
                }
                let meta_text = meta_parts.join(" · ");

                let reply_controls = row![
                    text(meta_text)
                        .font(FONT_MONO)
                        .size(10)
                        .color(Slate::FAINT),
                    space::horizontal(),
                    button(
                        text(if turn.assistant.select_mode {
                            "MARKDOWN VIEW"
                        } else {
                            "SELECT TEXT"
                        })
                        .font(FONT_MONO)
                        .size(10)
                    )
                    .padding([3, 8])
                    .style(ghost_button)
                    .on_press(Message::ToggleSelectMode(idx)),
                    button(text("COPY").font(FONT_MONO).size(10))
                        .padding([3, 8])
                        .style(ghost_button)
                        .on_press(Message::CopyReply(idx)),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill);

                items = items.push(column![user_card, reply_body, reply_controls].spacing(14));
            }

            scrollable(
                container(items.max_width(720))
                    .width(Length::Fill)
                    .center_x(Length::Fill)
                    .padding([28, 24]),
            )
            .height(Length::Fill)
            .style(slate_scrollable)
            .into()
        };

        layout_col = layout_col.push(container(thread_content).height(Length::Fill).width(Length::Fill));

        if let Some(ref err) = self.error_banner {
            layout_col = layout_col.push(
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
            layout_col = layout_col.push(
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

        // Composer bar
        let action_button = if self.streaming {
            button(
                text("STOP")
                    .font(FONT_MONO_BOLD)
                    .size(11),
            )
            .padding([10, 18])
            .style(primary_button)
            .on_press(Message::StopStream)
        } else {
            button(
                text("SEND")
                    .font(FONT_MONO_BOLD)
                    .size(11),
            )
            .padding([10, 18])
            .style(primary_button)
            .on_press(Message::SendPrompt)
        };

        let composer_box = container(
            row![
                text_editor(&self.composer)
                    .placeholder("Ask Anu")
                    .font(FONT_BODY)
                    .size(15)
                    .padding([8, 10])
                    .min_height(38)
                    .max_height(160)
                    .style(composer_editor)
                    .on_action(Message::ComposerAction)
                    .key_binding(|key_press| {
                        if key_press.key == keyboard::Key::Named(keyboard::key::Named::Enter)
                            && !key_press.modifiers.shift()
                        {
                            Some(text_editor::Binding::Custom(Message::SendPrompt))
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

        let composer_footer = column![
            composer_box,
            text("ENTER TO SEND · SHIFT+ENTER FOR A NEW LINE")
                .font(FONT_MONO)
                .size(10)
                .color(Slate::FAINT),
        ]
        .spacing(8)
        .align_x(Alignment::Center)
        .width(Length::Fill);

        layout_col = layout_col.push(
            container(composer_footer)
                .width(Length::Fill)
                .padding(Padding {
                    top: 12.0,
                    bottom: 18.0,
                    left: 24.0,
                    right: 24.0,
                }),
        );

        container(layout_col)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(root_bg)
            .into()
    }

    fn view_config_bar(&self) -> Element<'_, Message> {
        let format_tabs = row(ApiFormat::ALL.into_iter().map(|fmt| {
            let active = fmt == self.api_format;
            button(
                text(fmt.label().to_uppercase())
                    .font(FONT_MONO_BOLD)
                    .size(10),
            )
            .padding([6, 12])
            .style(if active { active_tab_button } else { secondary_button })
            .on_press(Message::SelectFormat(fmt))
            .into()
        }))
        .spacing(6);

        let fields = row![
            column![
                text("BASE URL").font(FONT_MONO).size(10).color(Slate::MUTED),
                text_input("https://openrouter.ai/api/v1", &self.base_url)
                    .font(FONT_MONO)
                    .size(12)
                    .padding([8, 10])
                    .style(slate_input)
                    .on_input(Message::BaseUrlChanged),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                text("MODEL ID").font(FONT_MONO).size(10).color(Slate::MUTED),
                text_input("model-id", &self.model_id)
                    .font(FONT_MONO)
                    .size(12)
                    .padding([8, 10])
                    .style(slate_input)
                    .on_input(Message::ModelChanged),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            column![
                text("API KEY (KEYCHAIN OR ENV)").font(FONT_MONO).size(10).color(Slate::MUTED),
                row![
                    text_input("sk-...", &self.api_key)
                        .secure(true)
                        .font(FONT_MONO)
                        .size(12)
                        .padding([8, 10])
                        .style(slate_input)
                        .on_input(Message::ApiKeyChanged),
                    button(text("SAVE KEY").font(FONT_MONO_BOLD).size(10))
                        .padding([9, 12])
                        .style(secondary_button)
                        .on_press(Message::SaveKey),
                ]
                .spacing(6),
            ]
            .spacing(4)
            .width(Length::FillPortion(3)),
        ]
        .spacing(12)
        .width(Length::Fill);

        container(
            column![
                row![
                    text("PROVIDER FORMAT").font(FONT_MONO).size(10).color(Slate::MUTED),
                    format_tabs,
                    space::horizontal(),
                    text(&self.key_status)
                        .font(FONT_MONO)
                        .size(10)
                        .color(Slate::ACCENT),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
                fields,
            ]
            .spacing(12)
            .max_width(920),
        )
        .width(Length::Fill)
        .center_x(Length::Fill)
        .padding([14, 24])
        .style(hairline_panel)
        .into()
    }
}

fn tokio_stream_from_mpsc(
    mut rx: tokio::sync::mpsc::Receiver<StreamEvent>,
) -> impl futures::Stream<Item = StreamEvent> {
    futures::stream::poll_fn(move |cx| rx.poll_recv(cx))
}
