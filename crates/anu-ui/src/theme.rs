//! Slate visual design tokens and widget styles.
//!
//! Zero border-radius everywhere, zero shadows, hairline framing, and embedded
//! typography (`Unbounded`, `Inter`, `JetBrains Mono`).

use iced::border;
use iced::font::{Family, Weight};
use iced::widget::{button, container, scrollable, text_editor, text_input};
use iced::{Background, Border, Color, Font, Shadow, Theme};

pub const INTER_BYTES: &[u8] = include_bytes!("../../../assets/fonts/Inter.ttf");
pub const UNBOUNDED_BYTES: &[u8] = include_bytes!("../../../assets/fonts/Unbounded.ttf");
pub const JETBRAINS_MONO_BYTES: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono.ttf");

pub const FONT_BODY: Font = Font {
    family: Family::Name("Inter"),
    weight: Weight::Normal,
    ..Font::DEFAULT
};

pub const FONT_DISPLAY: Font = Font {
    family: Family::Name("Unbounded"),
    weight: Weight::Bold,
    ..Font::DEFAULT
};

pub const FONT_MONO: Font = Font {
    family: Family::Name("JetBrains Mono"),
    weight: Weight::Normal,
    ..Font::DEFAULT
};

pub const FONT_MONO_BOLD: Font = Font {
    family: Family::Name("JetBrains Mono"),
    weight: Weight::Bold,
    ..Font::DEFAULT
};

pub struct Slate;

impl Slate {
    pub const BG: Color = Color::from_rgb(0x13 as f32 / 255.0, 0x13 as f32 / 255.0, 0x16 as f32 / 255.0);
    pub const SUNKEN: Color = Color::from_rgb(0x0a as f32 / 255.0, 0x0a as f32 / 255.0, 0x0b as f32 / 255.0);
    pub const PANEL: Color = Color::from_rgb(0x16 as f32 / 255.0, 0x16 as f32 / 255.0, 0x1a as f32 / 255.0);
    pub const SURFACE: Color = Color::from_rgb(0x1d as f32 / 255.0, 0x1d as f32 / 255.0, 0x20 as f32 / 255.0);
    pub const HOVER: Color = Color::from_rgb(0x1f as f32 / 255.0, 0x1f as f32 / 255.0, 0x23 as f32 / 255.0);

    pub const LINE: Color = Color::from_rgba(1.0, 1.0, 1.0, 0.09);
    pub const LINE_STRONG: Color = Color::from_rgba(1.0, 1.0, 1.0, 0.22);

    pub const INK: Color = Color::WHITE;
    pub const MUTED: Color = Color::from_rgb(0xa1 as f32 / 255.0, 0xa1 as f32 / 255.0, 0xaa as f32 / 255.0);
    pub const FAINT: Color = Color::from_rgb(0x71 as f32 / 255.0, 0x71 as f32 / 255.0, 0x7a as f32 / 255.0);
    pub const ACCENT: Color = Color::from_rgb(0x7b as f32 / 255.0, 0x9c as f32 / 255.0, 0xf5 as f32 / 255.0);
    pub const SELECTION: Color = Color::from_rgba(0x7b as f32 / 255.0, 0x9c as f32 / 255.0, 0xf5 as f32 / 255.0, 0.28);

    pub const MATH_BG: Color = Color::from_rgba(0x7b as f32 / 255.0, 0x9c as f32 / 255.0, 0xf5 as f32 / 255.0, 0.08);
    pub const MATH_LINE: Color = Color::from_rgba(0x7b as f32 / 255.0, 0x9c as f32 / 255.0, 0xf5 as f32 / 255.0, 0.22);
    pub const MATH_INK: Color = Color::from_rgb(0xc6 as f32 / 255.0, 0xd7 as f32 / 255.0, 0xff as f32 / 255.0);

    pub const WARN_BG: Color = Color::from_rgba(0xf5 as f32 / 255.0, 0x9e as f32 / 255.0, 0x0b as f32 / 255.0, 0.07);
    pub const WARN_LINE: Color = Color::from_rgba(0xf5 as f32 / 255.0, 0x9e as f32 / 255.0, 0x0b as f32 / 255.0, 0.25);
    pub const WARN_INK: Color = Color::from_rgb(0xfb as f32 / 255.0, 0xbf as f32 / 255.0, 0x24 as f32 / 255.0);
}

pub fn slate_theme() -> Theme {
    Theme::custom(
        String::from("Anu Slate"),
        iced::theme::Palette {
            background: Slate::BG,
            text: Slate::INK,
            primary: Slate::ACCENT,
            success: Slate::ACCENT,
            warning: Slate::WARN_INK,
            danger: Color::from_rgb(0xef as f32 / 255.0, 0x44 as f32 / 255.0, 0x44 as f32 / 255.0),
        },
    )
}

pub fn root_bg(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Slate::BG)),
        text_color: Some(Slate::INK),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn header_bar(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Slate::SUNKEN)),
        text_color: Some(Slate::INK),
        border: border::width(0),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn hairline_panel(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Slate::PANEL)),
        text_color: Some(Slate::INK),
        border: Border {
            color: Slate::LINE,
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn user_bubble(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Slate::SURFACE)),
        text_color: Some(Slate::INK),
        border: Border {
            color: Slate::LINE,
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn code_block_box(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Slate::SUNKEN)),
        text_color: Some(Slate::INK),
        border: Border {
            color: Slate::LINE,
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn math_block_box(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Slate::MATH_BG)),
        text_color: Some(Slate::MATH_INK),
        border: Border {
            color: Slate::MATH_LINE,
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn warn_panel(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Slate::WARN_BG)),
        text_color: Some(Slate::WARN_INK),
        border: Border {
            color: Slate::WARN_LINE,
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn hairline_rule(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Slate::LINE)),
        ..Default::default()
    }
}

pub fn primary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgb(0.9, 0.9, 0.92),
        button::Status::Pressed => Color::from_rgb(0.82, 0.82, 0.85),
        button::Status::Disabled => Slate::SURFACE,
        button::Status::Active => Slate::INK,
    };
    let text_color = match status {
        button::Status::Disabled => Slate::FAINT,
        _ => Color::BLACK,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn secondary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let is_disabled = matches!(status, button::Status::Disabled);
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => Slate::HOVER,
        _ => Color::TRANSPARENT,
    };
    let border_color = match status {
        button::Status::Hovered | button::Status::Pressed => Slate::LINE_STRONG,
        _ => Slate::LINE,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: if is_disabled { Slate::FAINT } else { Slate::INK },
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn active_tab_button(_theme: &Theme, _status: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(Slate::INK)),
        text_color: Color::BLACK,
        border: Border {
            color: Slate::INK,
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn ghost_button(_theme: &Theme, status: button::Status) -> button::Style {
    let text_color = match status {
        button::Status::Hovered | button::Status::Pressed => Slate::INK,
        _ => Slate::MUTED,
    };
    button::Style {
        background: Some(Background::Color(match status {
            button::Status::Hovered => Slate::HOVER,
            _ => Color::TRANSPARENT,
        })),
        text_color,
        border: Border {
            color: Slate::LINE,
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn slate_input(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => Slate::LINE_STRONG,
        text_input::Status::Hovered => Slate::LINE_STRONG,
        _ => Slate::LINE,
    };
    text_input::Style {
        background: Background::Color(Slate::SUNKEN),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 0.0.into(),
        },
        icon: Slate::MUTED,
        placeholder: Slate::FAINT,
        value: Slate::INK,
        selection: Slate::SELECTION,
    }
}

pub fn composer_editor(_theme: &Theme, _status: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        placeholder: Slate::FAINT,
        value: Slate::INK,
        selection: Slate::SELECTION,
    }
}

pub fn selectable_reply_editor(_theme: &Theme, _status: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: Background::Color(Slate::BG),
        border: Border::default(),
        placeholder: Slate::FAINT,
        value: Slate::INK,
        selection: Slate::SELECTION,
    }
}

pub fn selectable_user_editor(_theme: &Theme, _status: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: Background::Color(Slate::SURFACE),
        border: Border::default(),
        placeholder: Slate::FAINT,
        value: Slate::INK,
        selection: Slate::SELECTION,
    }
}

pub fn slate_scrollable(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let mut style = scrollable::default(theme, status);
    style.vertical_rail.background = Some(Background::Color(Color::TRANSPARENT));
    style.vertical_rail.border = Border::default();
    style.vertical_rail.scroller.background = Background::Color(Slate::LINE_STRONG);
    style.vertical_rail.scroller.border = Border::default();
    style.horizontal_rail.scroller.background = Background::Color(Slate::LINE_STRONG);
    style.horizontal_rail.scroller.border = Border::default();
    style
}

pub fn sidebar_bg(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Slate::SUNKEN)),
        text_color: Some(Slate::INK),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn conv_item_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let bg = if active {
            Slate::SURFACE
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            Slate::HOVER
        } else {
            Color::TRANSPARENT
        };
        let border_color = if active {
            Slate::LINE_STRONG
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active { Slate::INK } else { Slate::MUTED },
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 0.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

