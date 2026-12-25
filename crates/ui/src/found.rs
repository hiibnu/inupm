use gpui_kit::{App, HighlightStyle, SharedString, StyledText};
use inupm_domain::Query;

use crate::app_tokens;

/// How a word that a search found looks inside a text.
pub fn found_style(cx: &App) -> HighlightStyle {
    HighlightStyle {
        background_color: Some(app_tokens(cx).found),
        ..HighlightStyle::default()
    }
}

/// A text with the words of a search marked.
pub fn found_text(text: impl Into<SharedString>, query: &Query, cx: &App) -> StyledText {
    let text = text.into();
    let ranges = query.ranges(&text);
    let style = found_style(cx);
    StyledText::new(text).with_highlights(ranges.into_iter().map(|range| (range, style)))
}
