//! What limits a search beside its words, and the searches from before.

use gpui_kit::{
    Context, IntoElement, ParentElement, SharedString, Styled, Window,
    assets::IconName as AppIcon,
    canvas,
    component::{
        ActiveTheme, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
        v_flex,
    },
    div, rems,
};
use inupm_domain::{ConversationId, Days, Has, MemberId, MessageFilter, Moment};
use inupm_ui::{
    Choices, FILTER_VALUE, TypeScale, choose, date_label, filter_button, notice, people, text,
    text_with, undo_button,
};

use crate::{
    SearchView,
    row::place_label,
    view::{Edge, SearchEvent},
};

/// Identifies the notice about a cleared history.
struct Forgotten;

impl SearchView {
    /// Takes a day from the calendar.
    pub fn set_day(&mut self, edge: Edge, day: u32, window: &mut Window, cx: &mut Context<Self>) {
        let days = self.filter.days.unwrap_or(Days::Between(None, None));
        let days = match edge {
            Edge::First => days.starting(day),
            Edge::Last => days.ending(day),
        };
        let filter = MessageFilter {
            days: Some(days),
            ..self.filter
        };
        self.set_filter(filter, window, cx);
    }

    pub(crate) fn render_author_filter(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let current = self.filter.author;
        let label: SharedString = current.and_then(|id| data.member(id)).map_or_else(
            || text("search.everyone"),
            |author| author.first_name().to_owned().into(),
        );
        let mut choices: Choices<Option<MemberId>> = vec![(None, text("search.everyone"))];
        choices.extend(people(data).into_iter().map(|(id, name)| (Some(id), name)));
        let view = cx.weak_entity();
        filter_button(
            "search-author",
            AppIcon::UserRound,
            "search.author",
            label,
            Some(FILTER_VALUE),
            cx,
        )
        .dropdown_menu(move |menu, _, _| {
            let view = view.clone();
            choose(menu, &choices, current, move |author, window, cx| {
                // An error means the page closed.
                _ = view.update(cx, |this, cx| {
                    let filter = MessageFilter {
                        author,
                        ..this.filter
                    };
                    this.set_filter(filter, window, cx);
                });
            })
        })
    }

    pub(crate) fn render_place_filter(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let current = self.filter.place;
        let label = current.map_or_else(
            || text("search.everywhere"),
            |place| place_label(place, data),
        );
        let mut choices: Choices<Option<ConversationId>> = vec![(None, text("search.everywhere"))];
        choices.extend(
            data.visible_conversations()
                .filter(|chat| chat.is_started())
                .map(|chat| (Some(chat.id), place_label(chat.id, data))),
        );
        let view = cx.weak_entity();
        filter_button(
            "search-place",
            AppIcon::MessagesSquare,
            "search.place",
            label,
            Some(FILTER_VALUE),
            cx,
        )
        .dropdown_menu(move |menu, _, _| {
            let view = view.clone();
            choose(menu, &choices, current, move |place, window, cx| {
                // An error means the page closed.
                _ = view.update(cx, |this, cx| {
                    let filter = MessageFilter {
                        place,
                        ..this.filter
                    };
                    this.set_filter(filter, window, cx);
                });
            })
        })
    }

    pub(crate) fn render_days_filter(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let now = self.workspace.read(cx).now();
        let current = self.filter.days;
        let label = current.map_or_else(|| text("search.any_time"), |days| days_label(days, now));
        let choices: Choices<Option<Days>> = vec![
            (None, text("search.any_time")),
            (Some(Days::Today), text("search.today")),
            (Some(Days::ThisWeek), text("search.this_week")),
            (Some(Days::ThisMonth), text("search.this_month")),
        ];
        let view = cx.weak_entity();
        let corner = self.when_corner.clone();
        let place = corner.clone();
        let button = filter_button(
            "search-when",
            AppIcon::CalendarDays,
            "search.when",
            label,
            Some(FILTER_VALUE),
            cx,
        )
        .dropdown_menu(move |menu, _, _| {
            let chosen = view.clone();
            let menu = choose(menu, &choices, current, move |days, window, cx| {
                // An error means the page closed.
                _ = chosen.update(cx, |this, cx| {
                    let filter = MessageFilter {
                        days,
                        ..this.filter
                    };
                    this.set_filter(filter, window, cx);
                });
            });
            let pick = |name: &str, edge: Edge| {
                let (view, corner) = (view.clone(), corner.clone());
                PopupMenuItem::new(text(name)).on_click(move |_, window, cx| {
                    let at = corner.get();
                    let view = view.clone();
                    // The menu first gives the keyboard back.
                    window.defer(cx, move |window, cx| {
                        window.defer(cx, move |_, cx| {
                            // An error means the page closed.
                            _ = view.update(cx, |_, cx| cx.emit(SearchEvent::PickDay(edge, at)));
                        });
                    });
                })
            };
            menu.separator()
                .item(pick("search.from_day", Edge::First))
                .item(pick("search.to_day", Edge::Last))
        });
        let spot = canvas(
            move |bounds, _, _| place.set(bounds.bottom_left()),
            |_, (), _, _| {},
        );
        div()
            .relative()
            .child(spot.absolute().inset_0())
            .child(button)
    }

    pub(crate) fn render_content_filter(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let current = self.filter.has;
        let choices: Choices<Option<Has>> = vec![
            (None, text("search.anything")),
            (Some(Has::File), text("search.has_file")),
            (Some(Has::Link), text("search.has_link")),
        ];
        let label = choices.iter().find(|choice| choice.0 == current);
        let label = label.map_or_default(|choice| choice.1.clone());
        let view = cx.weak_entity();
        filter_button(
            "search-has",
            AppIcon::Paperclip,
            "search.has",
            label,
            Some(FILTER_VALUE),
            cx,
        )
        .dropdown_menu(move |menu, _, _| {
            let view = view.clone();
            choose(menu, &choices, current, move |has, window, cx| {
                // An error means the page closed.
                _ = view.update(cx, |this, cx| {
                    let filter = MessageFilter { has, ..this.filter };
                    this.set_filter(filter, window, cx);
                });
            })
        })
    }

    /// What was searched for before, while nothing is asked.
    pub(crate) fn render_recent(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let recent = self.workspace.read(cx).recent_searches();
        if recent.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let searches = recent.iter().enumerate().map(|(ix, words)| {
            let words = SharedString::from(words);
            Button::new(("recent-search", ix))
                .outline()
                .border_color(theme.border)
                .label(words.clone())
                .max_w(rems(18.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.search(words.clone(), this.filter, window, cx);
                    this.field.update(cx, |field, cx| field.focus(window, cx));
                }))
        });
        let forget = Button::new("forget-searches")
            .ghost()
            .small()
            .label(text("search.forget"))
            .on_click(cx.listener(|this, _, window, cx| this.forget(window, cx)));
        Some(
            v_flex()
                .items_center()
                .gap_3()
                .pt_2()
                .child(
                    div()
                        .type_meta()
                        .text_color(theme.muted_foreground)
                        .child(text("search.recent")),
                )
                .child(
                    h_flex()
                        .max_w(rems(36.))
                        .flex_wrap()
                        .justify_center()
                        .gap_2()
                        .children(searches),
                )
                .child(forget),
        )
    }

    fn forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.forget_searches()
        });
        // The button that was pressed is gone.
        self.field.update(cx, |field, cx| field.focus(window, cx));
        let workspace = self.workspace.clone();
        let undo = notice(|| text("search.forgotten"))
            .id::<Forgotten>()
            .action(undo_button("undo-forget", move |_, cx| {
                workspace.update(cx, |data, cx| {
                    data.restore_searches(&before);
                    cx.notify();
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }
}

fn days_label(days: Days, now: Moment) -> SharedString {
    let name = |day: u32| {
        let name = date_label(Moment::new(day, 0, 0), now);
        // The names of days close by stand inside a phrase.
        if day.abs_diff(now.day()) <= 1 {
            name.to_lowercase().into()
        } else {
            name
        }
    };
    let one = |day: u32| date_label(Moment::new(day, 0, 0), now);
    match days {
        Days::Today => text("search.today"),
        Days::ThisWeek => text("search.this_week"),
        Days::ThisMonth => text("search.this_month"),
        Days::Between(None, None) => text("search.any_time"),
        Days::Between(Some(from), None) => text_with("search.since", "day", &name(from)),
        Days::Between(None, Some(to)) => text_with("search.until", "day", &name(to)),
        Days::Between(Some(from), Some(to)) if from == to => one(from),
        Days::Between(Some(from), Some(to)) => format!("{} – {}", one(from), name(to)).into(),
    }
}
