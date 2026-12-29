//! What others write comes into the fields while somebody types in them, and
//! nothing of either gets lost. Section 94 of `backend/docs/ARCHITECTURE.md`.

use std::ops::Range;

use gpui_kit::{
    App, Context, Entity, Focusable, Pixels, SharedString, Window,
    base::input::{InputBaseState, InputModeKind},
    component::input::{DisplayPoint, RopeExt, Undo},
};
use inupm_domain::merge::{follow_place, merge};

use crate::{editor::is_same_title, page::DocView};

/// What others changed in a field: all of its text right before and after.
#[derive(Debug)]
pub(crate) struct Brought {
    before: SharedString,
    after: SharedString,
}

/// Where two texts differ, in each of them.
fn difference(old: &str, new: &str) -> [Range<usize>; 2] {
    let same = |(a, b): &(char, char)| a == b;
    let start = old.chars().zip(new.chars()).take_while(same);
    let start: usize = start.map(|(it, _)| it.len_utf8()).sum();
    let ends = old[start..].chars().rev().zip(new[start..].chars().rev());
    let end: usize = ends.take_while(same).map(|(it, _)| it.len_utf8()).sum();
    [start..old.len() - end, start..new.len() - end]
}

/// Something in view, and the row it stands in: the caret, or else what is at
/// the top.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "never below zero, and a text has few rows"
)]
fn held<M: InputModeKind>(field: &InputBaseState<M>) -> Option<(usize, usize)> {
    let (rows, height) = (field.display_map(), field.line_height()?);
    let row_at = |y: Pixels| (y / height).max(0.) as usize;
    let top = -field.scroll_offset().y;
    let (first, end) = (row_at(top), row_at(top + field.input_bounds().size.height));
    let caret = rows.offset_to_display_row(field.cursor(), false);
    if (first..end).contains(&caret) {
        return Some((field.cursor(), caret));
    }
    let first = first.min(rows.display_row_count().saturating_sub(1));
    let start = rows.display_pos_to_buffer_pos(DisplayPoint::new(first, 0));
    let start = field.text().line_start_offset(start.line) + start.col;
    Some((start, first))
}

/// Puts a text into a field. The selection and the scroll stay with the words
/// where they were, and whatever was typed can still be undone.
#[expect(clippy::cast_precision_loss, reason = "a text has few rows")]
fn bring<M: InputModeKind>(
    field: &Entity<InputBaseState<M>>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) -> Option<Brought> {
    field.update(cx, |field, cx| {
        let before = field.value();
        if *before == *text {
            return None;
        }
        let (selection, is_reversed) = (field.selected_range(), field.is_selection_reversed());
        let (mut scroll, held) = (field.scroll_offset(), held(field));
        let [old, new] = difference(&before, text);
        field.set_selected_range(old, cx);
        field.replace(text[new].to_owned(), window, cx);
        let [start, end] =
            [selection.start, selection.end].map(|place| follow_place(&before, text, place));
        field.set_selected_range_with_direction(start..end, is_reversed, cx);
        if let Some(((place, row), height)) = held.zip(field.line_height()) {
            let place = follow_place(&before, text, place);
            let now = field.display_map().offset_to_display_row(place, false);
            scroll.y += height * (row as f32 - now as f32);
        }
        field.set_scroll_offset(scroll, cx);
        Some(Brought {
            before,
            after: text.to_owned().into(),
        })
    })
}

/// Undoes the last thing that was typed. The field also counts what others
/// changed as a step. Such a step is taken back only to reach the one before,
/// and then put in again. The field forgets what it could redo by that, so
/// `undone` keeps it.
fn undo_own<M: InputModeKind>(
    field: &Entity<InputBaseState<M>>,
    (brought, undone): (&mut Vec<Brought>, &mut Vec<Brought>),
    window: &mut Window,
    cx: &mut App,
) {
    let mut others = Vec::new();
    let mut now = field.read(cx).value();
    let whole = now.clone();
    loop {
        field.focus_handle(cx).dispatch_action(&Undo, window, cx);
        let before = std::mem::replace(&mut now, field.read(cx).value());
        let is_theirs = |it: &mut Brought| it.before == now && it.after == before;
        match brought.pop_if(is_theirs).filter(|_| now != before) {
            Some(theirs) => others.push(theirs),
            None => break,
        }
    }
    let text = others.iter().rev().fold(now.to_string(), |text, it| {
        merge(&it.before, &text, &it.after).text
    });
    brought.extend(bring(field, &text, window, cx));
    if *whole != *text {
        undone.push(Brought {
            before: text.into(),
            after: whole,
        });
    }
}

impl DocView {
    pub(crate) fn is_composing(&self, cx: &App) -> bool {
        self.title.read(cx).is_composing() || self.body.read(cx).is_composing()
    }

    /// Brings what the document says now into the fields. While a letter is
    /// being composed they stay as they are, and the next save asks again.
    pub(crate) fn take_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc(cx) else {
            return;
        };
        let now = (doc.title().clone(), doc.body().clone());
        if now == self.known {
            return;
        }
        if !self.is_editing {
            self.fill_fields(window, cx);
            return;
        }
        if self.is_composing(cx) {
            if self.save.is_none() {
                self.save_later(window, cx);
            }
            return;
        }
        let known = std::mem::replace(&mut self.known, now.clone());
        let title = self.title.read(cx).value();
        let new_title = merge(&known.0, &title, &now.0).text;
        if !is_same_title(&known.0, &now.0) && !is_same_title(&title, &new_title) {
            let brought = bring(&self.title, &new_title, window, cx);
            self.brought.0.extend(brought);
        }
        let new_body = merge(&known.1, &self.body.read(cx).value(), &now.1).text;
        let brought = bring(&self.body, &new_body, window, cx);
        self.brought.1.extend(brought);
    }

    /// Undo in a field that others changed too. Without such a change the field
    /// does it alone.
    pub(crate) fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_title = self.title.focus_handle(cx).is_focused(window);
        let (brought, undone) = if is_title {
            (&mut self.brought.0, &mut self.undone.0)
        } else {
            (&mut self.brought.1, &mut self.undone.1)
        };
        if brought.is_empty() {
            return;
        }
        cx.stop_propagation();
        // Meanwhile it is empty, so the undo of the field itself passes here.
        let (mut brought, mut undone) = (std::mem::take(brought), std::mem::take(undone));
        let (title, body, view) = (self.title.clone(), self.body.clone(), cx.entity());
        window.defer(cx, move |window, cx| {
            if is_title {
                undo_own(&title, (&mut brought, &mut undone), window, cx);
            } else {
                undo_own(&body, (&mut brought, &mut undone), window, cx);
            }
            view.update(cx, |this, _| {
                if is_title {
                    (this.brought.0, this.undone.0) = (brought, undone);
                } else {
                    (this.brought.1, this.undone.1) = (brought, undone);
                }
            });
        });
    }

    /// Brings back what [`Self::undo`] took, unless something else was typed.
    /// What the field undid alone it also redoes alone.
    pub(crate) fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_title = self.title.focus_handle(cx).is_focused(window);
        let (undone, now) = if is_title {
            (&mut self.undone.0, self.title.read(cx).value())
        } else {
            (&mut self.undone.1, self.body.read(cx).value())
        };
        let Some(last) = undone.pop_if(|it| it.before == now) else {
            undone.clear();
            return;
        };
        cx.stop_propagation();
        // One's own words, so they are no part of what others brought.
        if is_title {
            bring(&self.title, &last.after, window, cx);
        } else {
            bring(&self.body, &last.after, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_difference_is_as_small_as_it_can_be() {
        assert_eq!(difference("satu tiga", "satu dua tiga"), [5..5, 5..9]);
        assert_eq!(difference("aaa", "aa"), [2..3, 2..2]);
        assert_eq!(difference("kopi é", "kopi è"), [5..7, 5..7]);
    }
}
