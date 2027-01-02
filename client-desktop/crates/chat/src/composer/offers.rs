//! What an `@`, a `:`, or a `/` may mean, offered above the field.

use std::ops::Range;

use gpui_kit::{
    Anchor, AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window, anchored,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    deferred, div, point,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{EVERYONE, Emoji, MemberId, MentionGroup, WHO_IS_HERE, Workspace};
use inupm_ui::{
    Elevation, EmojiGlyph, IconTile, Locale, PersonToken, TokenSize, TypeScale, app_tokens,
    emoji_label, emoji_text, text, text_count, text_with_all,
};

use super::{Composer, closes_at};
use crate::{
    slash::{self, SlashCommand},
    suggest,
    timeline::mentionable,
};

/// More emoji than these are looked for in the panel.
const MOST_EMOJI: usize = 8;

/// What the letters may mean, shown above the field.
pub(super) struct Suggestions {
    /// The sign that asks for them and the letters after it.
    typed: Range<usize>,
    letters: String,
    /// Never empty.
    found: Vec<Offer>,
    chosen: usize,
}

/// A sign that needs no suggestions any more.
pub(super) struct Dismissed {
    start: usize,
    letters: String,
    /// The text came from a draft or a message, nobody typed it.
    is_restored: bool,
}

#[derive(Clone, Debug)]
enum Offer {
    Member(MemberId),
    Group(MentionGroup),
    Emoji(Emoji),
    Command(SlashCommand),
}

/// How a group is called, after the @.
fn group_name(group: MentionGroup, data: &Workspace) -> SharedString {
    let word = |words: [&'static str; 2]| match Locale::current() {
        Locale::Indonesian => words[0].into(),
        Locale::English => words[1].into(),
    };
    match group {
        MentionGroup::Everyone => word(EVERYONE),
        MentionGroup::WhoIsHere => word(WHO_IS_HERE),
        MentionGroup::Team(id) => data.team(id).map_or_default(|team| (&team.name).into()),
    }
}

/// Everything a group answers to while someone types.
fn group_names(group: MentionGroup, data: &Workspace) -> Vec<SharedString> {
    match group {
        MentionGroup::Everyone => EVERYONE.map(SharedString::from).to_vec(),
        MentionGroup::WhoIsHere => WHO_IS_HERE.map(SharedString::from).to_vec(),
        MentionGroup::Team(_) => vec![group_name(group, data)],
    }
}

impl Offer {
    /// What it puts in the text, with the sign.
    fn words(&self, data: &Workspace) -> String {
        match self {
            Self::Member(id) => {
                let member = data.member(*id);
                format!("@{}", member.map_or("", |it| data.mention_name(it)))
            }
            Self::Group(group) => format!("@{}", group_name(*group, data)),
            Self::Emoji(emoji) => emoji_text(emoji, data),
            Self::Command(command) => format!("/{}", command.name()),
        }
    }

    fn label(&self, data: &Workspace) -> SharedString {
        match self {
            Self::Member(id) => data.member(*id).map_or_default(|it| (&it.name).into()),
            Self::Group(_) | Self::Command(_) => self.words(data).into(),
            Self::Emoji(emoji) => emoji_label(emoji, data),
        }
    }
}

impl Composer {
    /// The sign and the letters right before the caret.
    fn typed_name(&self, cx: &App) -> Option<Range<usize>> {
        let input = self.input.read(cx);
        if input.is_composing() || !input.selected_range().is_empty() {
            return None;
        }
        let (draft, caret) = (input.value(), input.cursor());
        let command = self.takes_commands().then(|| slash::typed(&draft, caret));
        if let Some(typed) = command.flatten() {
            return Some(typed);
        }
        suggest::typed(&draft, caret).or_else(|| suggest::typed_emoji(&draft, caret))
    }

    fn letters(&self, typed: &Range<usize>, cx: &App) -> String {
        self.draft(cx)[typed.start + 1..typed.end].to_owned()
    }

    /// After a text that nobody typed, because only typing asks for names.
    pub(super) fn forget_suggestions(&mut self, cx: &App) {
        self.suggestions = None;
        self.dismissed = self.typed_name(cx).map(|typed| Dismissed {
            start: typed.start,
            letters: self.letters(&typed, cx),
            is_restored: true,
        });
    }

    fn offers(&self, typed: &Range<usize>, letters: &str, cx: &App) -> Vec<Offer> {
        let data = self.workspace.read(cx);
        if self.draft(cx)[typed.clone()].starts_with(':') {
            let found = data.find_emoji(letters).into_iter();
            return found.take(MOST_EMOJI).map(Offer::Emoji).collect();
        }
        if self.draft(cx)[typed.clone()].starts_with('/') {
            let all = SlashCommand::ALL.into_iter();
            let fit = all.filter(|it| it.fits(letters));
            let here = fit.filter(|it| self.chat.is_some_and(|chat| it.is_offered(chat, data)));
            return here.map(Offer::Command).collect();
        }
        if !self.can_mention(cx) {
            return Vec::new();
        }
        let mut everyone = mentionable(data);
        if let Some(project) = self.project {
            everyone.retain(|member| data.sees_project(member.id, project));
        }
        let people = suggest::matching(&everyone, letters).into_iter();
        let people = people.map(|ix| Offer::Member(everyone[ix].id));
        let groups = self.chat.map(|chat| data.mention_groups(chat));
        let groups = groups.unwrap_or_default().into_iter().filter(|group| {
            let names = group_names(*group, data);
            names.iter().any(|name| suggest::fits(name, letters))
        });
        people.chain(groups.map(Offer::Group)).collect()
    }

    /// Looks for what fits the letters. Only typing opens the list, moving the
    /// caret can only close it.
    pub(super) fn suggest(&mut self, is_typing: bool, cx: &mut Context<Self>) {
        let previous = self.suggestions.take();
        let Some(typed) = self.typed_name(cx) else {
            self.dismissed = None;
            cx.notify();
            return;
        };
        let letters = self.letters(&typed, cx);
        // The caret blinks, which changes nothing here.
        if let Some(old) = &previous
            && old.typed == typed
            && old.letters == letters
        {
            self.suggestions = previous;
            return;
        }
        cx.notify();
        let is_same = |start: usize| start == typed.start;
        // Other letters mean that a new sign took the place of the old one.
        self.dismissed = self.dismissed.take().filter(|old| {
            let goes_on = letters.starts_with(&old.letters)
                || (!letters.is_empty() && old.letters.starts_with(&letters));
            // Typing always adds a letter to a bare `@`.
            let is_typed_again =
                is_typing && !old.is_restored && letters.is_empty() && old.letters.is_empty();
            is_same(old.start) && goes_on && !is_typed_again
        });
        if self.dismissed.is_some() {
            return;
        }
        if !is_typing
            && !previous
                .as_ref()
                .is_some_and(|old| is_same(old.typed.start))
        {
            return;
        }
        let found = self.offers(&typed, &letters, cx);
        // Enter sends once the name is complete.
        let is_complete = match &found[..] {
            [] => true,
            [Offer::Emoji(_)] => false,
            [Offer::Command(only)] => only.is_called(&letters),
            [only] => only.words(self.workspace.read(cx))[1..] == letters,
            _ => false,
        };
        if is_complete {
            return;
        }
        self.names_scroll.scroll_to_item(0);
        self.suggestions = Some(Suggestions {
            typed,
            letters,
            found,
            chosen: 0,
        });
    }

    fn choose(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(suggestions) = &mut self.suggestions
            && suggestions.chosen != ix
        {
            suggestions.chosen = ix;
            cx.notify();
        }
    }

    /// Goes round at both ends.
    pub(super) fn step(&mut self, is_forward: bool, cx: &mut Context<Self>) {
        let Some(suggestions) = &self.suggestions else {
            return;
        };
        let count = suggestions.found.len();
        let by = if is_forward { 1 } else { count - 1 };
        let next = (suggestions.chosen + by) % count;
        self.names_scroll.scroll_to_item(next);
        self.choose(next, cx);
    }

    /// Completes the name that is being typed.
    pub(super) fn mention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(suggestions) = self.suggestions.take() else {
            return;
        };
        let offer = &suggestions.found[suggestions.chosen];
        let data = self.workspace.read(cx);
        let words = offer.words(data);
        let label = offer.label(data).to_lowercase();
        if let Offer::Emoji(emoji) = offer {
            let emoji = emoji.clone();
            self.workspace.update(cx, |data, _| data.note_emoji(emoji));
        }
        self.input.update(cx, |input, cx| {
            let draft = input.value();
            let Range { start, mut end } = suggestions.typed;
            // Letters after the caret may belong to the name, or be a word.
            let rest = &draft[end..];
            let word = rest.len() - rest.trim_start_matches(char::is_alphanumeric).len();
            let typed = draft[start + 1..end + word].to_lowercase();
            if label
                .trim_start_matches(['@', '/'])
                .split_whitespace()
                .any(|part| part.starts_with(&typed))
            {
                end += word;
            }
            let rest = &draft[end..];
            let ends_phrase = rest.starts_with([
                '.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '\'', '\u{201d}', '\u{2019}',
            ]);
            // The caret ends up after a space, ready for the next word.
            let space = if ends_phrase || closes_at(&draft, end) {
                ""
            } else {
                " "
            };
            end += usize::from(rest.starts_with(' '));
            // One step to undo, which also brings back the caret.
            input.begin_undo_group();
            input.set_selected_range(start..end, cx);
            input.replace(format!("{words}{space}"), window, cx);
            input.end_undo_group();
        });
        cx.notify();
    }

    pub(super) fn dismiss(&mut self, cx: &mut Context<Self>) {
        if let Some(suggestions) = self.suggestions.take() {
            self.dismissed = Some(Dismissed {
                start: suggestions.typed.start,
                letters: suggestions.letters,
                is_restored: false,
            });
            cx.notify();
        }
    }

    /// Types an `@`, which offers everyone.
    fn start_mention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismissed = None;
        if self.typed_name(cx).is_some() {
            self.input.update(cx, |input, cx| input.focus(window, cx));
            self.suggest(true, cx);
            if self.suggestions.is_some() {
                return;
            }
        }
        self.input.update(cx, |input, cx| {
            let draft = input.value();
            let selection = input.selected_range();
            let mut caret = selection.end;
            // After a format the words are still selected inside its marks.
            while !selection.is_empty() && closes_at(&draft, caret) {
                caret += 1;
            }
            let before = &draft[..caret];
            let last = before.chars().next_back();
            let is_free = match last {
                None | Some('(' | '[' | '{' | '\u{201c}' | '\u{2018}') => true,
                Some('*' | '_' | '~' | '`') => !closes_at(&draft, caret - 1),
                Some('"' | '\'') => before[..caret - 1]
                    .chars()
                    .next_back()
                    .is_none_or(char::is_whitespace),
                Some(last) => last.is_whitespace(),
            };
            let space = if is_free { "" } else { " " };
            input.focus(window, cx);
            input.set_selected_range(caret..caret, cx);
            input.replace(format!("{space}@"), window, cx);
        });
    }

    pub(super) fn mention_button(cx: &mut Context<Self>) -> Button {
        Button::new("mention")
            .ghost()
            .icon(AppIcon::AtSign)
            .size(rems(2.25))
            .accessibility_label(text("chat.mention"))
            .tooltip(text("chat.mention"))
            .on_click(cx.listener(|this, _, window, cx| this.start_mention(window, cx)))
    }

    /// The keyboard stays in the field, so it also names what Enter would
    /// choose.
    pub(super) fn field_label(&self, cx: &App) -> SharedString {
        let Some(suggestions) = &self.suggestions else {
            return self.placeholder.clone();
        };
        let data = self.workspace.read(cx);
        let name = suggestions.found[suggestions.chosen].label(data);
        let place = (suggestions.chosen + 1).to_string();
        let count = suggestions.found.len().to_string();
        text_with_all(
            "chat.suggestion",
            &[("name", &*name), ("place", &place), ("count", &count)],
        )
    }

    /// The picture, the name, and what tells it apart from the others.
    fn offer_look(&self, offer: &Offer, cx: &App) -> (AnyElement, SharedString) {
        let data = self.workspace.read(cx);
        match offer {
            Offer::Member(id) => match data.member(*id) {
                Some(member) => (
                    PersonToken::new(member)
                        .size(TokenSize::Medium)
                        .into_any_element(),
                    (&member.role).into(),
                ),
                None => (div().into_any_element(), SharedString::default()),
            },
            Offer::Group(group) => {
                let count = self.chat.map(|chat| data.group_members(chat, *group).len());
                let count = count.unwrap_or(0) as u64;
                let count = text_count("mention.one_person", "mention.people", count);
                let what = text(match group {
                    MentionGroup::Everyone => "mention.everyone",
                    MentionGroup::WhoIsHere => "mention.who_is_here",
                    MentionGroup::Team(_) => "mention.team",
                });
                let tint = app_tokens(cx).mention;
                (
                    IconTile::new(AppIcon::Users, tint, 1.75).into_any_element(),
                    format!("{what} · {count}").into(),
                )
            }
            Offer::Command(command) => (
                IconTile::new(command.icon(), app_tokens(cx).pastel(2), 1.75).into_any_element(),
                command.hint(),
            ),
            Offer::Emoji(emoji) => (
                EmojiGlyph::new(emoji, 1.5, data).into_any_element(),
                SharedString::default(),
            ),
        }
    }

    /// The names float over the timeline and stay inside the window.
    pub(super) fn render_names(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let suggestions = self.suggestions.as_ref()?;
        let data = self.workspace.read(cx);
        let theme = cx.theme();
        let count = suggestions.found.len();
        let rows = suggestions.found.iter().enumerate().map(|(ix, offer)| {
            let is_chosen = ix == suggestions.chosen;
            let name = offer.label(data);
            let (picture, detail) = self.offer_look(offer, cx);
            let id = match offer {
                Offer::Member(id) => ("suggestion", id.0),
                Offer::Group(_) => ("suggested-group", ix as u64),
                Offer::Emoji(_) => ("suggested-emoji", ix as u64),
                Offer::Command(_) => ("suggested-command", ix as u64),
            };
            h_flex()
                .id(id)
                .test_support()
                .role(Role::ListBoxOption)
                .aria_label(name.clone())
                .aria_description(detail.clone())
                .aria_selected(is_chosen)
                .aria_position_in_set(ix + 1)
                .aria_size_of_set(count)
                .flex_none()
                .h(rems(2.75))
                .px_2()
                .gap_2p5()
                .rounded(rems(0.625))
                .when(is_chosen, |row| row.bg(theme.list_active))
                .child(picture)
                .child(div().flex_none().type_row().child(name))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .type_meta()
                        .text_color(theme.muted_foreground)
                        .child(detail),
                )
                .on_mouse_move(cx.listener(move |this, _, _, cx| this.choose(ix, cx)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose(ix, cx);
                    this.mention(window, cx);
                }))
        });
        let label = match suggestions.found.first() {
            Some(Offer::Emoji(_)) => text("emoji.title"),
            Some(Offer::Command(_)) => text("slash.title"),
            _ => text("chat.mention"),
        };
        let list = v_flex()
            .id("suggestions")
            .test_support()
            .role(Role::ListBox)
            .aria_label(label)
            .occlude()
            .w(self.bounds.get().size.width.min(px(380.)))
            .max_h(rems(17.5))
            .p_1()
            .gap_0p5()
            .overflow_y_scroll()
            .track_scroll(&self.names_scroll)
            .rounded(rems(1.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .floating(cx)
            // The field keeps the keyboard.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)))
            .children(rows);
        let place = anchored()
            .attach(self.bounds.get(), Anchor::TopLeft)
            .anchor(Anchor::BottomLeft)
            .offset(point(px(0.), px(-8.)))
            .child(list);
        Some(deferred(place).with_priority(1).into_any_element())
    }
}
