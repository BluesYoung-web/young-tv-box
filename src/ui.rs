//! Shared desktop controls: fixed-height pills and buttons, sidebar rows and
//! search input, so font fallback and emoji never change control heights.

use nsh_base::{input, theme};
use nsh_core::prelude::*;

pub const PILL_H: f32 = 34.0;
pub const CONTROL_H: f32 = 40.0;
pub const SIDEBAR_W: f32 = 232.0;
pub const ROW_H: f32 = 40.0;

/// Fixed 34px pill. `label` supplies the visible text and the accessible name.
pub fn pill<F, S>(label: F, selected: S, on_press: impl Fn() + 'static) -> impl IntoElement
where
    F: Fn() -> String + Copy + 'static,
    S: Fn() -> bool + Copy + 'static,
{
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_none()
        .whitespace_nowrap()
        .h(px(PILL_H))
        .px_3()
        .rounded(px(999.0))
        .bg(move || {
            if selected() {
                theme().primary
            } else {
                theme().secondary
            }
        })
        .on_press(on_press)
        .label(label)
        .child(
            text(label)
                .text_size(px(13.0))
                .line_height(px(18.0))
                .whitespace_nowrap()
                .truncate()
                .max_w(px(176.0))
                .text_color(move || {
                    if selected() {
                        theme().primary_foreground
                    } else {
                        theme().secondary_foreground
                    }
                }),
        )
}

/// Same fixed 34px pill in the muted palette (e.g. unavailable mode).
pub fn pill_dim<F>(label: F, on_press: impl Fn() + 'static) -> impl IntoElement
where
    F: Fn() -> String + Copy + 'static,
{
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_none()
        .whitespace_nowrap()
        .h(px(PILL_H))
        .px_3()
        .rounded(px(999.0))
        .bg(move || theme().muted)
        .hover(|s| s.bg(theme().accent))
        .on_press(on_press)
        .label(label)
        .child(
            text(label)
                .text_size(px(13.0))
                .line_height(px(18.0))
                .whitespace_nowrap()
                .truncate()
                .max_w(px(176.0))
                .text_color(move || theme().muted_foreground),
        )
}

/// Small badge sharing the pill look with a fixed 24px height.
pub fn badge<F>(label: F) -> impl IntoElement
where
    F: Fn() -> String + Copy + 'static,
{
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_none()
        .whitespace_nowrap()
        .h(px(24.0))
        .px_2()
        .rounded(px(999.0))
        .bg(move || theme().secondary)
        .label(label)
        .child(
            text(label)
                .text_size(px(12.0))
                .line_height(px(18.0))
                .whitespace_nowrap()
                .truncate()
                .text_color(move || theme().secondary_foreground),
        )
}

/// Primary action button: 40px tall, 10px radius, 14px label.
pub fn primary_button(label: &'static str, on_tap: impl Fn() + 'static) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_none()
        .whitespace_nowrap()
        .h(px(CONTROL_H))
        .px_4()
        .rounded(px(10.0))
        .bg(move || theme().primary)
        .hover(|s| s.bg(theme().primary.opacity(0.9)))
        .on_press(on_tap)
        .label(label)
        .child(
            text(label)
                .text_size(px(14.0))
                .line_height(px(22.0))
                .whitespace_nowrap()
                .text_color(move || theme().primary_foreground),
        )
}

/// Secondary action button: 40px tall, 10px radius, 14px label.
pub fn secondary_button(label: &'static str, on_tap: impl Fn() + 'static) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_none()
        .whitespace_nowrap()
        .h(px(CONTROL_H))
        .px_4()
        .rounded(px(10.0))
        .bg(move || theme().secondary)
        .hover(|s| s.bg(theme().accent))
        .on_press(on_tap)
        .label(label)
        .child(
            text(label)
                .text_size(px(14.0))
                .line_height(px(22.0))
                .whitespace_nowrap()
                .text_color(move || theme().secondary_foreground),
        )
}

/// Sidebar navigation / site row: fixed 40px height, single-line truncated.
pub fn sidebar_item<F, S>(label: F, selected: S, on_press: impl Fn() + 'static) -> impl IntoElement
where
    F: Fn() -> String + Copy + 'static,
    S: Fn() -> bool + Copy + 'static,
{
    view()
        .flex_row()
        .items_center()
        .flex_none()
        .whitespace_nowrap()
        .h(px(ROW_H))
        .px_2()
        .rounded(px(8.0))
        .bg(move || {
            if selected() {
                theme().sidebar_accent
            } else {
                theme().sidebar
            }
        })
        .hover(|s| s.bg(theme().sidebar_accent))
        .on_press(on_press)
        .label(label)
        .child(
            text(label)
                .text_size(px(13.0))
                .line_height(px(18.0))
                .whitespace_nowrap()
                .truncate()
                .text_color(move || {
                    if selected() {
                        theme().primary
                    } else {
                        theme().sidebar_foreground
                    }
                }),
        )
}

/// Search input: fixed 44px height, theme input border, 14px text.
pub fn search_input<V, O, S>(
    value: V,
    placeholder: &'static str,
    on_change: O,
    on_submit: S,
) -> impl IntoElement
where
    V: Fn() -> String + Copy + 'static,
    O: Fn(&str) + 'static,
    S: Fn(&str) + 'static,
{
    input()
        .w_full()
        .h(px(44.0))
        .px_3()
        .rounded(px(10.0))
        .border_1()
        .border_color(move || theme().input)
        .bg(move || theme().muted)
        .text_size(px(14.0))
        .text_color(move || theme().foreground)
        .value(value)
        .placeholder(placeholder)
        .on_change(on_change)
        .on_submit(on_submit)
}

/// Muted section/field label at the 12px minimum.
pub fn section_label(label: &'static str) -> impl IntoElement {
    text(label)
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(move || theme().muted_foreground)
}
