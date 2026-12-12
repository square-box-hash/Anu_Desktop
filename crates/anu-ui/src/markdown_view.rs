//! Custom Slate Markdown renderer built on `iced::widget::markdown::Viewer`.

use crate::theme::{FONT_BODY, FONT_DISPLAY, FONT_MONO, Slate, code_block_box, ghost_button};
use iced::border;
use iced::widget::markdown::{self, Bullet, Column, HeadingLevel, Item, Row, Settings, Text, Uri};
use iced::widget::{button, column, container, rich_text, row, rule, text};
use iced::{Element, Length, Padding, Theme};

#[derive(Debug, Clone)]
pub enum MarkdownAction {
    LinkClicked(Uri),
    CopyCode(String),
}

pub struct SlateViewer;

impl SlateViewer {
    pub fn settings() -> Settings {
        let mut settings = Settings::with_text_size(
            15,
            markdown::Style {
                font: FONT_BODY,
                inline_code_padding: Padding::from([1, 5]),
                inline_code_highlight: markdown::Highlight {
                    background: Slate::SURFACE.into(),
                    border: border::width(1).color(Slate::LINE).rounded(0),
                },
                inline_code_color: Slate::INK,
                inline_code_font: FONT_MONO,
                code_block_font: FONT_MONO,
                link_color: Slate::ACCENT,
            },
        );
        settings.h1_size = 24.0.into();
        settings.h2_size = 20.0.into();
        settings.h3_size = 17.0.into();
        settings.code_size = 13.0.into();
        settings.spacing = 12.0.into();
        settings
    }
}

impl<'a> markdown::Viewer<'a, MarkdownAction, Theme, iced::Renderer> for SlateViewer {
    fn on_link_click(url: Uri) -> MarkdownAction {
        MarkdownAction::LinkClicked(url)
    }

    fn heading(
        &self,
        settings: Settings,
        level: &'a HeadingLevel,
        heading_text: &'a Text,
        index: usize,
    ) -> Element<'a, MarkdownAction, Theme, iced::Renderer> {
        let size = match level {
            HeadingLevel::H1 => settings.h1_size,
            HeadingLevel::H2 => settings.h2_size,
            HeadingLevel::H3 => settings.h3_size,
            HeadingLevel::H4 => settings.h4_size,
            HeadingLevel::H5 => settings.h5_size,
            HeadingLevel::H6 => settings.h6_size,
        };
        let style = markdown::Style {
            font: FONT_DISPLAY,
            ..settings.style
        };
        container(
            rich_text(heading_text.spans(style))
                .on_link_click(Self::on_link_click)
                .font(FONT_DISPLAY)
                .size(size)
                .color(Slate::INK),
        )
        .padding(Padding {
            top: if index > 0 { 10.0 } else { 0.0 },
            bottom: 2.0,
            ..Padding::ZERO
        })
        .into()
    }

    fn paragraph(
        &self,
        settings: Settings,
        paragraph_text: &Text,
    ) -> Element<'a, MarkdownAction, Theme, iced::Renderer> {
        rich_text(paragraph_text.spans(settings.style))
            .size(settings.text_size)
            .line_height(1.7)
            .color(Slate::INK)
            .on_link_click(Self::on_link_click)
            .into()
    }

    fn code_block(
        &self,
        settings: Settings,
        language: Option<&'a str>,
        code: &'a str,
        lines: &'a [Text],
    ) -> Element<'a, MarkdownAction, Theme, iced::Renderer> {
        let lang_label = language
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("CODE")
            .to_uppercase();

        let header = row![
            text(lang_label)
                .font(FONT_MONO)
                .size(11)
                .color(Slate::MUTED),
            iced::widget::space::horizontal(),
            button(
                text("COPY")
                    .font(FONT_MONO)
                    .size(10)
            )
            .padding([3, 8])
            .style(ghost_button)
            .on_press(MarkdownAction::CopyCode(code.to_owned())),
        ]
        .align_y(iced::Alignment::Center)
        .width(Length::Fill);

        let code_lines = column(lines.iter().map(|line| {
            rich_text(line.spans(settings.style))
                .font(FONT_MONO)
                .size(settings.code_size)
                .line_height(1.5)
                .on_link_click(Self::on_link_click)
                .into()
        }))
        .spacing(2);

        container(
            column![
                header,
                rule::horizontal(1),
                iced::widget::scrollable(code_lines)
                    .direction(iced::widget::scrollable::Direction::Horizontal(
                        iced::widget::scrollable::Scrollbar::default(),
                    )),
            ]
            .spacing(8),
        )
        .padding([10, 14])
        .width(Length::Fill)
        .style(code_block_box)
        .into()
    }

    fn unordered_list(
        &self,
        settings: Settings,
        bullets: &'a [Bullet],
    ) -> Element<'a, MarkdownAction, Theme, iced::Renderer> {
        markdown::unordered_list(self, settings, bullets)
    }

    fn ordered_list(
        &self,
        settings: Settings,
        start: u64,
        bullets: &'a [Bullet],
    ) -> Element<'a, MarkdownAction, Theme, iced::Renderer> {
        markdown::ordered_list(self, settings, start, bullets)
    }

    fn quote(
        &self,
        settings: Settings,
        contents: &'a [Item],
    ) -> Element<'a, MarkdownAction, Theme, iced::Renderer> {
        markdown::quote(self, settings, contents)
    }

    fn rule(
        &self,
        _settings: Settings,
    ) -> Element<'a, MarkdownAction, Theme, iced::Renderer> {
        rule::horizontal(1).into()
    }

    fn table(
        &self,
        settings: Settings,
        columns: &'a [Column],
        rows: &'a [Row],
    ) -> Element<'a, MarkdownAction, Theme, iced::Renderer> {
        markdown::table(self, settings, columns, rows)
    }
}
