//! Slate Markdown parser and renderer built on `pulldown-cmark` + `iced`.
//!
//! Supports:
//! - Headings (with bold/italic/code spans) in `Unbounded`
//! - Paragraphs, lists (with indented continuations), blockquotes, rules, tables
//! - `$...$` inline math and `$$...$$` display math rendered as slightly tinted
//!   monospace spans/blocks with raw source untouched
//! - Syntax-highlighted fenced code blocks with `COPY`
//! - Ordered-list markers aligned to the same `FONT_BODY` + `line_height(1.7)` as
//!   body paragraphs.

use crate::theme::{
    FONT_BODY, FONT_DISPLAY, FONT_MONO, Slate, code_block_box, ghost_button, math_block_box,
};
use iced::alignment::Horizontal;
use iced::border;
use iced::font::{self, Font};
use iced::highlighter::{self, Stream as HighlightStream, Theme as HighlightTheme};
use iced::widget::{
    button, checkbox, column, container, rich_text, row, rule, scrollable, space, span, text,
};
use iced::{Alignment, Color, Element, Length, Padding};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Debug, Clone)]
pub enum MarkdownAction {
    LinkClicked(String),
    CopyCode(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum InlineSpan {
    Standard {
        text: String,
        strong: bool,
        emphasis: bool,
        strikethrough: bool,
        code: bool,
        math: bool,
        link: Option<String>,
    },
    Highlight {
        text: String,
        color: Option<Color>,
        font: Option<Font>,
    },
}

#[derive(Debug, Clone)]
pub enum MdBullet {
    Point { items: Vec<MdBlock> },
    Task { items: Vec<MdBlock>, done: bool },
}

impl MdBullet {
    fn items(&self) -> &[MdBlock] {
        match self {
            MdBullet::Point { items } | MdBullet::Task { items, .. } => items,
        }
    }

    fn push(&mut self, item: MdBlock) {
        let (MdBullet::Point { items } | MdBullet::Task { items, .. }) = self;
        items.push(item);
    }
}

#[derive(Debug, Clone)]
pub enum MdBlock {
    Heading(HeadingLevel, Vec<InlineSpan>),
    Paragraph(Vec<InlineSpan>),
    DisplayMath(String),
    CodeBlock {
        language: Option<String>,
        code: String,
        lines: Vec<Vec<InlineSpan>>,
    },
    List {
        start: Option<u64>,
        bullets: Vec<MdBullet>,
    },
    Quote(Vec<MdBlock>),
    Rule,
    Table {
        headers: Vec<Vec<MdBlock>>,
        rows: Vec<Vec<Vec<MdBlock>>>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct SlateMarkdownDoc {
    pub blocks: Vec<MdBlock>,
}

impl SlateMarkdownDoc {
    pub fn parse(source: &str) -> Self {
        Self {
            blocks: parse_markdown(source),
        }
    }

    pub fn view<'a>(&'a self) -> Element<'a, MarkdownAction> {
        render_blocks(&self.blocks, 12.0, Length::Fill)
    }

    pub fn view_compact<'a>(&'a self) -> Element<'a, MarkdownAction> {
        render_blocks(&self.blocks, 10.0, Length::Shrink)
    }
}

enum Scope {
    List {
        start: Option<u64>,
        bullets: Vec<MdBullet>,
    },
    Quote(Vec<MdBlock>),
    Table {
        headers: Vec<Vec<MdBlock>>,
        rows: Vec<Vec<Vec<MdBlock>>>,
        current_cell: Vec<MdBlock>,
        in_head: bool,
    },
}

pub fn parse_markdown(source: &str) -> Vec<MdBlock> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH;

    let parser = Parser::new_ext(source, options);

    let mut top_blocks: Vec<MdBlock> = Vec::new();
    let mut stack: Vec<Scope> = Vec::new();
    let mut spans: Vec<InlineSpan> = Vec::new();

    let mut strong = false;
    let mut emphasis = false;
    let mut strikethrough = false;
    let mut link: Option<String> = None;

    let mut code_block = false;
    let mut code_language: Option<String> = None;
    let mut code = String::new();
    let mut code_lines: Vec<Vec<InlineSpan>> = Vec::new();
    let mut highlighter: Option<HighlightStream> = None;

    let push_block = |stack: &mut Vec<Scope>, top: &mut Vec<MdBlock>, block: MdBlock| {
        if let Some(scope) = stack.last_mut() {
            match scope {
                Scope::List { bullets, .. } => {
                    if let Some(bullet) = bullets.last_mut() {
                        bullet.push(block);
                    }
                }
                Scope::Quote(items) => items.push(block),
                Scope::Table { current_cell, .. } => current_cell.push(block),
            }
        } else {
            top.push(block);
        }
    };

    for event in parser {
        match event {
            Event::Start(tag) => match tag {
                Tag::Strong => strong = true,
                Tag::Emphasis => emphasis = true,
                Tag::Strikethrough => strikethrough = true,
                Tag::Link { dest_url, .. } => {
                    link = Some(dest_url.into_string());
                }
                Tag::List(first_item) => {
                    if !spans.is_empty() {
                        push_block(
                            &mut stack,
                            &mut top_blocks,
                            MdBlock::Paragraph(std::mem::take(&mut spans)),
                        );
                    }
                    stack.push(Scope::List {
                        start: first_item,
                        bullets: Vec::new(),
                    });
                }
                Tag::Item => {
                    if let Some(Scope::List { bullets, .. }) = stack.last_mut() {
                        bullets.push(MdBullet::Point { items: Vec::new() });
                    }
                }
                Tag::BlockQuote(_) => {
                    if !spans.is_empty() {
                        push_block(
                            &mut stack,
                            &mut top_blocks,
                            MdBlock::Paragraph(std::mem::take(&mut spans)),
                        );
                    }
                    stack.push(Scope::Quote(Vec::new()));
                }
                Tag::CodeBlock(kind) => {
                    if !spans.is_empty() {
                        push_block(
                            &mut stack,
                            &mut top_blocks,
                            MdBlock::Paragraph(std::mem::take(&mut spans)),
                        );
                    }
                    let lang = match kind {
                        pulldown_cmark::CodeBlockKind::Fenced(l) => l.into_string(),
                        pulldown_cmark::CodeBlockKind::Indented => String::new(),
                    };
                    let token = lang.split(',').next().unwrap_or_default().trim().to_owned();
                    highlighter = Some(HighlightStream::new(&highlighter::Settings {
                        theme: HighlightTheme::Base16Ocean,
                        token,
                    }));
                    code_language = (!lang.trim().is_empty()).then_some(lang);
                    code_block = true;
                    code.clear();
                    code_lines.clear();
                }
                Tag::Table(alignment) => {
                    stack.push(Scope::Table {
                        headers: Vec::with_capacity(alignment.len()),
                        rows: Vec::new(),
                        current_cell: Vec::new(),
                        in_head: false,
                    });
                }
                Tag::TableHead => {
                    if let Some(Scope::Table { in_head, .. }) = stack.last_mut() {
                        *in_head = true;
                    }
                    strong = true;
                }
                Tag::TableRow => {
                    if let Some(Scope::Table { rows, .. }) = stack.last_mut() {
                        rows.push(Vec::new());
                    }
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(level) => {
                    push_block(
                        &mut stack,
                        &mut top_blocks,
                        MdBlock::Heading(level, std::mem::take(&mut spans)),
                    );
                }
                TagEnd::Strong => strong = false,
                TagEnd::Emphasis => emphasis = false,
                TagEnd::Strikethrough => strikethrough = false,
                TagEnd::Link => link = None,
                TagEnd::Paragraph | TagEnd::Item => {
                    if !spans.is_empty() {
                        push_block(
                            &mut stack,
                            &mut top_blocks,
                            MdBlock::Paragraph(std::mem::take(&mut spans)),
                        );
                    }
                }
                TagEnd::List(_) => {
                    if let Some(Scope::List { start, bullets }) = stack.pop() {
                        push_block(
                            &mut stack,
                            &mut top_blocks,
                            MdBlock::List { start, bullets },
                        );
                    }
                }
                TagEnd::BlockQuote(_) => {
                    if let Some(Scope::Quote(items)) = stack.pop() {
                        push_block(&mut stack, &mut top_blocks, MdBlock::Quote(items));
                    }
                }
                TagEnd::CodeBlock => {
                    code_block = false;
                    highlighter = None;
                    push_block(
                        &mut stack,
                        &mut top_blocks,
                        MdBlock::CodeBlock {
                            language: code_language.take(),
                            code: std::mem::take(&mut code),
                            lines: std::mem::take(&mut code_lines),
                        },
                    );
                }
                TagEnd::TableHead => {
                    strong = false;
                    if let Some(Scope::Table { in_head, .. }) = stack.last_mut() {
                        *in_head = false;
                    }
                }
                TagEnd::TableCell => {
                    if !spans.is_empty() {
                        push_block(
                            &mut stack,
                            &mut top_blocks,
                            MdBlock::Paragraph(std::mem::take(&mut spans)),
                        );
                    }
                    if let Some(Scope::Table {
                        headers,
                        rows,
                        current_cell,
                        in_head,
                    }) = stack.last_mut()
                    {
                        let cell = std::mem::take(current_cell);
                        if *in_head {
                            headers.push(cell);
                        } else if let Some(last_row) = rows.last_mut() {
                            last_row.push(cell);
                        }
                    }
                }
                TagEnd::Table => {
                    if let Some(Scope::Table { headers, rows, .. }) = stack.pop() {
                        push_block(&mut stack, &mut top_blocks, MdBlock::Table { headers, rows });
                    }
                }
                _ => {}
            },
            Event::Text(txt) => {
                if code_block {
                    code.push_str(&txt);
                    if let Some(hl) = &mut highlighter {
                        for line in txt.lines() {
                            let line_spans = hl
                                .highlight_line(line)
                                .into_iter()
                                .map(|(range, hl_style)| InlineSpan::Highlight {
                                    text: line[range].to_owned(),
                                    color: hl_style.color(),
                                    font: hl_style.font(),
                                })
                                .collect();
                            code_lines.push(line_spans);
                            hl.commit();
                        }
                    }
                } else {
                    spans.push(InlineSpan::Standard {
                        text: txt.into_string(),
                        strong,
                        emphasis,
                        strikethrough,
                        code: false,
                        math: false,
                        link: link.clone(),
                    });
                }
            }
            Event::Code(c) => {
                spans.push(InlineSpan::Standard {
                    text: c.into_string(),
                    strong,
                    emphasis,
                    strikethrough,
                    code: true,
                    math: false,
                    link: link.clone(),
                });
            }
            Event::InlineMath(math_src) => {
                spans.push(InlineSpan::Standard {
                    text: math_src.into_string(),
                    strong: false,
                    emphasis: false,
                    strikethrough: false,
                    code: false,
                    math: true,
                    link: link.clone(),
                });
            }
            Event::DisplayMath(math_src) => {
                if !spans.is_empty() {
                    push_block(
                        &mut stack,
                        &mut top_blocks,
                        MdBlock::Paragraph(std::mem::take(&mut spans)),
                    );
                }
                let raw = math_src.trim_matches(['\r', '\n']).to_owned();
                push_block(&mut stack, &mut top_blocks, MdBlock::DisplayMath(raw));
            }
            Event::SoftBreak => {
                spans.push(InlineSpan::Standard {
                    text: String::from(" "),
                    strong,
                    emphasis,
                    strikethrough,
                    code: false,
                    math: false,
                    link: link.clone(),
                });
            }
            Event::HardBreak => {
                spans.push(InlineSpan::Standard {
                    text: String::from("\n"),
                    strong,
                    emphasis,
                    strikethrough,
                    code: false,
                    math: false,
                    link: link.clone(),
                });
            }
            Event::Rule => {
                if !spans.is_empty() {
                    push_block(
                        &mut stack,
                        &mut top_blocks,
                        MdBlock::Paragraph(std::mem::take(&mut spans)),
                    );
                }
                push_block(&mut stack, &mut top_blocks, MdBlock::Rule);
            }
            Event::TaskListMarker(done) => {
                if let Some(Scope::List { bullets, .. }) = stack.last_mut() {
                    if let Some(last) = bullets.last_mut() {
                        if let MdBullet::Point { items } = last {
                            *last = MdBullet::Task {
                                items: std::mem::take(items),
                                done,
                            };
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if !spans.is_empty() {
        push_block(&mut stack, &mut top_blocks, MdBlock::Paragraph(spans));
    }
    if code_block && !code.is_empty() {
        push_block(
            &mut stack,
            &mut top_blocks,
            MdBlock::CodeBlock {
                language: code_language.take(),
                code,
                lines: code_lines,
            },
        );
    }

    top_blocks
}

fn to_rich_spans<'a>(
    spans: &'a [InlineSpan],
    base_font: Font,
) -> Vec<iced::widget::text::Span<'a, String, Font>> {
    spans
        .iter()
        .map(|item| match item {
            InlineSpan::Standard {
                text,
                strong,
                emphasis,
                strikethrough,
                code,
                math,
                link,
            } => {
                let s = span(text.as_str()).strikethrough(*strikethrough);
                let s = if *math {
                    s.font(FONT_MONO)
                        .color(Slate::MATH_INK)
                        .background(Slate::MATH_BG)
                        .border(border::width(1).color(Slate::MATH_LINE).rounded(0))
                        .padding([1, 4])
                } else if *code {
                    s.font(FONT_MONO)
                        .color(Slate::INK)
                        .background(Slate::SURFACE)
                        .border(border::width(1).color(Slate::LINE).rounded(0))
                        .padding([1, 5])
                } else if *strong || *emphasis {
                    s.font(Font {
                        weight: if *strong {
                            font::Weight::Bold
                        } else {
                            font::Weight::Normal
                        },
                        style: if *emphasis {
                            font::Style::Italic
                        } else {
                            font::Style::Normal
                        },
                        ..base_font
                    })
                } else {
                    s.font(base_font)
                };

                if let Some(url) = link {
                    s.color(Slate::ACCENT).link(url.clone())
                } else {
                    s
                }
            }
            InlineSpan::Highlight { text, color, font } => {
                span(text.as_str()).color_maybe(*color).font_maybe(*font)
            }
        })
        .collect()
}

fn render_blocks<'a>(
    blocks: &'a [MdBlock],
    spacing: f32,
    width: Length,
) -> Element<'a, MarkdownAction> {
    column(
        blocks
            .iter()
            .enumerate()
            .map(|(i, block)| render_block(block, i, spacing)),
    )
    .spacing(spacing)
    .width(width)
    .into()
}

fn render_block<'a>(
    block: &'a MdBlock,
    index: usize,
    spacing: f32,
) -> Element<'a, MarkdownAction> {
    match block {
        MdBlock::Heading(level, spans) => {
            let size = match level {
                HeadingLevel::H1 => 24.0,
                HeadingLevel::H2 => 20.0,
                HeadingLevel::H3 => 17.0,
                HeadingLevel::H4 => 15.0,
                _ => 15.0,
            };
            container(
                rich_text(to_rich_spans(spans, FONT_DISPLAY))
                    .on_link_click(MarkdownAction::LinkClicked)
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
        MdBlock::Paragraph(spans) => rich_text(to_rich_spans(spans, FONT_BODY))
            .font(FONT_BODY)
            .size(15)
            .line_height(1.7)
            .color(Slate::INK)
            .on_link_click(MarkdownAction::LinkClicked)
            .into(),
        MdBlock::DisplayMath(raw) => container(
            scrollable(
                text(raw.as_str())
                    .font(FONT_MONO)
                    .size(13)
                    .line_height(1.6)
                    .color(Slate::MATH_INK),
            )
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::default(),
            )),
        )
        .padding([10, 14])
        .width(Length::Fill)
        .style(math_block_box)
        .into(),
        MdBlock::CodeBlock {
            language,
            code,
            lines,
        } => {
            let lang_label = language
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("CODE")
                .to_uppercase();

            let header = row![
                text(lang_label)
                    .font(FONT_MONO)
                    .size(11)
                    .color(Slate::MUTED),
                space::horizontal(),
                button(text("COPY").font(FONT_MONO).size(10))
                    .padding([3, 8])
                    .style(ghost_button)
                    .on_press(MarkdownAction::CopyCode(code.clone())),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill);

            let code_col = column(lines.iter().map(|line| {
                rich_text(to_rich_spans(line, FONT_MONO))
                    .font(FONT_MONO)
                    .size(13)
                    .line_height(1.5)
                    .on_link_click(MarkdownAction::LinkClicked)
                    .into()
            }))
            .spacing(2);

            container(
                column![
                    header,
                    rule::horizontal(1),
                    scrollable(code_col).direction(scrollable::Direction::Horizontal(
                        scrollable::Scrollbar::default(),
                    )),
                ]
                .spacing(8),
            )
            .padding([10, 14])
            .width(Length::Fill)
            .style(code_block_box)
            .into()
        }
        MdBlock::List {
            start: None,
            bullets,
        } => column(bullets.iter().map(|bullet| {
            let marker: Element<'a, MarkdownAction> = match bullet {
                MdBullet::Point { .. } => text("•")
                    .font(FONT_BODY)
                    .size(15)
                    .line_height(1.7)
                    .color(Slate::MUTED)
                    .into(),
                MdBullet::Task { done, .. } => container(checkbox(*done).size(15))
                    .center_y(
                        iced::widget::text::LineHeight::Relative(1.7)
                            .to_absolute(iced::Pixels(15.0)),
                    )
                    .into(),
            };
            row![marker, render_blocks(bullet.items(), spacing * 0.6, Length::Fill)]
                .spacing(10)
                .align_y(Alignment::Start)
                .into()
        }))
        .spacing(spacing * 0.75)
        .padding([0.0, spacing])
        .into(),
        MdBlock::List {
            start: Some(start),
            bullets,
        } => {
            let max_num = (*start + bullets.len() as u64).max(1);
            let digits = (max_num as f32).log10().floor() + 1.0;
            let marker_width = 15.0 * (digits * 0.6 + 0.8);

            column(bullets.iter().enumerate().map(|(i, bullet)| {
                let marker = text(format!("{}.", i as u64 + *start))
                    .font(FONT_BODY)
                    .size(15)
                    .line_height(1.7)
                    .color(Slate::MUTED)
                    .align_x(Horizontal::Right)
                    .width(marker_width);

                row![marker, render_blocks(bullet.items(), spacing * 0.6, Length::Fill)]
                    .spacing(10)
                    .align_y(Alignment::Start)
                    .into()
            }))
            .spacing(spacing * 0.75)
            .into()
        }
        MdBlock::Quote(items) => row![
            rule::vertical(2).style(|_| rule::Style {
                color: Slate::LINE_STRONG,
                radius: 0.0.into(),
                fill_mode: rule::FillMode::Full,
                snap: true,
            }),
            render_blocks(items, spacing * 0.75, Length::Fill)
        ]
        .height(Length::Shrink)
        .spacing(12)
        .into(),
        MdBlock::Rule => rule::horizontal(1)
            .style(|_| rule::Style {
                color: Slate::LINE_STRONG,
                radius: 0.0.into(),
                fill_mode: rule::FillMode::Full,
                snap: true,
            })
            .into(),
        MdBlock::Table { headers, rows } => {
            let mut table_col = column![];
            if !headers.is_empty() {
                table_col = table_col.push(
                    row(headers
                        .iter()
                        .map(|cell| container(render_blocks(cell, 4.0, Length::Fill)).width(Length::Fill).into()))
                    .spacing(12),
                );
                table_col = table_col.push(rule::horizontal(1));
            }
            for r in rows {
                table_col = table_col.push(
                    row(r
                        .iter()
                        .map(|cell| container(render_blocks(cell, 4.0, Length::Fill)).width(Length::Fill).into()))
                    .spacing(12),
                );
            }
            table_col.spacing(8).into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{InlineSpan, MdBlock, parse_markdown};

    #[test]
    fn parses_stress_fixture_without_mangling_math_or_underscores() {
        let fixture = include_str!("../../../tests/fixtures/stress.md");
        let blocks = parse_markdown(fixture);

        // Heading with bold
        assert!(matches!(blocks.first(), Some(MdBlock::Heading(_, _))));

        // Display math block preserved untouched
        let has_display_math = blocks.iter().any(|b| match b {
            MdBlock::DisplayMath(src) => src.contains("m_1") && src.contains("\\sum_{i=1}^{n}"),
            _ => false,
        });
        assert!(has_display_math, "expected untouched DisplayMath block");

        // m_1 and m_2 outside code must NOT turn italic
        let has_upright_subscripts = blocks.iter().any(|b| match b {
            MdBlock::Paragraph(spans) => {
                let plain: String = spans
                    .iter()
                    .filter_map(|s| match s {
                        InlineSpan::Standard { text, emphasis, .. } if !emphasis => Some(text.as_str()),
                        _ => None,
                    })
                    .collect();
                plain.contains("m_1") && plain.contains("m_2")
            }
            _ => false,
        });
        assert!(
            has_upright_subscripts,
            "m_1 and m_2 outside code should stay upright (emphasis=false)"
        );

        // Rule present
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::Rule)));

        // Rust code block present
        assert!(blocks.iter().any(|b| matches!(
            b,
            MdBlock::CodeBlock { language: Some(lang), .. } if lang == "rust"
        )));
    }

    #[test]
    fn inline_and_display_math_do_not_break_lists() {
        let md = "- Item with $x_{i} + y_{j}$ inline\n\n  $$a_1^2 + b_2^2 = c^2$$\n\n- Next item";
        let blocks = parse_markdown(md);
        assert_eq!(blocks.len(), 1);
        match &blocks[0] {
            MdBlock::List { bullets, .. } => {
                assert_eq!(bullets.len(), 2);
                assert!(bullets[0]
                    .items()
                    .iter()
                    .any(|b| matches!(b, MdBlock::DisplayMath(s) if s == "a_1^2 + b_2^2 = c^2")));
            }
            other => panic!("expected list, got {other:?}"),
        }
    }
}
