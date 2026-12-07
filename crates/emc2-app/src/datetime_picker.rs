use chrono::{Datelike, NaiveDate, NaiveTime, TimeZone, Timelike};
use rune::{Align, Color, El, Key, ScrollSpec, Side, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit};

use crate::icons;
use crate::state::{AppState, DateTimePickerKind, DateTimePickerState, DateTimePickerTarget};
use crate::theme::Emc2Theme;

/// Browser-native time controls follow the operating-system locale, which uses
/// a 12-hour clock in a small set of locales (en-US, en-PH, en-CA informal,
/// ar-SA and a few others). There is no portable Rust locale-time-format query,
/// so detection inspects the standard POSIX locale variables for the known
/// 12-hour territories; everywhere else keeps the 24-hour column.
pub(crate) fn uses_12h_clock() -> bool {
    let locale = ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default()
        .to_ascii_lowercase();
    const TWELVE_HOUR: [&str; 8] = [
        "en_us", "en_ph", "en_ca", "ar_sa", "es_mx", "es_us", "en_in", "en_au",
    ];
    TWELVE_HOUR.iter().any(|tag| locale.starts_with(tag))
}

fn hour_label(hour: u32, twelve_hour: bool) -> String {
    if !twelve_hour {
        return format!("{hour:02}");
    }
    let meridiem = if hour < 12 { "AM" } else { "PM" };
    let display = match hour % 12 {
        0 => 12,
        rest => rest,
    };
    format!("{display} {meridiem}")
}

pub fn button(target: DateTimePickerTarget, anchor_key: impl Into<String>, kit: &Kit) -> El {
    button_enabled(target, anchor_key, kit, true)
}

pub fn button_enabled(
    target: DateTimePickerTarget,
    anchor_key: impl Into<String>,
    kit: &Kit,
    enabled: bool,
) -> El {
    let anchor_key = anchor_key.into();
    let date = matches!(
        target.kind(),
        DateTimePickerKind::Date | DateTimePickerKind::DateTime | DateTimePickerKind::DateTimeSpace
    );
    let icon = if date {
        &icons::CALENDAR
    } else {
        &icons::CLOCK
    };
    let label = if date { "Choose date" } else { "Choose time" };
    let key = format!("{anchor_key}-picker-button");
    IconButton::new(icon)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .label(label)
        .on_press(move |s: &mut AppState| {
            s.toggle_datetime_picker(target, anchor_key.clone());
        })
        .build(kit)
        .key(key)
        .disabled(!enabled)
        .opacity(if enabled { 1.0 } else { 0.45 })
}

fn value_parts(
    target: DateTimePickerTarget,
    value: &str,
) -> (Option<NaiveDate>, Option<NaiveTime>) {
    match target.kind() {
        DateTimePickerKind::Date => (NaiveDate::parse_from_str(value, "%Y-%m-%d").ok(), None),
        DateTimePickerKind::Time => (None, NaiveTime::parse_from_str(value, "%H:%M").ok()),
        DateTimePickerKind::DateTime | DateTimePickerKind::DateTimeSpace => {
            let separator = if target.kind() == DateTimePickerKind::DateTime {
                'T'
            } else {
                ' '
            };
            let mut parts = value.splitn(2, separator);
            (
                parts
                    .next()
                    .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()),
                parts
                    .next()
                    .and_then(|time| NaiveTime::parse_from_str(time, "%H:%M").ok()),
            )
        }
    }
}

fn day_cell(
    date: NaiveDate,
    month: NaiveDate,
    marked: (Option<NaiveDate>, Option<NaiveDate>),
    today: NaiveDate,
    allowed: bool,
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    let in_month = date.month() == month.month() && date.year() == month.year();
    let (selected, focused) = marked;
    let is_selected = selected == Some(date);
    let is_today = date == today;
    let ink = if is_selected {
        theme.primary_ink
    } else if !in_month || !allowed {
        theme.disabled_ink
    } else if is_today {
        theme.accent
    } else {
        theme.text
    };
    let fill = if is_selected {
        theme.accent
    } else if is_today {
        theme.accent_soft
    } else {
        Color::TRANSPARENT
    };
    let label = date.day().to_string();
    let key = format!("picker-day-{}", date.format("%Y-%m-%d"));
    let mut cell = row()
        .key(key)
        .size(30.0, 28.0)
        .center()
        .radius(14.0)
        .fill(fill)
        .hover(if allowed {
            theme.hover
        } else {
            Color::TRANSPARENT
        })
        .child(text(label).font(kit.ty.text_small).color(ink));
    if focused == Some(date) {
        cell = cell.border(1.0, theme.accent);
    }
    if !allowed {
        cell = cell.opacity(0.45).disabled(true);
    } else {
        cell = cell.focusable(true).on_press(move |s: &mut AppState| {
            s.choose_datetime_picker_date(date);
        });
    }
    cell
}

fn calendar_panel(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    picker: &DateTimePickerState,
) -> El {
    let month = picker.month;
    let value = state.datetime_target_value(picker.target).unwrap_or("");
    let (selected, _) = value_parts(picker.target, value);
    let now = chrono::Local
        .timestamp_millis_opt(state.now_ms())
        .single()
        .unwrap_or_else(chrono::Local::now);
    let today = now.date_naive();
    let first = month;
    let leading = first.weekday().num_days_from_sunday() as i64;
    let grid_start = first - chrono::Duration::days(leading);
    let mut grid = col().key("picker-calendar-grid").w_full().gap(2.0);
    grid = grid.child(
        row().key("picker-weekdays").w_full().children(
            ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
                .into_iter()
                .map(|day| {
                    row().size(30.0, 22.0).center().child(
                        text(day)
                            .font(kit.ty.text_xsmall_medium)
                            .color(theme.text_faint),
                    )
                }),
        ),
    );
    for week in 0..6 {
        let mut line = row().key(format!("picker-week-{week}")).w_full();
        for weekday in 0..7 {
            let date = grid_start + chrono::Duration::days(week * 7 + weekday);
            let allowed = state.datetime_picker_date_allowed(date);
            line = line.child(day_cell(
                date,
                month,
                (selected, Some(picker.focused_date)),
                today,
                allowed,
                theme,
                kit,
            ));
        }
        grid = grid.child(line);
    }
    col()
        .key("picker-calendar")
        .w(238.0)
        .gap(6.0)
        .child(
            row()
                .key("picker-calendar-header")
                .w_full()
                .center_y()
                .child(
                    text(month.format("%B %Y").to_string())
                        .font(kit.ty.ui_medium)
                        .color(theme.text)
                        .grow(1.0),
                )
                .child(
                    Button::new("‹")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut AppState| s.move_datetime_picker_month(-1))
                        .build(kit)
                        .key("picker-previous-month"),
                )
                .child(
                    Button::new("›")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut AppState| s.move_datetime_picker_month(1))
                        .build(kit)
                        .key("picker-next-month"),
                ),
        )
        .child(grid)
}

fn time_button(
    label: String,
    key: String,
    time: NaiveTime,
    selected: bool,
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    let mut cell = row()
        .key(key)
        .h(26.0)
        .w_full()
        .center()
        .radius(6.0)
        .fill(if selected {
            theme.accent_soft
        } else {
            Color::TRANSPARENT
        })
        .hover(theme.hover)
        .child(text(label).font(kit.ty.text_small).color(if selected {
            theme.accent_ink
        } else {
            theme.text
        }))
        .on_press(move |s: &mut AppState| {
            s.choose_datetime_picker_time(time);
        });
    if selected {
        cell = cell.border(1.0, theme.accent);
    }
    cell
}

fn time_panel(state: &AppState, theme: &Emc2Theme, kit: &Kit, picker: &DateTimePickerState) -> El {
    let value = state.datetime_target_value(picker.target).unwrap_or("");
    let (_, selected_time) = value_parts(picker.target, value);
    let now = chrono::Local
        .timestamp_millis_opt(state.now_ms())
        .single()
        .unwrap_or_else(chrono::Local::now)
        .time();
    let current = selected_time.unwrap_or_else(|| {
        NaiveTime::from_hms_opt(now.hour(), now.minute(), 0).expect("valid time")
    });
    let slug = format!("{:?}", picker.target);
    let mut hours = col().key(format!("picker-hours-{slug}")).w(58.0).gap(1.0);
    let twelve_hour = uses_12h_clock();
    for hour in 0..24 {
        let time = NaiveTime::from_hms_opt(hour, current.minute(), 0).expect("valid time");
        hours = hours.child(time_button(
            hour_label(hour, twelve_hour),
            format!("picker-hour-{slug}-{hour}"),
            time,
            selected_time.is_some_and(|selected| selected.hour() == hour),
            theme,
            kit,
        ));
    }
    let mut minutes = col().key(format!("picker-minutes-{slug}")).w(58.0).gap(1.0);
    for minute in 0..60 {
        let time = NaiveTime::from_hms_opt(current.hour(), minute, 0).expect("valid time");
        minutes = minutes.child(time_button(
            format!("{minute:02}"),
            format!("picker-minute-{slug}-{minute}"),
            time,
            selected_time.is_some_and(|selected| selected.minute() == minute),
            theme,
            kit,
        ));
    }
    row()
        .key("picker-time")
        .h(188.0)
        .gap(4.0)
        .child(
            col()
                .key("picker-hour-column")
                .h_full()
                .scroll(ScrollSpec::default())
                .child(hours),
        )
        .child(
            text(":")
                .font(kit.ty.ui_medium)
                .color(theme.text_faint)
                .self_center(),
        )
        .child(
            col()
                .key("picker-minute-column")
                .h_full()
                .scroll(ScrollSpec::default())
                .child(minutes),
        )
}

pub fn view(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> Option<El> {
    let picker = state.datetime_picker.clone()?;
    let kind = picker.target.kind();
    let has_date = matches!(
        kind,
        DateTimePickerKind::Date | DateTimePickerKind::DateTime | DateTimePickerKind::DateTimeSpace
    );
    let has_time = matches!(
        kind,
        DateTimePickerKind::Time | DateTimePickerKind::DateTime | DateTimePickerKind::DateTimeSpace
    );
    let width = match (has_date, has_time) {
        (true, true) => 390.0,
        (true, false) => 254.0,
        (false, true) => 146.0,
        (false, false) => 0.0,
    };
    let mut content = row().key("datetime-picker-content").gap(12.0);
    if has_date {
        content = content.child(calendar_panel(state, theme, kit, &picker));
    }
    if has_time {
        content = content.child(time_panel(state, theme, kit, &picker));
    }
    let anchor = picker.anchor_key.clone();
    let return_key = picker.anchor_key.clone();
    let panel = col()
        .key("datetime-picker")
        .role("dialog")
        .label("Choose date and time")
        .w(width)
        .padding(8.0)
        .radius(12.0)
        .fill(theme.raised.alpha(0.94))
        .border(1.0, theme.line_2)
        .shadow(
            10.0,
            28.0,
            Color::BLACK.alpha(if theme.is_dark { 0.42 } else { 0.18 }),
        )
        .on_key(move |s: &mut AppState, event, tx: &mut rune::Tx| {
            if matches!(event.key, Key::Escape | Key::Tab) {
                s.close_datetime_picker();
                tx.return_focus(return_key.clone(), false);
                return true;
            }
            if has_date {
                match event.key {
                    Key::Left => s.move_datetime_picker_date(-1),
                    Key::Right => s.move_datetime_picker_date(1),
                    Key::Up => s.move_datetime_picker_date(-7),
                    Key::Down => s.move_datetime_picker_date(7),
                    Key::Home => s.move_datetime_picker_date_to_week_edge(false),
                    Key::End => s.move_datetime_picker_date_to_week_edge(true),
                    Key::PageUp => s.move_datetime_picker_date_months(-1),
                    Key::PageDown => s.move_datetime_picker_date_months(1),
                    Key::Enter => s.choose_focused_datetime_picker_date(),
                    Key::Text(ref text) if text == " " => s.choose_focused_datetime_picker_date(),
                    _ => return false,
                }
                return true;
            }
            false
        })
        .modal_tx(true, move |s: &mut AppState, tx: &mut rune::Tx| {
            s.close_datetime_picker();
            tx.return_focus(anchor.clone(), false);
        })
        .modal_wheel_outside(true)
        .modal_secondary_repost(true)
        .child(content)
        .anchored_fit(picker.anchor_key, Side::Bottom, Align::Start, 4.0)
        .anchored_round();
    Some(
        row()
            .key("datetime-picker-overlay")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(panel),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn runtime(state: AppState) -> Runtime<AppState> {
        let mut rt = Runtime::new(state, crate::view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.016);
        rt
    }

    fn click(rt: &mut Runtime<AppState>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        rt.frame(0.016);
    }

    #[test]
    fn hour_labels_cover_every_hour_once_in_both_clock_modes() {
        for twelve_hour in [false, true] {
            let labels: Vec<String> = (0..24).map(|hour| hour_label(hour, twelve_hour)).collect();
            assert_eq!(labels.len(), 24);
            let mut unique = labels.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), 24, "every hour needs a distinct label");
        }
        assert_eq!(hour_label(0, false), "00");
        assert_eq!(hour_label(13, false), "13");
        assert_eq!(hour_label(0, true), "12 AM");
        assert_eq!(hour_label(12, true), "12 PM");
        assert_eq!(hour_label(13, true), "1 PM");
        assert_eq!(hour_label(11, true), "11 AM");
    }

    #[test]
    fn event_date_picker_button_opens_calendar_and_choice_preserves_duration() {
        let mut state = AppState::demo();
        state.open_new_calendar_event();
        let start = state
            .calendar_event_form
            .as_ref()
            .expect("event form")
            .start_date
            .text
            .clone();
        let end = state
            .calendar_event_form
            .as_ref()
            .expect("event form")
            .end_date
            .text
            .clone();
        let mut rt = runtime(state);
        click(&mut rt, "event-start-date-picker-button");
        assert!(rt.find("datetime-picker").is_some());
        assert!(rt.find("picker-calendar").is_some());
        assert!(rt.find("picker-time").is_none());
        click(&mut rt, &format!("picker-day-{start}"));
        let form = rt.state.calendar_event_form.as_ref().expect("event form");
        assert_eq!(form.start_date.text, start);
        assert_eq!(form.end_date.text, end);
        assert!(rt.state.datetime_picker.is_none());
    }

    #[test]
    fn calendar_grid_arrow_keys_move_focus_and_enter_chooses_date() {
        let mut state = AppState::demo();
        state.open_new_calendar_event();
        let start = NaiveDate::parse_from_str(
            &state
                .calendar_event_form
                .as_ref()
                .expect("form")
                .start_date
                .text,
            "%Y-%m-%d",
        )
        .unwrap();
        let mut rt = runtime(state);
        click(&mut rt, "event-start-date-picker-button");
        rt.key(rune::KeyEvent::from(Key::Right));
        rt.frame(0.0);
        rt.frame(0.016);
        assert_eq!(
            rt.state
                .datetime_picker
                .as_ref()
                .expect("picker")
                .focused_date,
            start + chrono::Duration::days(1)
        );
        rt.key(rune::KeyEvent::from(Key::Enter));
        rt.frame(0.0);
        rt.frame(0.016);
        assert_eq!(
            rt.state
                .calendar_event_form
                .as_ref()
                .expect("form")
                .start_date
                .text,
            (start + chrono::Duration::days(1))
                .format("%Y-%m-%d")
                .to_string()
        );
    }

    #[test]
    fn snooze_date_and_time_choices_write_datetime_local_value() {
        let mut state = AppState::demo();
        let tomorrow = chrono::Local
            .timestamp_millis_opt(state.now_ms() + 86_400_000)
            .single()
            .expect("local time")
            .date_naive();
        state
            .command_palette_edit
            .replace_text(format!("{}T09:30", tomorrow.format("%Y-%m-%d")));
        state.toggle_datetime_picker(DateTimePickerTarget::SnoozeUntil, "snooze-custom-input");
        state.choose_datetime_picker_time(NaiveTime::from_hms_opt(10, 45, 0).unwrap());
        assert_eq!(
            state.command_palette_edit.text,
            format!("{}T10:45", tomorrow.format("%Y-%m-%d"))
        );
        assert!(state.datetime_picker.is_none());
    }

    #[test]
    fn offer_date_choice_invalidates_checked_slots() {
        let mut state = AppState::demo();
        state.offer_times.preview_offer_id = Some("offer".into());
        state.offer_times.selected.push(0);
        state.toggle_datetime_picker(DateTimePickerTarget::OfferFirstDay, "offer-first-day");
        let date = NaiveDate::parse_from_str(&state.offer_times.first_day.text, "%Y-%m-%d")
            .unwrap()
            + chrono::Duration::days(1);
        state.choose_datetime_picker_date(date);
        assert_eq!(
            state.offer_times.first_day.text,
            date.format("%Y-%m-%d").to_string()
        );
        assert_eq!(state.offer_times.preview_offer_id, None);
        assert!(state.offer_times.selected.is_empty());
    }

    #[test]
    fn offer_working_time_choice_does_not_invalidate_checked_slots_until_saved() {
        let mut state = AppState::demo();
        state.offer_times.preview_offer_id = Some("offer".into());
        state.offer_times.selected.push(0);
        state.toggle_datetime_picker(DateTimePickerTarget::OfferWorkingStart, "offer-start");
        state.choose_datetime_picker_time(NaiveTime::from_hms_opt(8, 30, 0).unwrap());
        assert_eq!(state.offer_times.start.text, "08:30");
        assert_eq!(state.offer_times.preview_offer_id.as_deref(), Some("offer"));
        assert_eq!(state.offer_times.selected, vec![0]);
    }

    #[test]
    fn offer_date_keyboard_stepping_uses_segments_and_invalidates() {
        let mut state = AppState::demo();
        state.offer_times.preview_offer_id = Some("offer".into());
        state.offer_times.first_day.set_caret(9);
        assert!(state.step_datetime_target(DateTimePickerTarget::OfferFirstDay, 1));
        assert_eq!(state.offer_times.preview_offer_id, None);
        assert!(state.offer_times.first_day.text.len() == 10);
        assert!(state.move_datetime_target_segment(DateTimePickerTarget::OfferFirstDay, -1));
        assert_eq!(state.offer_times.first_day.focus, 5);
    }

    #[test]
    fn event_end_picker_enforces_browser_date_bounds() {
        let mut state = AppState::demo();
        state.open_new_calendar_event();
        let start = NaiveDate::parse_from_str(
            &state
                .calendar_event_form
                .as_ref()
                .expect("form")
                .start_date
                .text,
            "%Y-%m-%d",
        )
        .unwrap();
        state.toggle_datetime_picker(DateTimePickerTarget::EventEndDate, "event-end-date");
        let before = start - chrono::Duration::days(1);
        let original = state
            .calendar_event_form
            .as_ref()
            .expect("form")
            .end_date
            .text
            .clone();
        state.choose_datetime_picker_date(before);
        assert_eq!(
            state
                .calendar_event_form
                .as_ref()
                .expect("form")
                .end_date
                .text,
            original
        );
    }
}
