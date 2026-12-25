use std::{rc::Rc, sync::Once, time::Duration};

use gpui_kit::{
    Anchor, App,
    component::{Theme, ThemeConfig, ThemeMode, ThemeRegistry, input::CursorBlink},
    px,
};

use crate::{
    preferences::{Appearance, Preferences},
    tokens,
};

const THEME: &str = include_str!("../../../themes/inupm.json");
const CARET_REST: Duration = Duration::from_secs(10);
const LIGHT: &str = "Daylight";
const DARK: &str = "Evening";

/// Initialises the component library with the product theme and the default
/// preferences. Call once, before opening a window.
pub fn init(cx: &mut App) {
    // The translations belong to the process, not to one application.
    static LOCALES: Once = Once::new();
    LOCALES.call_once(extend_component_locales);
    gpui_kit::init(cx);
    Theme::update(cx, |theme| {
        // The middle of the title bar is the one place without controls or titles.
        theme.notification.placement = Anchor::TopCenter;
        theme.notification.margins.top = px(6.);
        theme.notification.width = px(340.);
        // A caret that blinks for ever repaints an idle window for ever.
        theme.cursor_blink = CursorBlink::default().with_idle_timeout(CARET_REST);
    });
    Preferences::default().install(cx);
}

/// Shows the colours, mode, and text size that `preferences` ask for.
pub(crate) fn apply(preferences: &Preferences, cx: &mut App) {
    let palette = preferences.palette();
    let source = palette
        .as_ref()
        .map_or_else(|| THEME.to_owned(), |palette| palette.recolour(THEME));
    let [light, dark] = themes(&source, preferences.text_size.pixels());
    tokens::apply(palette.as_ref(), cx);
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
    });
    match preferences.appearance {
        Appearance::System => follow_system(cx),
        Appearance::Light => Theme::change(ThemeMode::Light, None, cx),
        Appearance::Dark => Theme::change(ThemeMode::Dark, None, cx),
    }
}

/// Call when the system switches between light and dark.
pub fn follow_system(cx: &mut App) {
    Theme::sync_system_appearance(None, cx);
}

/// The light and the dark theme in a theme file.
fn themes(source: &str, text_size: f32) -> [Rc<ThemeConfig>; 2] {
    // The global registry never forgets a theme, and picking a colour makes
    // many. A registry of its own goes away with them.
    let mut registry = ThemeRegistry::default();
    registry
        .load_themes_from_str(source)
        .expect("the bundled theme is covered by a test");
    [LIGHT, DARK].map(|name| {
        let mut theme = ThemeConfig::clone(&registry.themes()[name]);
        theme.font_size = Some(text_size);
        Rc::new(theme)
    })
}

fn extend_component_locales() {
    use gpui_kit::component as gpui_component;
    rust_i18n::extend!(gpui_component);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::{Scheme, Setting};

    #[test]
    fn every_scheme_makes_a_complete_theme() {
        for &scheme in Scheme::ALL {
            let preferences = Preferences {
                scheme,
                tints_buttons: true,
                ..Preferences::default()
            };
            let palette = preferences.palette().expect("the buttons are tinted");
            let bundled = themes(THEME, 16.);
            for (theme, bundled) in themes(&palette.recolour(THEME), 16.).iter().zip(bundled) {
                assert_eq!(theme.mode, bundled.mode);
                assert_eq!(theme.colors.danger, bundled.colors.danger);
                assert!(theme.colors.background.is_some());
                // Or nobody sees which entry of a menu is chosen.
                assert_ne!(theme.colors.accent, theme.colors.popover);
            }
        }
    }
}
