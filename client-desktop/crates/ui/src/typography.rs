use std::sync::Arc;

use gpui_kit::{FontFeatures, FontWeight, Styled, rems};

/// The product type scale. Sizes are relative, so interface zoom keeps every
/// proportion.
pub trait TypeScale: Styled + Sized {
    fn type_title(self) -> Self {
        self.text_size(rems(1.5))
            .line_height(rems(2.))
            .font_weight(FontWeight::SEMIBOLD)
    }

    fn type_heading(self) -> Self {
        self.text_size(rems(1.1875))
            .line_height(rems(1.625))
            .font_weight(FontWeight::SEMIBOLD)
    }

    fn type_message(self) -> Self {
        self.text_size(rems(0.9375)).line_height(rems(1.5))
    }

    fn type_row(self) -> Self {
        self.text_size(rems(0.9375)).line_height(rems(1.25))
    }

    fn type_meta(self) -> Self {
        self.text_size(rems(0.8125)).line_height(rems(1.125))
    }

    fn type_micro(self) -> Self {
        self.text_size(rems(0.6875))
            .line_height(rems(0.875))
            .font_weight(FontWeight::MEDIUM)
    }

    /// Equal-width digits, for times, dates, counts, and keys.
    fn tabular(self) -> Self {
        self.font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
    }
}

impl<T: Styled> TypeScale for T {}
