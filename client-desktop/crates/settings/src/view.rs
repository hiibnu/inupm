use std::sync::Arc;

use gpui_kit::{
    AnyElement, AnyView, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    WeakEntity, Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    canvas,
    component::{
        ActiveTheme, Icon, Sizable, WindowExt,
        color_picker::{ColorPickerEvent, ColorPickerState},
        h_flex,
        input::InputState,
        scroll::ScrollableElement,
        tooltip::Tooltip,
        v_flex,
    },
    div, point,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{Capability, Contact, Member, Permission, Workspace};
use inupm_ui::{Preferences, Returns, Scheme, Sight, TypeScale, color, id_of_words, text, to_hex};

use crate::{
    PhotoChosen, PhotoPicker, ShortcutGroup,
    appearance::{self, Pickers},
    notifications,
    profile::{self, Fields, PhotoRemoved},
    shortcuts,
    status::{self, Span},
    system::{self, Restored},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Profile,
    Status,
    Appearance,
    Notifications,
    Teams,
    Rooms,
    Holidays,
    Tags,
    Emoji,
    Devices,
    System,
    Shortcuts,
}

impl Section {
    pub const ALL: [Self; 12] = [
        Self::Profile,
        Self::Status,
        Self::Appearance,
        Self::Notifications,
        Self::Teams,
        Self::Rooms,
        Self::Holidays,
        Self::Tags,
        Self::Emoji,
        Self::Devices,
        Self::System,
        Self::Shortcuts,
    ];

    /// Those that the current member has any use for.
    pub fn offered(data: &Workspace) -> impl Iterator<Item = Self> + use<> {
        let has_tags = data.may(Permission::SetUpProjects);
        let has_teams = data.may(Permission::ManageTeams);
        let has_rooms = data.can_manage_rooms();
        let has_holidays = data.can_set_leave_rules();
        let has_emoji = data.may(Permission::ManageEmoji);
        let has_presence = data.offers(Capability::Presence);
        let has_profile = data.offers(Capability::Profile);
        let has_contact = data.offers(Capability::Contact);
        let has_account = data.is_on_server();
        let all = Self::ALL.into_iter();
        all.filter(move |section| match section {
            Self::Tags => has_tags,
            Self::Teams => has_teams,
            Self::Rooms => has_rooms,
            Self::Holidays => has_holidays,
            Self::Emoji => has_emoji,
            Self::Devices => has_account,
            Self::Profile => has_profile || has_contact,
            Self::Status => has_presence,
            _ => true,
        })
    }

    /// Names it in the saved session and in the locale files.
    pub fn code(self) -> &'static str {
        match self {
            Self::Profile => "profile",
            Self::Status => "status",
            Self::Appearance => "appearance",
            Self::Notifications => "notifications",
            Self::Teams => "teams",
            Self::Rooms => "rooms",
            Self::Holidays => "holidays",
            Self::Tags => "tags",
            Self::Emoji => "emoji",
            Self::Devices => "devices",
            Self::System => "system",
            Self::Shortcuts => "shortcuts",
        }
    }

    pub fn title(self) -> SharedString {
        text(&format!("settings.page_{}", self.code()))
    }

    fn hint(self) -> SharedString {
        text(&format!("settings.page_{}_hint", self.code()))
    }

    fn icon(self) -> AppIcon {
        match self {
            Self::Profile => AppIcon::UserRound,
            Self::Status => AppIcon::Clock,
            Self::Appearance => AppIcon::Palette,
            Self::Notifications => AppIcon::Bell,
            Self::Teams => AppIcon::UsersRound,
            Self::Rooms => AppIcon::DoorOpen,
            Self::Holidays => AppIcon::CalendarX,
            Self::Tags => AppIcon::Tag,
            Self::Emoji => AppIcon::FaceSlightlySmiling,
            Self::Devices => AppIcon::Monitor,
            Self::System => AppIcon::SlidersHorizontal,
            Self::Shortcuts => AppIcon::Keyboard,
        }
    }
}

/// What the page tells about the application itself.
#[derive(Clone, Copy)]
pub struct About {
    pub version: &'static str,
    pub shortcuts: &'static [ShortcutGroup],
}

/// Lists that belong to other parts of the application, which know what their
/// entries look like.
pub struct Managers {
    pub tags: AnyView,
    pub teams: AnyView,
    pub rooms: AnyView,
    pub holidays: AnyView,
    pub emoji: AnyView,
    pub devices: AnyView,
    /// Only where the application can start by itself.
    pub startup: Option<AnyView>,
    pub data: AnyView,
}

/// What the page has room for, in rem because the text size changes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fit {
    #[default]
    Full,
    /// Sections are icons.
    Narrow,
    /// Cards also stand in two columns.
    Tight,
}

impl Fit {
    fn of(width: Pixels, window: &Window) -> Self {
        let width = width / window.rem_size();
        if width >= 46. {
            Self::Full
        } else if width >= 39. {
            Self::Narrow
        } else {
            Self::Tight
        }
    }
}

/// What the page asks the shell to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SettingsEvent {
    /// Ask when the status ends, near this point.
    PickStatusEnd(Point<Pixels>),
}

pub struct SettingsView {
    pub(crate) workspace: Entity<Workspace>,
    about: About,
    section: Section,
    fields: Fields,
    status: Entity<InputState>,
    span: Span,
    /// The word that is about to count as a mention.
    pub(crate) keyword: Entity<InputState>,
    pickers: Pickers,
    managers: Managers,
    /// A way to reach the current member that others do not know yet.
    typed: Option<(Entity<InputState>, SetContact)>,
    fit: Fit,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl Focusable for SettingsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// A section is the same for everyone, so a distance is enough.
impl Returns for SettingsView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        let past = -self.scroll.offset().y;
        let sight = Sight::new(id_of_words(self.section.code()), 0, past);
        (past > px(0.)).then_some(sight).into_iter().collect()
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        let here = id_of_words(self.section.code());
        if let Some(sight) = sights.first().filter(|sight| sight.id == here) {
            self.scroll.set_offset(point(px(0.), px(-sight.past)));
            cx.notify();
        }
    }
}

impl SettingsView {
    pub fn new(
        workspace: Entity<Workspace>,
        about: About,
        managers: Managers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let me = {
            let data = workspace.read(cx);
            data.member(data.me()).cloned()
        };
        let known = |part: fn(&Member) -> &Arc<str>| {
            me.as_ref()
                .map_or_default(|me| SharedString::from(part(me)))
        };
        let photo = cx.new(|_| PhotoPicker::default());
        let mut field =
            |value: SharedString| cx.new(|cx| InputState::new(window, cx).default_value(value));
        let fields = Fields {
            name: field(known(|me| &me.name)),
            role: field(known(|me| &me.role)),
            team: field(known(|me| &me.contact.team)),
            phone: field(known(|me| &me.contact.phone)),
            email: field(known(|me| &me.contact.email)),
            photo: photo.clone(),
        };
        let status = field(SharedString::default());
        let keyword = field(SharedString::default());
        let custom = Preferences::get(cx).custom;
        let mut picker =
            |seed| cx.new(|cx| ColorPickerState::new(window, cx).default_value(color(seed)));
        let pickers = Pickers {
            accent: picker(custom.accent),
            frame: picker(custom.frame),
        };
        let subscriptions = vec![
            cx.observe(&workspace, |_, _, cx| cx.notify()),
            cx.observe_global_in::<Preferences>(window, Self::follow_preferences),
            cx.observe(&photo, |_, _, cx| cx.notify()),
            cx.subscribe_in(&photo, window, |this, _, PhotoChosen(photo), window, cx| {
                // There is nothing left to bring back.
                window.remove_notification::<PhotoRemoved>(cx);
                this.edit_profile(cx, |workspace| workspace.set_my_photo(photo.clone()));
            }),
            cx.subscribe_in(&fields.name, window, Self::edit_name),
            cx.subscribe(&fields.role, |this, input, event, cx| {
                if this.takes_words(event, cx) {
                    let role = input.read(cx).value();
                    this.edit_profile(cx, |workspace| workspace.set_my_role(&role));
                }
            }),
            follow_contact(&fields.team, |contact, team| contact.team = team, cx),
            follow_contact(&fields.phone, |contact, phone| contact.phone = phone, cx),
            follow_contact(&fields.email, |contact, email| contact.email = email, cx),
            cx.subscribe_in(&keyword, window, |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.add_keyword(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&status, window, |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.set_status(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&pickers.accent, window, |_, picker, event, window, cx| {
                pick(picker, event, window, cx, |preferences, seed| {
                    preferences.custom.accent = seed;
                });
            }),
            cx.subscribe_in(&pickers.frame, window, |_, picker, event, window, cx| {
                pick(picker, event, window, cx, |preferences, seed| {
                    preferences.custom.frame = seed;
                });
            }),
        ];
        let mut view = Self {
            workspace,
            about,
            section: Section::default(),
            fields,
            status,
            span: Span::default(),
            keyword,
            pickers,
            managers,
            fit: Fit::default(),
            typed: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        view.refresh_text(window, cx);
        view
    }

    pub fn section(&self) -> Section {
        self.section
    }

    pub fn show(&mut self, section: Section, cx: &mut Context<Self>) {
        if section != self.section {
            self.section = section;
            self.scroll.set_offset(gpui_kit::Point::default());
            cx.notify();
        }
    }

    /// The chosen section, or the first one once a role lost its use for it.
    fn shown_section(&self, cx: &App) -> Section {
        let mut offered = Section::offered(self.workspace.read(cx));
        let is_offered = offered.any(|section| section == self.section);
        if is_offered {
            self.section
        } else {
            let first = Section::offered(self.workspace.read(cx)).next();
            first.unwrap_or(Section::Appearance)
        }
    }

    fn refresh_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.status.update(cx, |input, cx| {
            input.set_placeholder(text("settings.status_placeholder"), window, cx);
        });
        self.keyword.update(cx, |input, cx| {
            input.set_placeholder(text("settings.keyword_placeholder"), window, cx);
        });
    }

    fn follow_preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_text(window, cx);
        // Undoing would now also take back what was chosen since.
        if *Preferences::get(cx) != Preferences::default() {
            window.remove_notification::<Restored>(cx);
        }
        let custom = Preferences::get(cx).custom;
        for (picker, seed) in [
            (&self.pickers.accent, custom.accent),
            (&self.pickers.frame, custom.frame),
        ] {
            // Setting the colour again would disturb the slider being dragged.
            if picker.read(cx).value().map(to_hex) != Some(seed) {
                picker.update(cx, |picker, cx| {
                    picker.set_value(color(seed), window, cx);
                });
            }
        }
        cx.notify();
    }

    fn edit_name(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = input.read(cx).value();
        if self.takes_words(event, cx) {
            self.edit_profile(cx, |workspace| {
                workspace.set_my_name(&name);
            });
        }
        match event {
            InputEvent::Blur => self.restore_name(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        }
    }

    /// Everyone sees each letter only as long as nothing goes to a server.
    fn takes_words(&self, event: &InputEvent, cx: &App) -> bool {
        if self.workspace.read(cx).is_on_server() {
            matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
        } else {
            matches!(event, InputEvent::Change)
        }
    }

    /// Someone leaves this page, and the field with the keyboard is not told.
    pub fn finish(&mut self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if data.is_on_server() && data.offers(Capability::Profile) {
            let (name, role) = (&self.fields.name, &self.fields.role);
            let (name, role) = (name.read(cx).value(), role.read(cx).value());
            self.edit_profile(cx, |workspace| {
                workspace.set_my_name(&name);
                workspace.set_my_role(&role);
            });
        }
        self.send_contact(cx);
    }

    /// Sends the way to reach the current member that they just wrote.
    fn send_contact(&mut self, cx: &mut Context<Self>) {
        if let Some((field, set)) = self.typed.take() {
            let value = field.read(cx).value();
            self.edit_profile(cx, |workspace| {
                workspace.set_my_contact(|contact| set(contact, value.trim().into()));
            });
        }
    }

    /// Nobody goes without a name, so a field with none, or with one that is too
    /// long, gets the last one back.
    /// The shell calls this when the page opens again, because a field that
    /// leaves together with the page is not told.
    pub fn restore_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = &self.fields.name;
        if Member::check_name(&field.read(cx).value()).is_ok() {
            return;
        }
        let data = self.workspace.read(cx);
        let name = data
            .member(data.me())
            .map(|me| SharedString::from(&me.name));
        if let Some(name) = name {
            field.update(cx, |field, cx| field.set_value(name, window, cx));
            cx.notify();
        }
    }

    fn edit_profile(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Workspace)) {
        self.workspace.update(cx, |workspace, cx| {
            edit(workspace);
            cx.notify();
        });
    }

    pub fn set_span(&mut self, span: Span, cx: &mut Context<Self>) {
        self.span = span;
        cx.notify();
    }

    pub(crate) fn suggest_status(
        &mut self,
        words: SharedString,
        span: Span,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.span = span;
        self.status
            .update(cx, |input, cx| input.set_value(words, window, cx));
        cx.notify();
    }

    pub(crate) fn set_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.status.read(cx).value();
        if words.trim().is_empty() {
            return;
        }
        if let Span::Until(until) = self.span
            && until <= self.workspace.read(cx).now()
        {
            // It was chosen for an earlier status, which is over.
            self.span = Span::default();
        }
        let span = self.span;
        self.edit_profile(cx, |workspace| {
            let until = span.end(workspace.now());
            workspace.set_my_status(&words, until);
        });
        self.empty_status(window, cx);
    }

    pub(crate) fn clear_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_profile(cx, |workspace| workspace.set_my_status("", None));
        self.empty_status(window, cx);
    }

    /// The button that was pressed goes away or empties, so the field takes the
    /// keyboard.
    fn empty_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.status.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    fn render_nav(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let is_full = self.fit == Fit::Full;
        let sections = Section::offered(self.workspace.read(cx));
        let shown = self.shown_section(cx);
        v_flex()
            .id("settings-nav")
            .role(Role::TabList)
            .flex_none()
            .w(rems(if is_full { 14.5 } else { 4.5 }))
            .h_full()
            .px_3()
            .pt_6()
            .gap(rems(0.1875))
            .border_r_1()
            .border_color(theme.border)
            .children(is_full.then(|| {
                div()
                    .px_3()
                    .pb_4()
                    .type_heading()
                    .child(text("nav.settings"))
            }))
            .children(sections.map(|section| {
                let is_shown = section == shown;
                h_flex()
                    .id(SharedString::from(format!("settings-{}", section.code())))
                    .test_support()
                    .role(Role::Tab)
                    .aria_label(section.title())
                    .aria_selected(is_shown)
                    .focusable()
                    .tab_index(0)
                    .h(rems(2.625))
                    .px_3()
                    .gap_3()
                    .rounded(rems(0.75))
                    .border_1()
                    .border_color(theme.transparent)
                    .focus_visible(|style| style.border_color(theme.ring))
                    .type_row()
                    .map(|row| {
                        if is_shown {
                            row.bg(theme.muted).font_weight(FontWeight::SEMIBOLD)
                        } else {
                            row.text_color(theme.muted_foreground)
                                .hover(|style| style.bg(theme.muted))
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.show(section, cx)))
                    .child(Icon::new(section.icon()).small())
                    .map(|row| {
                        if is_full {
                            row.child(div().min_w_0().truncate().child(section.title()))
                        } else {
                            row.justify_center().tooltip(move |window, cx| {
                                Tooltip::new(section.title()).build(window, cx)
                            })
                        }
                    })
            }))
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = self.shown_section(cx);
        let content = match section {
            Section::Profile => profile::render(&self.workspace, &self.fields, cx),
            Section::Status => status::render(&self.workspace, &self.status, self.span, cx),
            Section::Appearance => {
                let columns = if self.fit == Fit::Tight { 2 } else { 3 };
                appearance::render(&self.pickers, columns, cx).into_any_element()
            }
            Section::Notifications => {
                notifications::render(&self.workspace, &self.keyword, cx).into_any_element()
            }
            Section::Teams => manager(&self.managers.teams),
            Section::Rooms => manager(&self.managers.rooms),
            Section::Holidays => manager(&self.managers.holidays),
            Section::Tags => manager(&self.managers.tags),
            Section::Emoji => manager(&self.managers.emoji),
            Section::Devices => manager(&self.managers.devices),
            Section::System => {
                let (startup, data) = (&self.managers.startup, &self.managers.data);
                let (startup, data) = (startup.clone(), data.clone());
                system::render(self.about, startup, data, &self.workspace, cx).into_any_element()
            }
            Section::Shortcuts => {
                let data = self.workspace.read(cx);
                shortcuts::render(self.about.shortcuts, data, cx).into_any_element()
            }
        };
        h_flex()
            .id("settings-page")
            .key_context("Settings")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .items_start()
            .child(self.render_nav(cx))
            .child(watch_width(cx.entity().downgrade()))
            // The kit scrolls to what Tab reaches only next to its scrollbar.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .vertical_scrollbar(&self.scroll)
                    .child(
                        div()
                            .id(section.code())
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(
                                v_flex()
                                    .w_full()
                                    .max_w(rems(46.))
                                    .px_8()
                                    .pt_6()
                                    .pb_12()
                                    .gap_8()
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(div().type_title().child(section.title()))
                                            .child(
                                                div()
                                                    .type_message()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(section.hint()),
                                            ),
                                    )
                                    .child(content),
                            ),
                    ),
            )
    }
}

type SetContact = fn(&mut Contact, Arc<str>);

/// Keeps one way to reach the current member up to date with its field.
fn follow_contact(
    field: &Entity<InputState>,
    set: SetContact,
    cx: &mut Context<SettingsView>,
) -> Subscription {
    cx.subscribe(field, move |this, input, event, cx| {
        if matches!(event, InputEvent::Change) {
            this.typed = Some((input, set));
        }
        if this.takes_words(event, cx) {
            this.send_contact(cx);
        }
    })
}

fn manager(view: &AnyView) -> AnyElement {
    // The rows have a margin of their own.
    div().mx(rems(-0.75)).child(view.clone()).into_any_element()
}

/// Adapts the page when it gets wider or narrower. The width is known only
/// while drawing, so the change waits for the next frame.
fn watch_width(view: WeakEntity<SettingsView>) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let fit = Fit::of(bounds.size.width, window);
            // An error means the view is gone.
            let is_new = view
                .read_with(cx, |view, _| view.fit != fit)
                .unwrap_or(false);
            if is_new {
                window.on_next_frame(move |_, cx| {
                    _ = view.update(cx, |view, cx| {
                        view.fit = fit;
                        cx.notify();
                    });
                });
            }
        },
        |_, (), _, _| (),
    )
    .absolute()
    .size_full()
}

fn pick(
    picker: &Entity<ColorPickerState>,
    event: &ColorPickerEvent,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
    set: impl FnOnce(&mut Preferences, u32),
) {
    let ColorPickerEvent::Change(Some(chosen)) = event else {
        return;
    };
    let chosen: Hsla = *chosen;
    // A scheme has no see-through colours, and the kit cannot hide the slider.
    if chosen.a < 1. {
        let solid = Hsla { a: 1., ..chosen };
        picker.update(cx, |picker, cx| picker.set_value(solid, window, cx));
    }
    Preferences::change(cx, |preferences| {
        preferences.scheme = Scheme::Custom;
        set(preferences, to_hex(chosen));
    });
}
