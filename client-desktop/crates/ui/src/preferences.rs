//! What a person can set about the application. One record, applied at once and
//! written as plain `name=value` lines.

use std::sync::Arc;

use gpui_kit::{
    App, BorrowAppContext, Global, SharedString,
    base::{ReduceMotionPreference, set_reduce_motion_preference},
};

use crate::{
    Locale,
    color::parse,
    i18n,
    scheme::{Palette, Seeds, Swatch},
    text, theme,
};

/// A setting with a fixed list of answers, in the order they are offered.
pub trait Setting: Copy + PartialEq + 'static {
    /// Names the setting in the saved file and in the locale files.
    const NAME: &'static str;
    const ALL: &'static [Self];

    /// Names the answer in the saved file and in the locale files.
    fn code(self) -> &'static str;

    fn label(self) -> SharedString {
        text(&format!("settings.{}_{}", Self::NAME, self.code()))
    }

    fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|answer| answer.code() == code)
    }
}

macro_rules! setting {
    ($(#[$meta:meta])* $name:ident, $key:literal, default $default:ident, { $($answer:ident = $code:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($answer),+
        }

        impl Setting for $name {
            const NAME: &'static str = $key;
            const ALL: &'static [Self] = &[$(Self::$answer),+];

            fn code(self) -> &'static str {
                match self {
                    $(Self::$answer => $code),+
                }
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::$default
            }
        }
    };
}

setting!(Appearance, "appearance", default System, {
    System = "system",
    Light = "light",
    Dark = "dark",
});

setting!(Scheme, "scheme", default Cobalt, {
    Cobalt = "cobalt",
    Lagoon = "lagoon",
    Forest = "forest",
    Cocoa = "cocoa",
    Dusk = "dusk",
    Rose = "rose",
    Grape = "grape",
    Graphite = "graphite",
    Custom = "custom",
});

setting!(
    /// Scales text together with the space around it.
    TextSize, "text_size", default Normal, {
        Small = "small",
        Normal = "normal",
        Large = "large",
        Larger = "larger",
    }
);

setting!(Motion, "motion", default System, {
    System = "system",
    Reduce = "reduce",
    Allow = "allow",
});

setting!(Clock, "clock", default Hours24, {
    Hours24 = "24",
    Hours12 = "12",
});

setting!(
    /// What may light up a dot on the rail and show a notice.
    News, "news", default All, {
        All = "all",
        Mentions = "mentions",
        Nothing = "nothing",
    }
);

setting!(
    /// Whether a notice also makes the sound of the system.
    Chime, "chime", default Off, {
        On = "on",
        Off = "off",
    }
);

setting!(
    /// Whether colleagues in this mock answer.
    Answers, "answers", default On, {
        On = "on",
        Off = "off",
    }
);

setting!(
    /// What the application shows first.
    Start, "start", default Work, {
        Work = "work",
        Office = "office",
    }
);

impl TextSize {
    pub(crate) fn pixels(self) -> f32 {
        match self {
            Self::Small => 14.5,
            Self::Normal => 16.,
            Self::Large => 17.5,
            Self::Larger => 19.,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub appearance: Appearance,
    pub scheme: Scheme,
    /// Kept while another scheme is chosen.
    pub custom: Seeds,
    /// Filled buttons take the accent instead of near-black or near-white.
    pub tints_buttons: bool,
    pub text_size: TextSize,
    pub motion: Motion,
    pub locale: Locale,
    pub clock: Clock,
    pub news: News,
    pub chime: Chime,
    pub answers: Answers,
    pub start: Start,
    /// Enter sends a message. Otherwise it adds a line, and Cmd+Enter sends.
    pub enter_sends: bool,
    /// For calls, by the IDs of the system. Without one the usual one is used.
    pub microphone: Option<Arc<str>>,
    pub speaker: Option<Arc<str>>,
    pub camera: Option<Arc<str>>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            appearance: Appearance::default(),
            scheme: Scheme::default(),
            custom: Seeds::default(),
            tints_buttons: false,
            text_size: TextSize::default(),
            motion: Motion::default(),
            locale: Locale::Indonesian,
            clock: Clock::default(),
            news: News::default(),
            chime: Chime::default(),
            answers: Answers::default(),
            start: Start::default(),
            enter_sends: true,
            microphone: None,
            speaker: None,
            camera: None,
        }
    }
}

impl Global for Preferences {}

impl Preferences {
    pub fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Edits the preferences and applies them. Nothing happens, and no observer
    /// runs, when the edit leaves them as they were.
    pub fn change(cx: &mut App, edit: impl FnOnce(&mut Self)) {
        let before = Self::get(cx);
        let mut next = before.clone();
        edit(&mut next);
        if next != *before {
            next.install(cx);
        }
    }

    pub(crate) fn install(self, cx: &mut App) {
        theme::apply(&self, cx);
        set_reduce_motion_preference(
            match self.motion {
                Motion::System => ReduceMotionPreference::System,
                Motion::Reduce => ReduceMotionPreference::Reduce,
                Motion::Allow => ReduceMotionPreference::Allow,
            },
            cx,
        );
        i18n::set_clock(self.clock);
        self.locale.apply(cx);
        if cx.has_global::<Self>() {
            cx.update_global(|current: &mut Self, _| *current = self);
        } else {
            cx.set_global(self);
        }
    }

    pub fn seeds(&self) -> Seeds {
        self.scheme.seeds().unwrap_or(self.custom)
    }

    /// `None` where the bundled colours apply unchanged.
    pub(crate) fn palette(&self) -> Option<Palette> {
        let seeds = self.seeds();
        (self.tints_buttons || seeds != Seeds::default())
            .then(|| Palette::new(seeds, self.tints_buttons))
    }

    /// How `scheme` would look with these preferences.
    pub fn swatch(&self, scheme: Scheme, is_dark: bool) -> Swatch {
        let seeds = scheme.seeds().unwrap_or(self.custom);
        Palette::new(seeds, false).swatch(is_dark)
    }

    /// Reads what [`Self::encode`] wrote. An unknown or damaged line keeps its
    /// default, so a file from another version still opens.
    pub fn decode(source: &str) -> Self {
        let mut found = Self::default();
        for (name, value) in source.lines().filter_map(|line| line.split_once('=')) {
            let (name, value) = (name.trim(), value.trim());
            read(name, value, &mut found.appearance);
            read(name, value, &mut found.scheme);
            read(name, value, &mut found.text_size);
            read(name, value, &mut found.motion);
            read(name, value, &mut found.locale);
            read(name, value, &mut found.clock);
            read(name, value, &mut found.news);
            read(name, value, &mut found.chime);
            read(name, value, &mut found.answers);
            read(name, value, &mut found.start);
            match name {
                "custom_accent" => {
                    found.custom.accent = parse(value).unwrap_or(found.custom.accent);
                }
                "custom_frame" => found.custom.frame = parse(value).unwrap_or(found.custom.frame),
                "tints_buttons" => found.tints_buttons = value == "true",
                "enter_sends" => found.enter_sends = value != "false",
                "microphone" => found.microphone = Some(value.into()),
                "speaker" => found.speaker = Some(value.into()),
                "camera" => found.camera = Some(value.into()),
                _ => {}
            }
        }
        found
    }

    pub fn encode(&self) -> String {
        let devices = [
            ("microphone", &self.microphone),
            ("speaker", &self.speaker),
            ("camera", &self.camera),
        ];
        // An ID with a line of its own would become another setting.
        let devices = devices.into_iter().filter_map(|(name, id)| {
            let id = id.as_ref().filter(|id| !id.contains(['\n', '\r']))?;
            Some(format!("{name}={id}\n"))
        });
        let settings = [
            write(self.appearance),
            write(self.scheme),
            format!("custom_accent=#{:06X}", self.custom.accent),
            format!("custom_frame=#{:06X}", self.custom.frame),
            format!("tints_buttons={}", self.tints_buttons),
            write(self.text_size),
            write(self.motion),
            write(self.locale),
            write(self.clock),
            write(self.news),
            write(self.chime),
            write(self.answers),
            write(self.start),
            format!("enter_sends={}\n", self.enter_sends),
        ];
        settings.join("\n") + &devices.collect::<String>()
    }
}

fn read<T: Setting>(name: &str, value: &str, target: &mut T) {
    if name == T::NAME
        && let Some(answer) = T::from_code(value)
    {
        *target = answer;
    }
}

fn write<T: Setting>(answer: T) -> String {
    format!("{}={}", T::NAME, answer.code())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_survive_saving() {
        let preferences = Preferences {
            appearance: Appearance::Dark,
            scheme: Scheme::Custom,
            custom: Seeds {
                accent: 0x0012_3456,
                frame: 0x00AB_CDEF,
            },
            tints_buttons: true,
            text_size: TextSize::Larger,
            motion: Motion::Reduce,
            locale: Locale::English,
            clock: Clock::Hours12,
            news: News::Nothing,
            chime: Chime::On,
            answers: Answers::Off,
            start: Start::Office,
            enter_sends: false,
            microphone: Some("BuiltIn=Mic:1".into()),
            speaker: None,
            camera: Some("0x1".into()),
        };
        assert_eq!(Preferences::decode(&preferences.encode()), preferences);
    }

    #[test]
    fn damaged_lines_keep_their_default() {
        let read = Preferences::decode("scheme=neon\nmotion\ncustom_accent=red\nappearance = dark");
        let expected = Preferences {
            appearance: Appearance::Dark,
            ..Preferences::default()
        };
        assert_eq!(read, expected);
    }
}
