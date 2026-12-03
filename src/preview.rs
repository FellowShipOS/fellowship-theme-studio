//! Isolated live theme preview pane.
//!
//! Every colour painted in this module comes exclusively from the draft
//! `Colours` passed in — never from `fellowship_theme::colours()` — so preview
//! edits stay completely isolated from the active desktop appearance.

use std::path::Path;

use fellowship_theme::{Colours, Mode, Rgb, Theme as FellowshipTheme};
use iced::widget::{column, container, image, row, space, stack, text};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length};

use fellowship_theme_studio::PreviewMode;

fn c(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb.0, rgb.1, rgb.2)
}

fn box_style(bg: Rgb, fg: Rgb, border: Rgb, width: f32, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(c(bg))),
        text_color: Some(c(fg)),
        border: Border { color: c(border), width, radius: radius.into() },
        ..Default::default()
    }
}

/// Render Light, Dark, or Both isolated theme previews for `theme` using disk
/// wallpaper paths.
pub fn view<'a, M: 'a>(
    theme: &FellowshipTheme,
    preview_mode: PreviewMode,
    dark_wall: Option<&Path>,
    light_wall: Option<&Path>,
) -> Element<'a, M> {
    let dark = dark_wall
        .filter(|p| p.is_file())
        .map(image::Handle::from_path);
    let light = light_wall
        .filter(|p| p.is_file())
        .map(image::Handle::from_path);
    view_handles(theme, preview_mode, dark, light)
}

/// Render Light, Dark, or Both isolated theme previews from prebuilt image
/// handles (used for both disk wallpapers and in-memory `.fellowship-theme`
/// import previews before installation).
pub fn view_handles<'a, M: 'a>(
    theme: &FellowshipTheme,
    preview_mode: PreviewMode,
    dark_wall: Option<image::Handle>,
    light_wall: Option<image::Handle>,
) -> Element<'a, M> {
    match preview_mode {
        PreviewMode::Dark => mode_scene(theme, Mode::Dark, dark_wall),
        PreviewMode::Light => mode_scene(theme, Mode::Light, light_wall),
        PreviewMode::Both => column![
            mode_scene(theme, Mode::Dark, dark_wall),
            mode_scene(theme, Mode::Light, light_wall),
        ]
        .spacing(16)
        .into(),
    }
}

fn mode_scene<'a, M: 'a>(
    theme: &FellowshipTheme,
    mode: Mode,
    wallpaper: Option<image::Handle>,
) -> Element<'a, M> {
    let p = theme.colours(mode);
    let label = match mode {
        Mode::Dark => "Dark mode preview",
        Mode::Light => "Light mode preview",
    };

    // 1. Mini desktop canvas: wallpaper (or solid desktop colour) + top bar + window + notification + dock.
    let topbar = container(
        row![
            container(text("Apps").size(11.0))
                .padding([2, 8])
                .style(move |_| box_style(p.bar_hover, p.bar_text, p.bar_border, 1.0, 5.0)),
            space::horizontal(),
            text("Wed 18:40")
                .size(11.0)
                .style(move |_| iced::widget::text::Style { color: Some(c(p.bar_text)) }),
            space::horizontal(),
            row![
                text("Wi-Fi")
                    .size(10.0)
                    .style(move |_| iced::widget::text::Style { color: Some(c(p.bar_muted)) }),
                container(text("92%").size(10.0))
                    .padding([1, 5])
                    .style(move |_| box_style(p.bar_pressed, p.bar_accent, p.bar_border, 1.0, 4.0)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([5, 10])
    .width(Length::Fill)
    .style(move |_| box_style(p.bar, p.bar_text, p.bar_border, 1.0, 0.0));

    // Sample Fellowship window (sidebar + main area + raised card + buttons + menu + status).
    let sidebar = container(
        column![
            container(text("Overview").size(11.0))
                .padding([4, 8])
                .width(Length::Fill)
                .style(move |_| box_style(p.accent, p.accent_text, p.accent, 0.0, 5.0)),
            container(text("Documents").size(11.0))
                .padding([4, 8])
                .width(Length::Fill)
                .style(move |_| box_style(p.surface_sunk, p.text, p.surface_sunk, 0.0, 5.0)),
            container(text("Archive").size(11.0))
                .padding([4, 8])
                .width(Length::Fill)
                .style(move |_| box_style(p.surface_sunk, p.muted, p.surface_sunk, 0.0, 5.0)),
        ]
        .spacing(4),
    )
    .padding(8)
    .width(104)
    .style(move |_| box_style(p.surface_sunk, p.text, p.border, 1.0, 6.0));

    let badges = row![
        verdict_pill("Healthy", p.good, p.surface),
        verdict_pill("Notice", p.warning, p.surface),
        verdict_pill("Failed", p.bad, p.surface),
    ]
    .spacing(6)
    .wrap();

    let buttons = row![
        container(text("Primary").size(11.0))
            .padding([4, 10])
            .style(move |_| box_style(p.accent, p.accent_text, p.accent, 1.0, 6.0)),
        container(text("Secondary").size(11.0))
            .padding([4, 10])
            .style(move |_| box_style(p.raised, p.text, p.border, 1.0, 6.0)),
    ]
    .spacing(8);

    let menu_popover = container(
        column![
            text("Menu")
                .size(10.0)
                .style(move |_| iced::widget::text::Style { color: Some(c(p.muted)) }),
            container(text("Rename…").size(11.0))
                .padding([2, 6])
                .width(Length::Fill)
                .style(move |_| box_style(p.accent, p.accent_text, p.accent, 0.0, 4.0)),
            text("Duplicate")
                .size(11.0)
                .style(move |_| iced::widget::text::Style { color: Some(c(p.text)) }),
        ]
        .spacing(3),
    )
    .padding(6)
    .width(96)
    .style(move |_| box_style(p.surface, p.text, p.border, 1.0, 6.0));

    let content = column![
        text(format!("{} — Fellowship App", theme.name))
            .size(13.0)
            .style(move |_| iced::widget::text::Style { color: Some(c(p.text)) }),
        text("Body copy and muted helper text checked against panel and window.")
            .size(11.0)
            .style(move |_| iced::widget::text::Style { color: Some(c(p.muted)) }),
        container(
            column![
                text("Raised card").size(11.0),
                badges,
            ]
            .spacing(6),
        )
        .padding(8)
        .width(Length::Fill)
        .style(move |_| box_style(p.raised, p.text, p.border, 1.0, 6.0)),
        row![buttons, space::horizontal(), menu_popover]
            .spacing(8)
            .align_y(Alignment::Start),
    ]
    .spacing(8)
    .width(Length::Fill);

    let titlebar = container(
        row![
            text("Fellowship Window").size(11.0),
            space::horizontal(),
            container(space().width(8).height(8))
                .style(move |_| box_style(p.muted, p.muted, p.muted, 0.0, 4.0)),
            container(space().width(8).height(8))
                .style(move |_| box_style(p.accent, p.accent, p.accent, 0.0, 4.0)),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([5, 10])
    .width(Length::Fill)
    .style(move |_| box_style(p.surface_sunk, p.text, p.border, 1.0, 0.0));

    let window_card = container(
        column![
            titlebar,
            container(row![sidebar, content].spacing(10))
                .padding(10)
                .width(Length::Fill)
                .style(move |_| box_style(p.bg, p.text, p.bg, 0.0, 0.0)),
        ],
    )
    .width(Length::Fill)
    .clip(true)
    .style(move |_| box_style(p.surface, p.text, p.border, 1.0, 8.0));

    // Notification toast.
    let notification = container(
        row![
            container(space().width(4).height(26))
                .style(move |_| box_style(p.accent, p.accent, p.accent, 0.0, 2.0)),
            column![
                text("Notification").size(11.0),
                text("Theme preview updates stay inside Studio until Apply.")
                    .size(10.0)
                    .style(move |_| iced::widget::text::Style { color: Some(c(p.muted)) }),
            ]
            .spacing(2),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .width(Length::Fill)
    .style(move |_| box_style(p.surface, p.text, p.border, 1.0, 8.0));

    // Dock with app icon tiles.
    let dock = container(
        row![
            dock_tile("F", p, true),
            dock_tile("S", p, false),
            dock_tile("T", p, false),
            dock_tile("W", p, false),
        ]
        .spacing(6),
    )
    .padding([5, 10])
    .style(move |_| box_style(p.bar, p.bar_text, p.bar_border, 1.0, 10.0));

    let desktop_foreground = column![
        topbar,
        container(
            column![
                window_card,
                notification,
                container(dock).center_x(Length::Fill),
            ]
            .spacing(10),
        )
        .padding(12)
        .width(Length::Fill),
    ]
    .width(Length::Fill);

    let desktop_scene: Element<'a, M> = if let Some(handle) = wallpaper {
        stack![
            image(handle)
                .content_fit(ContentFit::Cover)
                .width(Length::Fill)
                .height(Length::Fill),
            desktop_foreground,
        ]
        .width(Length::Fill)
        .into()
    } else {
        container(desktop_foreground)
            .width(Length::Fill)
            .style(move |_| box_style(p.desktop, p.text, p.border, 0.0, 0.0))
            .into()
    };

    // 2. GTK & Qt toolkit mapping card (clearly distinguished from Fellowship native samples).
    let toolkit_card = container(
        column![
            row![
                text("GTK & Qt toolkit mapping").size(12.0),
                space::horizontal(),
                text(match mode {
                    Mode::Dark => "color-scheme: dark",
                    Mode::Light => "color-scheme: light",
                })
                .size(10.0)
                .style(move |_| iced::widget::text::Style { color: Some(c(p.muted)) }),
            ]
            .align_y(Alignment::Center),
            row![
                toolkit_chip("Window", p.surface, p.text, p.border),
                toolkit_chip("View", p.bg, p.text, p.border),
                toolkit_chip("Button", p.raised, p.text, p.border),
                toolkit_chip("Selection", p.accent, p.accent_text, p.accent),
            ]
            .spacing(6)
            .wrap(),
            text("Plain GTK 3/4 and Qt/KDE apps follow these mapped roles. Apps that style themselves (libadwaita, custom editor schemes) may adopt only light/dark mode or part of the palette.")
                .size(10.0)
                .style(move |_| iced::widget::text::Style { color: Some(c(p.muted)) }),
        ]
        .spacing(6),
    )
    .padding(10)
    .width(Length::Fill)
    .style(move |_| box_style(p.surface, p.text, p.border, 1.0, 8.0));

    column![
        text(label).size(13.0),
        container(desktop_scene)
            .width(Length::Fill)
            .clip(true)
            .style(move |_| box_style(p.desktop, p.text, p.border, 1.0, 10.0)),
        toolkit_card,
    ]
    .spacing(8)
    .into()
}

fn verdict_pill<'a, M: 'a>(label: &'a str, colour: Rgb, surface: Rgb) -> Element<'a, M> {
    container(
        text(label)
            .size(10.0)
            .style(move |_| iced::widget::text::Style { color: Some(c(colour)) }),
    )
    .padding([2, 7])
    .style(move |_| box_style(surface, colour, colour, 1.0, 99.0))
    .into()
}

fn dock_tile<'a, M: 'a>(glyph: &'a str, p: Colours, active: bool) -> Element<'a, M> {
    let border = if active { p.bar_accent } else { p.bar_border };
    let bg = if active { p.tile_top } else { p.tile_bottom };
    container(text(glyph).size(11.0))
        .width(24)
        .height(24)
        .center_x(24)
        .center_y(24)
        .style(move |_| box_style(bg, p.bar_text, border, 1.2, 6.0))
        .into()
}

fn toolkit_chip<'a, M: 'a>(
    label: &'a str,
    bg: Rgb,
    fg: Rgb,
    border: Rgb,
) -> Element<'a, M> {
    container(text(label).size(10.0))
        .padding([3, 8])
        .style(move |_| box_style(bg, fg, border, 1.0, 5.0))
        .into()
}
