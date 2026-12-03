//! Studio chrome styling: follows the active desktop session theme so Studio's
//! own controls stay stable while the Preview pane renders the draft theme in
//! complete isolation.

use fellowship_theme::{Colours, Rgb};
use iced::widget::{button, container, text};
use iced::{Background, Border, Color, Theme, theme::Palette};

pub fn c(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb.0, rgb.1, rgb.2)
}

pub fn colours() -> Colours {
    fellowship_theme::colours()
}

pub fn app_theme() -> Theme {
    let p = colours();
    Theme::custom(
        fellowship_theme::current().0.name.clone(),
        Palette {
            background: c(p.bg),
            text: c(p.text),
            primary: c(p.accent),
            success: c(p.good),
            warning: c(p.warning),
            danger: c(p.bad),
        },
    )
}

pub fn root_bg(_: &Theme) -> container::Style {
    let p = colours();
    container::Style {
        background: Some(Background::Color(c(p.bg))),
        text_color: Some(c(p.text)),
        ..Default::default()
    }
}

pub fn topbar(_: &Theme) -> container::Style {
    let p = colours();
    container::Style {
        background: Some(Background::Color(c(p.surface))),
        text_color: Some(c(p.text)),
        border: Border { color: c(p.border), width: 1.0, radius: 0.0.into() },
        ..Default::default()
    }
}

pub fn pane(_: &Theme) -> container::Style {
    let p = colours();
    container::Style {
        background: Some(Background::Color(c(p.surface))),
        text_color: Some(c(p.text)),
        border: Border { color: c(p.border), width: 1.0, radius: 10.0.into() },
        ..Default::default()
    }
}

pub fn sunken(_: &Theme) -> container::Style {
    let p = colours();
    container::Style {
        background: Some(Background::Color(c(p.surface_sunk))),
        text_color: Some(c(p.text)),
        border: Border { color: c(p.border), width: 1.0, radius: 8.0.into() },
        ..Default::default()
    }
}

pub fn banner(tone: BannerTone) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let p = colours();
        let border_col = match tone {
            BannerTone::Info => p.accent,
            BannerTone::Good => p.good,
            BannerTone::Warning => p.warning,
            BannerTone::Bad => p.bad,
        };
        container::Style {
            background: Some(Background::Color(c(p.raised))),
            text_color: Some(c(p.text)),
            border: Border { color: c(border_col), width: 1.5, radius: 8.0.into() },
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerTone {
    Info,
    Good,
    Warning,
    Bad,
}

pub fn swatch_box(rgb: Rgb, selected: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let p = colours();
        container::Style {
            background: Some(Background::Color(c(rgb))),
            border: Border {
                color: if selected { c(p.accent) } else { c(p.border) },
                width: if selected { 2.5 } else { 1.0 },
                radius: 6.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn primary_button(_: &Theme, status: button::Status) -> button::Style {
    let p = colours();
    let bg = match status {
        button::Status::Disabled => c(p.raised),
        button::Status::Hovered | button::Status::Pressed => c(p.accent.mix(p.text, 0.12)),
        button::Status::Active => c(p.accent),
    };
    let fg = match status {
        button::Status::Disabled => c(p.muted),
        _ => c(p.accent_text),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: Border { color: bg, width: 1.0, radius: 7.0.into() },
        ..Default::default()
    }
}

pub fn secondary_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let p = colours();
        let bg = if active {
            c(p.accent)
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => c(p.raised),
                button::Status::Active | button::Status::Disabled => c(p.surface_sunk),
            }
        };
        let fg = if active {
            c(p.accent_text)
        } else if matches!(status, button::Status::Disabled) {
            c(p.muted)
        } else {
            c(p.text)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: if active { c(p.accent) } else { c(p.border) },
                width: 1.0,
                radius: 7.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn danger_button(_: &Theme, status: button::Status) -> button::Style {
    let p = colours();
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => c(p.bad),
        _ => c(p.surface_sunk),
    };
    let fg = match status {
        button::Status::Hovered | button::Status::Pressed => c(p.bg),
        _ => c(p.bad),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: Border { color: c(p.bad), width: 1.0, radius: 7.0.into() },
        ..Default::default()
    }
}

pub fn muted_text(_: &Theme) -> text::Style {
    text::Style { color: Some(c(colours().muted)) }
}

pub fn good_text(_: &Theme) -> text::Style {
    text::Style { color: Some(c(colours().good)) }
}

pub fn warning_text(_: &Theme) -> text::Style {
    text::Style { color: Some(c(colours().warning)) }
}

pub fn bad_text(_: &Theme) -> text::Style {
    text::Style { color: Some(c(colours().bad)) }
}
